//! The root view: launcher state, background events, the sidebar, toasts and dialogs.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use egui_phosphor::regular as ph;
use futures::StreamExt;
use gpui::{
    actions, div, img, prelude::*, px, App, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, Image, ImageFormat, KeyBinding, ObjectFit, RenderImage,
    SharedString, Subscription, Task, UniformListScrollHandle, Window,
};

use super::head;
use super::input::{InputEvent, TextInput};
use super::theme::{Theme, R_LG, R_SM};
use super::widgets::*;
use super::CurrentTheme;
use crate::launcher::events::{Cancel, Event, LogLevel, LogLine, LogSource, Progress, ProgressUnit, Reporter};
use crate::launcher::hardware::{Gpu, JavaInstall};
use crate::launcher::install::{self, StartupInfo};
use crate::launcher::jobs::{self, LaunchRequest};
use crate::launcher::modpacks::{InstalledDb, Modpack, DEFAULT_MODPACK_LIST_URL};
use crate::launcher::paths::Paths;
use crate::launcher::settings::{validate_username, AfterLaunch, Settings};
use crate::launcher::skins::SkinSource;
use crate::launcher::system;
use crate::launcher::update::{self, UpdateInfo};

pub const MAX_LOG_LINES: usize = 25_000;

/// What the console's visible lines depend on: line count, generation, filter, level.
pub type LogKey = (usize, u64, String, LogLevel);

actions!(launcher, [GoPlay, GoConsole, GoSettings, PlaySelected, ReloadPacks, Dismiss, FocusFilter]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-1", GoPlay, None),
        KeyBinding::new("ctrl-2", GoConsole, None),
        KeyBinding::new("ctrl-3", GoSettings, None),
        KeyBinding::new("ctrl-enter", PlaySelected, None),
        KeyBinding::new("f5", ReloadPacks, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("ctrl-f", FocusFilter, None),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Console,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Launch,
    Repair,
}

pub struct JobState {
    pub cancel: Cancel,
    pub pack: String,
    pub kind: JobKind,
    pub stage: String,
    pub progress: Option<Progress>,
    pub rate: RateMeter,
}

pub struct GameState {
    pub pack: String,
    pub started: Instant,
    pub after_launch: AfterLaunch,
}

/// Smoothed bytes/second for the download readout.
#[derive(Default)]
pub struct RateMeter {
    last: Option<(Instant, u64)>,
    pub bytes_per_sec: f64,
}

impl RateMeter {
    fn sample(&mut self, p: &Progress) {
        if p.unit != ProgressUnit::Bytes {
            return;
        }
        let now = Instant::now();
        match self.last {
            Some((t, d)) if p.done >= d => {
                let dt = now.duration_since(t).as_secs_f64();
                if dt >= 0.25 {
                    let inst = (p.done - d) as f64 / dt;
                    self.bytes_per_sec = if self.bytes_per_sec == 0.0 { inst } else { self.bytes_per_sec * 0.7 + inst * 0.3 };
                    self.last = Some((now, p.done));
                }
            }
            _ => {
                self.last = Some((now, p.done));
                self.bytes_per_sec = 0.0;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone)]
pub enum ToastAction {
    OpenFile(PathBuf),
    ShowConsole,
    ShowUpdate,
}

pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub title: SharedString,
    pub body: SharedString,
    pub action: Option<(SharedString, ToastAction)>,
}

pub enum Confirm {
    Uninstall(String),
    ResetSettings,
    UninstallLauncher,
}

pub enum UpdateState {
    None,
    Available(UpdateInfo),
    Downloading { info: UpdateInfo, done: u64, total: u64 },
    Ready { info: UpdateInfo, path: PathBuf },
    Failed { info: UpdateInfo, error: String },
}

impl UpdateState {
    pub fn info(&self) -> Option<&UpdateInfo> {
        match self {
            UpdateState::None => None,
            UpdateState::Available(i) => Some(i),
            UpdateState::Downloading { info, .. } | UpdateState::Ready { info, .. } | UpdateState::Failed { info, .. } => Some(info),
        }
    }
}

pub enum SkinEntry {
    Loading,
    Ready { rgba: Arc<Vec<u8>>, source: SkinSource },
    Missing,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum LoadState {
    Loading,
    Ready,
    Failed,
}

/// Something only the window can do, queued by event handling and done on the next draw.
enum WindowCmd {
    Minimize,
    Restore,
    Close,
}

pub struct Launcher {
    pub paths: Paths,
    pub settings: Settings,
    pub installed: InstalledDb,
    pub total_ram_mb: u64,

    pub packs: Vec<Modpack>,
    pub packs_state: LoadState,
    pub packs_error: Option<String>,
    pub packs_from_cache: bool,

    pub page: Page,
    pub settings_tab: usize,
    pub drawer_open: bool,
    pub job: Option<JobState>,
    pub game: Option<GameState>,
    pub last_crash: Option<PathBuf>,

    pub logs: VecDeque<LogLine>,
    pub log_min_level: LogLevel,
    pub log_follow: bool,
    pub log_scroll: UniformListScrollHandle,
    /// Indices of the lines shown, for (line count, generation, filter, level).
    pub log_cache: Option<(LogKey, Arc<Vec<usize>>)>,
    pub log_generation: u64,
    pub unseen_errors: usize,

    pub toasts: Vec<Toast>,
    next_toast: u64,
    pub confirm: Option<Confirm>,
    pub uninstall_delete_data: bool,
    pub update: UpdateState,
    pub show_update_dialog: bool,

    pub skins: HashMap<String, SkinEntry>,
    /// Rendered heads by (name, pixel size, view): drawn once, reused on every frame.
    heads: HashMap<(String, u32, i32, i32), Arc<RenderImage>>,
    /// The big head in Settings is turned by dragging: (yaw, pitch) offset and the drag's last point.
    pub head_turn: (f32, f32),
    pub head_drag_from: Option<gpui::Point<gpui::Pixels>>,
    pub java_found: Option<Vec<JavaInstall>>,
    pub gpus: Vec<Gpu>,

    pub name_input: Entity<TextInput>,
    pub list_url_input: Entity<TextInput>,
    pub java_input: Entity<TextInput>,
    pub jvm_input: Entity<TextInput>,
    /// Which pack the JVM arguments field is showing.
    jvm_input_pack: Option<String>,
    pub filter_input: Entity<TextInput>,

    pub background: Arc<Image>,
    pub app_icon: Arc<Image>,
    pub theme: Theme,
    focus: FocusHandle,

    pub skip_save: bool,
    dirty_generation: u64,
    name_generation: u64,
    window_cmds: Vec<WindowCmd>,
    game_ticker: Option<Task<()>>,

    pub rt: tokio::runtime::Runtime,
    rx: Receiver<Event>,
    pub reporter: Reporter,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Launcher {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, paths: Paths, startup: StartupInfo) -> Self {
        let settings = Settings::load(&paths);
        let installed = InstalledDb::load(&paths);

        // Background jobs wake the window through this channel; the window then reads their
        // events. Nothing polls, so an idle launcher sleeps.
        let (tx, rx) = crossbeam_channel::unbounded();
        let (wake_tx, mut wake_rx) = futures::channel::mpsc::unbounded::<()>();
        let reporter = Reporter::new(
            tx,
            Arc::new(move || {
                let _ = wake_tx.unbounded_send(());
            }),
        );
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("akulav-worker")
            .build()
            .expect("failed to start the async runtime");

        let pump = cx.spawn(async move |this, cx| {
            while wake_rx.next().await.is_some() {
                // many wake-ups (a download's progress) collapse into one update
                while wake_rx.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.handle_events(cx)).is_err() {
                    break;
                }
            }
        });

        let name_input = cx.new(|cx| TextInput::new(cx, settings.username.clone(), "Nickname").max_len(16));
        let list_url_input = cx.new(|cx| TextInput::new(cx, settings.modpack_list_url.clone().unwrap_or_default(), DEFAULT_MODPACK_LIST_URL));
        let java_hint = r"C:\Program Files\Java\jdk-21\bin\java.exe";
        let java_input = cx.new(|cx| TextInput::new(cx, settings.java_path.clone().unwrap_or_default(), java_hint));
        let jvm_input = cx.new(|cx| TextInput::new(cx, "", "Java arguments").mono());
        let filter_input = cx.new(|cx| TextInput::new(cx, "", "Filter…"));

        let mut subs = vec![
            cx.subscribe(&name_input, |this, input, ev: &InputEvent, cx| {
                if let InputEvent::Changed = ev {
                    this.settings.username = input.read(cx).text().to_string();
                    this.name_changed(cx);
                }
            }),
            cx.subscribe(&list_url_input, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Submitted = ev {
                    this.apply_list_url(cx);
                }
            }),
            cx.subscribe(&java_input, |this, input, ev: &InputEvent, cx| {
                if let InputEvent::Changed = ev {
                    this.settings.java_path = Some(input.read(cx).text().to_string());
                    this.mark_dirty(cx);
                }
            }),
            cx.subscribe(&jvm_input, |this, input, ev: &InputEvent, cx| {
                if let (InputEvent::Changed, Some(pack)) = (ev, this.jvm_input_pack.clone()) {
                    let text = input.read(cx).text().to_string();
                    let total = this.total_ram_mb;
                    this.settings.pack(&pack, total).jvm_args = text;
                    this.mark_dirty(cx);
                }
            }),
            cx.subscribe(&filter_input, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Changed = ev {
                    this.log_cache = None;
                    cx.notify();
                }
            }),
        ];
        subs.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.theme = Theme::for_appearance(window.appearance());
            cx.set_global(CurrentTheme(this.theme));
            cx.notify();
        }));
        // Save settings and where the window is when it closes.
        subs.push(cx.on_release(|this, _| this.on_exit()));
        window.on_window_should_close(cx, {
            let this = cx.entity().downgrade();
            move |window, cx| {
                let bounds = window.window_bounds();
                this.update(cx, |this, _| {
                    if !this.skip_save {
                        super::save_window_state(&this.paths, bounds);
                    }
                    this.on_exit();
                })
                .ok();
                true
            }
        });

        let mut app = Self {
            paths,
            settings,
            installed,
            total_ram_mb: system::total_ram_mb(),
            packs: Vec::new(),
            packs_state: LoadState::Loading,
            packs_error: None,
            packs_from_cache: false,
            page: Page::Home,
            settings_tab: 0,
            drawer_open: false,
            job: None,
            game: None,
            last_crash: None,
            logs: VecDeque::new(),
            log_min_level: LogLevel::Info,
            log_follow: true,
            log_scroll: UniformListScrollHandle::new(),
            log_cache: None,
            log_generation: 0,
            unseen_errors: 0,
            toasts: Vec::new(),
            next_toast: 0,
            confirm: None,
            uninstall_delete_data: false,
            update: UpdateState::None,
            show_update_dialog: false,
            skins: HashMap::new(),
            heads: HashMap::new(),
            head_turn: (0.0, 0.0),
            head_drag_from: None,
            java_found: None,
            gpus: Vec::new(),
            name_input,
            list_url_input,
            java_input,
            jvm_input,
            jvm_input_pack: None,
            filter_input,
            background: Arc::new(Image::from_bytes(ImageFormat::Jpeg, include_bytes!("../../assets/background.jpg").to_vec())),
            app_icon: Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../assets/icon.png").to_vec())),
            theme: Theme::for_appearance(window.appearance()),
            focus: cx.focus_handle(),
            skip_save: false,
            dirty_generation: 0,
            name_generation: 0,
            window_cmds: Vec::new(),
            game_ticker: None,
            rt,
            rx,
            reporter,
            _tasks: vec![pump],
            _subscriptions: subs,
        };
        app.reporter.info(format!("Akulav Launcher {} by {} — {}", update::CURRENT_VERSION, update::AUTHOR, update::REPO_URL));
        let _ = app.paths.ensure();
        app.reporter.info(format!("Data folder: {}", app.paths.root.display()));
        app.reload_modpacks();
        jobs::spawn_update_check(app.rt.handle(), app.reporter.clone());
        jobs::spawn_hardware_scan(app.rt.handle(), app.reporter.clone());
        // Look for a newer launcher every two hours while it stays open.
        app._tasks.push(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(2 * 3600)).await;
            if this.update(cx, |this, _| jobs::spawn_update_check(this.rt.handle(), this.reporter.clone())).is_err() {
                break;
            }
        }));
        app.lookup_skin_soon(cx, Duration::ZERO);
        if let Some(from) = &startup.updated_from {
            app.toast(cx, ToastKind::Success, format!("Updated to {}", update::CURRENT_VERSION), format!("from version {from}. Enjoy!"));
        } else if startup.installed {
            app.toast(cx, ToastKind::Success, "Akulav Launcher is installed", "Find it on your Desktop and in the Start menu.");
        }
        window.focus(&app.focus);
        // Debug builds only: open a page at start (`console`, `settings:<tab>`, `drawer`), for
        // checking the screens without clicking through them.
        #[cfg(debug_assertions)]
        if let Ok(v) = std::env::var("AKULAV_UI_PAGE") {
            match v.split_once(':').unwrap_or((v.as_str(), "")) {
                ("console", _) => app.page = Page::Console,
                ("settings", tab) => {
                    app.page = Page::Settings;
                    app.settings_tab = tab.parse().unwrap_or(0);
                }
                ("drawer", _) => app.drawer_open = true,
                _ => {}
            }
        }
        app
    }

    fn on_exit(&mut self) {
        if let Some(j) = &self.job {
            j.cancel.cancel();
        }
        if !self.skip_save {
            self.save_settings_now();
        }
    }

    pub fn list_url(&self) -> String {
        self.settings.modpack_list_url.clone().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| DEFAULT_MODPACK_LIST_URL.to_string())
    }

    pub fn reload_modpacks(&mut self) {
        self.packs_state = LoadState::Loading;
        jobs::spawn_load_modpacks(self.rt.handle(), self.list_url(), self.paths.clone(), self.reporter.clone());
    }

    pub fn apply_list_url(&mut self, cx: &mut Context<Self>) {
        self.click();
        let v = self.list_url_input.read(cx).text().trim().to_string();
        self.settings.modpack_list_url = (!v.is_empty()).then_some(v);
        self.mark_dirty(cx);
        self.reload_modpacks();
        let url = self.list_url();
        self.toast(cx, ToastKind::Info, "Reloading modpacks", url);
    }

    /// Save settings a moment after the last change (typing a name saves once, not per key).
    pub fn mark_dirty(&mut self, cx: &mut Context<Self>) {
        self.dirty_generation += 1;
        let generation = self.dirty_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update(cx, |this, _| {
                if this.dirty_generation == generation && !this.skip_save {
                    this.save_settings_now();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn save_settings_now(&mut self) {
        if let Err(e) = self.settings.save(&self.paths) {
            self.reporter.error(format!("Could not save settings: {e:#}"));
        }
    }

    pub fn click(&self) {
        if self.settings.click_sound {
            system::play_click();
        }
    }

    pub fn selected_pack(&self) -> Option<&Modpack> {
        let name = self.settings.selected_pack.as_deref();
        self.packs.iter().find(|p| Some(p.name.as_str()) == name).or_else(|| self.packs.first())
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.click();
            self.page = page;
            if page == Page::Console {
                self.unseen_errors = 0;
            }
            cx.notify();
        }
    }

    pub fn toast(&mut self, cx: &mut Context<Self>, kind: ToastKind, title: impl Into<SharedString>, body: impl Into<SharedString>) {
        self.push_toast(cx, kind, title.into(), body.into(), None);
    }

    pub fn toast_with(&mut self, cx: &mut Context<Self>, kind: ToastKind, title: impl Into<SharedString>, body: impl Into<SharedString>, label: &str, action: ToastAction) {
        self.push_toast(cx, kind, title.into(), body.into(), Some((SharedString::from(label.to_string()), action)));
    }

    fn push_toast(&mut self, cx: &mut Context<Self>, kind: ToastKind, title: SharedString, body: SharedString, action: Option<(SharedString, ToastAction)>) {
        self.next_toast += 1;
        let id = self.next_toast;
        self.toasts.push(Toast { id, kind, title, body, action });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        // Errors stay a little longer; each toast removes itself (one timer, no repaint loop).
        let life = if kind == ToastKind::Error { 12 } else { 7 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(life)).await;
            let _ = this.update(cx, |this, cx| {
                this.toasts.retain(|t| t.id != id);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn name_changed(&mut self, cx: &mut Context<Self>) {
        self.mark_dirty(cx);
        self.lookup_skin_soon(cx, Duration::from_millis(650));
    }

    /// Look the nickname's skin up once the user stops typing.
    fn lookup_skin_soon(&mut self, cx: &mut Context<Self>, wait: Duration) {
        self.name_generation += 1;
        let generation = self.name_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.name_generation != generation || validate_username(&this.settings.username).is_err() {
                    return;
                }
                let key = this.settings.username.to_ascii_lowercase();
                if let std::collections::hash_map::Entry::Vacant(e) = this.skins.entry(key) {
                    e.insert(SkinEntry::Loading);
                    jobs::spawn_skin_lookup(this.rt.handle(), this.settings.username.clone(), this.paths.clone(), this.reporter.clone());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn skin_status(&self) -> Option<&SkinEntry> {
        self.skins.get(&self.settings.username.to_ascii_lowercase())
    }

    /// The current player's head, `size` px, at a view (radians). Real skin when found, otherwise
    /// one generated from the name. Cached, so drawing it again costs nothing.
    pub fn head(&mut self, size: u32, yaw: f32, pitch: f32) -> Arc<RenderImage> {
        let key = self.settings.username.to_ascii_lowercase();
        let real = matches!(self.skins.get(&key), Some(SkinEntry::Ready { .. }));
        let cache_key = (format!("{}{key}", if real { "s:" } else { "g:" }), size, (yaw * 100.0) as i32, (pitch * 100.0) as i32);
        if let Some(img) = self.heads.get(&cache_key) {
            return img.clone();
        }
        let skin: Arc<Vec<u8>> = match self.skins.get(&key) {
            Some(SkinEntry::Ready { rgba, .. }) => rgba.clone(),
            _ => Arc::new(crate::ui::head::procedural_skin(&key)),
        };
        // Names change while typing: keep the cache from growing without end.
        if self.heads.len() > 64 {
            self.heads.clear();
        }
        let img = head::render_image(&skin, size, yaw, pitch);
        self.heads.insert(cache_key, img.clone());
        img
    }

    /// Start preparing (and optionally launching) the selected pack.
    pub fn start_job(&mut self, kind: JobKind, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(pack) = self.selected_pack().cloned() else { return };
        if kind == JobKind::Launch {
            if let Err(msg) = validate_username(&self.settings.username) {
                self.toast(cx, ToastKind::Warning, "Check your nickname", msg);
                return;
            }
            if self.game.is_some() {
                self.toast(cx, ToastKind::Info, "Already playing", "Close the running game first.");
                return;
            }
        }
        let total = self.total_ram_mb;
        let pack_settings = self.settings.pack(&pack.name, total).clone();
        let cancel = Cancel::default();
        let req = LaunchRequest {
            pack: pack.clone(),
            username: self.settings.username.clone(),
            settings: pack_settings,
            java_override: self.settings.java_path.clone().filter(|p| !p.trim().is_empty()).map(PathBuf::from),
            concurrency: self.settings.concurrent_downloads.clamp(1, 64),
            prefer_fast_gpu: self.settings.prefer_fast_gpu,
            repair: kind == JobKind::Repair,
            launch: kind == JobKind::Launch,
        };
        self.job = Some(JobState { cancel: cancel.clone(), pack: pack.name.clone(), kind, stage: "Starting".into(), progress: None, rate: RateMeter::default() });
        self.last_crash = None;
        self.reporter.info(format!(
            "{} {} {} as {}",
            if kind == JobKind::Repair { "Repairing" } else { "Launching" },
            pack.name,
            pack.version,
            self.settings.username
        ));
        jobs::spawn_job(self.rt.handle(), req, self.paths.clone(), self.reporter.clone(), cancel);
        cx.notify();
    }

    fn handle_events(&mut self, cx: &mut Context<Self>) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Stage(s) => {
                    if let Some(j) = &mut self.job {
                        j.stage = s;
                        j.progress = None;
                        j.rate = RateMeter::default();
                    }
                }
                Event::Progress(p) => {
                    if let Some(j) = &mut self.job {
                        if let Some(p) = &p {
                            j.rate.sample(p);
                        }
                        j.progress = p;
                    }
                }
                Event::Log(line) => self.push_log(line),
                Event::ModpacksLoaded { result, from_cache } => match result {
                    Ok(list) => {
                        self.packs = list;
                        self.packs_state = LoadState::Ready;
                        self.packs_error = None;
                        self.packs_from_cache = from_cache;
                        if from_cache {
                            self.toast(cx, ToastKind::Warning, "Offline", "Couldn't reach the modpack server. Showing the last known list.");
                        }
                    }
                    Err(e) => {
                        self.packs_state = LoadState::Failed;
                        self.packs_error = Some(e);
                    }
                },
                Event::UpdateAvailable(info) => {
                    if matches!(self.update, UpdateState::None | UpdateState::Available(_) | UpdateState::Failed { .. }) {
                        self.reporter.info(format!("Launcher update available: {}", info.version));
                        if !matches!(&self.update, UpdateState::Available(i) if i.version == info.version) {
                            self.toast_with(
                                cx,
                                ToastKind::Info,
                                format!("Launcher {} is available", info.version),
                                "Update in one click, no installer needed.",
                                "See update",
                                ToastAction::ShowUpdate,
                            );
                        }
                        self.update = UpdateState::Available(info);
                    }
                }
                Event::UpdateProgress { done, total } => {
                    if let UpdateState::Downloading { done: d, total: t, .. } = &mut self.update {
                        *d = done;
                        *t = total;
                    }
                }
                Event::UpdateDownloaded(path) => {
                    if let Some(info) = self.update.info().cloned() {
                        self.reporter.info(format!("Launcher {} downloaded and verified", info.version));
                        self.update = UpdateState::Ready { info, path };
                        self.show_update_dialog = true;
                    }
                }
                Event::UpdateFailed(error) => {
                    if let Some(info) = self.update.info().cloned() {
                        self.reporter.error(format!("Launcher update failed: {error}"));
                        self.update = UpdateState::Failed { info, error };
                    }
                }
                Event::SkinLoaded { name, skin } => {
                    let key = name.to_ascii_lowercase();
                    let entry = match skin {
                        Some(s) => SkinEntry::Ready { rgba: Arc::new(s.rgba), source: s.source },
                        None => SkinEntry::Missing,
                    };
                    self.skins.insert(key, entry);
                }
                Event::InstalledChanged => self.installed = InstalledDb::load(&self.paths),
                Event::Hardware { java, gpus } => {
                    self.java_found = Some(java);
                    self.gpus = gpus;
                }
                Event::GameStarted { .. } => {
                    let Some(job) = self.job.take() else { continue };
                    let total = self.total_ram_mb;
                    let after = self.settings.pack(&job.pack, total).after_launch;
                    self.settings.pack(&job.pack, total).last_played = Some(chrono::Utc::now());
                    self.mark_dirty(cx);
                    self.game = Some(GameState { pack: job.pack, started: Instant::now(), after_launch: after });
                    self.installed = InstalledDb::load(&self.paths);
                    // The session clock on the Play page: once a second while the game runs.
                    self.game_ticker = Some(cx.spawn(async move |this, cx| loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }));
                    match after {
                        AfterLaunch::Minimize => self.window_cmds.push(WindowCmd::Minimize),
                        AfterLaunch::Close => {
                            self.save_settings_now();
                            self.window_cmds.push(WindowCmd::Close);
                        }
                        AfterLaunch::KeepOpen => {}
                    }
                }
                Event::JobFailed { message, cancelled } => {
                    self.job = None;
                    if cancelled {
                        self.toast(cx, ToastKind::Info, "Cancelled", "Downloaded files are kept: the next try picks up where this one stopped.");
                    } else {
                        self.toast_with(cx, ToastKind::Error, "Something went wrong", message, "Open console", ToastAction::ShowConsole);
                    }
                }
                Event::JobDone { message } => {
                    self.job = None;
                    self.installed = InstalledDb::load(&self.paths);
                    self.toast(cx, ToastKind::Success, "Done", message);
                }
                Event::GameExited { code, crash_report, played_secs } => {
                    self.game_ticker = None;
                    if let Some(g) = self.game.take() {
                        let total = self.total_ram_mb;
                        self.settings.pack(&g.pack, total).play_seconds += played_secs;
                        self.mark_dirty(cx);
                        if g.after_launch == AfterLaunch::Minimize {
                            self.window_cmds.push(WindowCmd::Restore);
                        }
                    }
                    self.reporter.info(format!("Game exited with code {}", code.map(|c| c.to_string()).unwrap_or("?".into())));
                    if code.is_some_and(|c| c != 0) {
                        self.last_crash = crash_report.clone();
                        let code = code.unwrap_or(-1);
                        match crash_report {
                            Some(path) => self.toast_with(
                                cx,
                                ToastKind::Error,
                                "The game crashed",
                                format!("Exit code {code}. A crash report was saved."),
                                "Open crash report",
                                ToastAction::OpenFile(path),
                            ),
                            None => self.toast_with(
                                cx,
                                ToastKind::Error,
                                "The game crashed",
                                format!("Exit code {code}. Check the console for details."),
                                "Open console",
                                ToastAction::ShowConsole,
                            ),
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn push_log(&mut self, line: LogLine) {
        if line.level >= LogLevel::Error && self.page != Page::Console && line.source != LogSource::Game {
            self.unseen_errors += 1;
        }
        self.logs.push_back(line);
        if self.logs.len() > MAX_LOG_LINES {
            let excess = self.logs.len() - MAX_LOG_LINES;
            self.logs.drain(..excess);
            self.log_generation += 1; // indices shifted: drop the filter cache
        }
    }

    fn run_toast_action(&mut self, action: ToastAction, cx: &mut Context<Self>) {
        match action {
            ToastAction::OpenFile(p) => system::open_path(&p),
            ToastAction::ShowUpdate => self.show_update_dialog = true,
            ToastAction::ShowConsole => {
                self.page = Page::Console;
                self.unseen_errors = 0;
            }
        }
        cx.notify();
    }

    fn confirm_yes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.take() else { return };
        self.click();
        match confirm {
            Confirm::Uninstall(name) => match jobs::uninstall_pack(&self.paths, &name) {
                Ok(()) => {
                    self.installed = InstalledDb::load(&self.paths);
                    self.drawer_open = false;
                    self.toast(cx, ToastKind::Success, "Uninstalled", name);
                }
                Err(e) => self.toast(cx, ToastKind::Error, "Could not uninstall", format!("{e:#}")),
            },
            Confirm::ResetSettings => {
                let selected = self.settings.selected_pack.clone();
                self.settings = Settings { selected_pack: selected, ..Default::default() };
                for input in [&self.list_url_input, &self.java_input] {
                    input.update(cx, |i, cx| i.set_text("", cx));
                }
                let name = self.settings.username.clone();
                self.name_input.update(cx, |i, cx| i.set_text(name, cx));
                self.jvm_input_pack = None;
                self.save_settings_now();
                self.reload_modpacks();
                self.toast(cx, ToastKind::Success, "Settings reset", "");
            }
            Confirm::UninstallLauncher => {
                if install::UNINSTALL_ASKS_ABOUT_DATA {
                    self.save_settings_now();
                }
                match install::uninstall(self.uninstall_delete_data) {
                    Ok(()) => {
                        self.skip_save = true;
                        window.remove_window();
                    }
                    Err(e) => self.toast(cx, ToastKind::Error, "Could not uninstall", format!("{e:#}")),
                }
            }
        }
        cx.notify();
    }

    /// Keep the JVM arguments field on the selected pack.
    pub fn sync_jvm_input(&mut self, cx: &mut Context<Self>) {
        let Some(pack) = self.selected_pack().map(|p| p.name.clone()) else { return };
        if self.jvm_input_pack.as_deref() != Some(pack.as_str()) {
            let total = self.total_ram_mb;
            let args = self.settings.pack(&pack, total).jvm_args.clone();
            self.jvm_input.update(cx, |i, cx| i.set_text(args, cx));
            self.jvm_input_pack = Some(pack);
        }
    }

    // ---------------------------------------------------------------------------------------------
    // Drawing
    // ---------------------------------------------------------------------------------------------

    fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let errors = self.unseen_errors;
        let playing = self.game.is_some();
        let nav = [(Page::Home, ph::HOUSE, "Play", "Ctrl+1"), (Page::Console, ph::TERMINAL_WINDOW, "Console", "Ctrl+2"), (Page::Settings, ph::GEAR_SIX, "Settings", "Ctrl+3")];
        let current = self.page;
        let items: Vec<_> = nav.into_iter().map(|(page, glyph, label, keys)| {
            let active = current == page;
            let badge: Option<gpui::AnyElement> = match page {
                Page::Console if errors > 0 => Some(
                    div()
                        .px(px(7.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(t.bad)
                        .text_color(gpui::white())
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .child(errors.min(99).to_string())
                        .into_any_element(),
                ),
                Page::Console if playing => Some(div().size(px(8.)).rounded_full().bg(t.good).into_any_element()),
                _ => None,
            };
            let hover = t.surface_2;
            div()
                .id(label)
                .relative()
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(40.))
                .px(px(14.))
                .rounded(px(R_SM))
                .cursor_pointer()
                .when(active, |d| d.bg(t.accent_soft))
                .when(!active, |d| d.hover(move |s| s.bg(hover)))
                .tooltip(tooltip(keys))
                .child(icon(glyph, 19., if active { t.accent } else { t.text_2 }))
                .child(div().flex_1().text_size(px(14.)).font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(if active { t.text } else { t.text_2 }).child(label))
                .children(badge)
                .when(active, |d| d.child(div().absolute().left(px(0.)).top(px(12.)).w(px(3.)).h(px(16.)).rounded_full().bg(t.accent)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(page, cx)))
        }).collect();

        let update_chip = match &self.update {
            UpdateState::None => None,
            UpdateState::Available(i) => Some((format!("Update {} available", i.version), t.warn)),
            UpdateState::Downloading { done, total, .. } => {
                Some((if *total > 0 { format!("Downloading {:.0}%", *done as f32 * 100.0 / *total as f32) } else { "Downloading update…".into() }, t.accent))
            }
            UpdateState::Ready { .. } => Some(("Restart to update".into(), t.good)),
            UpdateState::Failed { .. } => Some(("Update failed".into(), t.bad)),
        }
        .map(|(text, color)| {
            div()
                .id("update-chip")
                .cursor_pointer()
                .child(chip(&t, ph::ARROW_CIRCLE_UP, text, color))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.show_update_dialog = true;
                    cx.notify();
                }))
        });

        let valid = validate_username(&self.settings.username);
        let head = self.head(104, -0.6, 0.35);
        let profile = div()
            .id("profile")
            .flex()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .rounded(px(R_LG - 4.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .cursor_pointer()
            .hover({
                let b = t.border_strong;
                move |s| s.border_color(b)
            })
            .tooltip(tooltip("Edit profile"))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.settings_tab = 0;
                this.go(Page::Settings, cx);
            }))
            .child(img(head).size(px(46.)).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(if valid.is_ok() { t.text } else { t.bad }).truncate().child(if self.settings.username.is_empty() {
                        "No nickname".to_string()
                    } else {
                        self.settings.username.clone()
                    }))
                    .child(div().text_size(px(12.)).text_color(if valid.is_ok() { t.text_3 } else { t.bad }).truncate().child(match valid {
                        Ok(()) => "Offline account",
                        Err(e) => e,
                    })),
            );

        div()
            .flex()
            .flex_col()
            .w(px(248.))
            .flex_none()
            .h_full()
            .p(px(14.))
            .gap(px(4.))
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .pt(px(4.))
                    .pb(px(14.))
                    .child(img(self.app_icon.clone()).size(px(34.)).flex_none())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child("Akulav Launcher"))
                            .child(div().text_size(px(11.5)).text_color(t.text_3).child("Minecraft modpacks")),
                    ),
            )
            .children(items)
            .children(update_chip.map(|c| div().pt(px(8.)).px(px(4.)).child(c)))
            .child(div().flex_1())
            .child(profile)
            .child(
                div()
                    .id("credit")
                    .mt(px(8.))
                    .flex()
                    .justify_center()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .text_color(t.text_3)
                    .cursor_pointer()
                    .hover({
                        let a = t.accent;
                        move |s| s.text_color(a)
                    })
                    .tooltip(tooltip("Akulav Launcher on GitHub"))
                    .on_click(|_, _, _| {
                        let _ = open::that_detached(update::REPO_URL);
                    })
                    .child(format!("v{}  ·  made by {}", update::CURRENT_VERSION, update::AUTHOR))
                    .child(icon(ph::HEART, 11., t.bad)),
            )
    }

    fn toasts_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div().absolute().top(px(16.)).right(px(16.)).w(px(360.)).flex().flex_col().gap(px(10.)).children(self.toasts.iter().rev().map(|toast| {
            let (color, glyph) = match toast.kind {
                ToastKind::Info => (t.accent, ph::INFO),
                ToastKind::Success => (t.good, ph::CHECK_CIRCLE),
                ToastKind::Warning => (t.warn, ph::WARNING),
                ToastKind::Error => (t.bad, ph::WARNING_CIRCLE),
            };
            let id = toast.id;
            div()
                .id(("toast", id as usize))
                .flex()
                .gap(px(12.))
                .p(px(14.))
                .rounded(px(R_LG - 4.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border_strong)
                .shadow_lg()
                .child(icon(glyph, 20., color))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(3.))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(toast.title.clone()))
                        .when(!toast.body.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.text_2).child(toast.body.clone())))
                        .children(toast.action.clone().map(|(label, action)| {
                            div()
                                .id(("toast-action", id as usize))
                                .mt(px(4.))
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .child(label)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.toasts.retain(|t| t.id != id);
                                    this.run_toast_action(action.clone(), cx);
                                }))
                        })),
                )
                .child(icon_button(("toast-x", id as usize), &t, ph::X, 24., "").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.toasts.retain(|t| t.id != id);
                    cx.notify();
                })))
        }))
    }

    /// A centred dialog over a dimmed window. Clicking outside closes it.
    fn modal(&self, id: &'static str, body: impl IntoElement, on_close: impl Fn(&mut Self, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .id(id)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.scrim)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                on_close(this, cx);
                cx.notify();
            }))
            .child(
                div()
                    .id((id, 1usize))
                    .w(px(440.))
                    .p(px(26.))
                    .rounded(px(R_LG))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_lg()
                    // clicks inside the dialog don't reach the backdrop
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(body),
            )
    }

    fn confirm_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let confirm = self.confirm.as_ref()?;
        let t = self.theme;
        let (title, body, label) = match confirm {
            Confirm::Uninstall(name) => (
                format!("Uninstall {name}?"),
                "This deletes the pack's folder, including worlds, screenshots and settings saved inside it. This can't be undone.".to_string(),
                "Uninstall",
            ),
            Confirm::ResetSettings => {
                ("Reset all settings?".into(), "Nickname, modpack source and every pack's settings go back to defaults. Installed packs are kept.".into(), "Reset")
            }
            Confirm::UninstallLauncher => (
                "Uninstall Akulav Launcher?".into(),
                "The launcher closes and its uninstaller starts. It removes the launcher and its shortcuts, and asks whether to keep your modpacks and worlds.".into(),
                "Uninstall",
            ),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title_text(&t, title, 19.))
            .child(div().text_size(px(13.5)).text_color(t.text_2).child(body))
            .child(
                div()
                    .mt(px(14.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(button("confirm-no", &t, Kind::Ghost, "", "Cancel", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.confirm = None;
                        cx.notify();
                    })))
                    .child(button("confirm-yes", &t, Kind::Danger, ph::TRASH, label, true).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.confirm_yes(window, cx)))),
            );
        Some(self.modal("confirm", content, |this, _| this.confirm = None, cx))
    }

    fn update_dialog(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.show_update_dialog {
            return None;
        }
        let info = self.update.info()?.clone();
        let t = self.theme;
        let busy = self.job.is_some() || self.game.is_some();
        let actions = match &self.update {
            UpdateState::Available(_) | UpdateState::None => div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(button("upd-later", &t, Kind::Ghost, "", "Later", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.show_update_dialog = false;
                    cx.notify();
                })))
                .child(button("upd-get", &t, Kind::Primary, ph::DOWNLOAD_SIMPLE, "Download update", true).on_click(cx.listener({
                    let info = info.clone();
                    move |this, _: &ClickEvent, _, cx| {
                        this.update = UpdateState::Downloading { info: info.clone(), done: 0, total: 0 };
                        jobs::spawn_update_download(this.rt.handle(), info.clone(), this.reporter.clone());
                        cx.notify();
                    }
                }))),
            UpdateState::Downloading { done, total, .. } => {
                let frac = (*total > 0).then(|| *done as f32 / *total as f32);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(match frac {
                        Some(f) => format!("Downloading… {:.0}%  ·  {} / {}", f * 100.0, system::format_bytes(*done), system::format_bytes(*total)),
                        None => format!("Downloading… {}", system::format_bytes(*done)),
                    }))
                    .child(progress_bar(&t, frac, 6.))
                    .child(div().flex().justify_end().child(button("upd-hide", &t, Kind::Ghost, "", "Hide", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.show_update_dialog = false;
                        cx.notify();
                    }))))
            }
            UpdateState::Ready { path, .. } => {
                let path = path.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().flex().items_center().gap(px(8.)).text_color(t.good).font_weight(FontWeight::SEMIBOLD).child(icon(ph::CHECK_CIRCLE, 18., t.good)).child("Downloaded and verified"))
                    .when(busy, |d| d.child(div().text_size(px(12.5)).text_color(t.warn).child("Finish playing first: restarting now would stop tracking the running game.")))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(button("upd-later2", &t, Kind::Ghost, "", "Later", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.show_update_dialog = false;
                                cx.notify();
                            })))
                            .child(button("upd-apply", &t, Kind::Primary, ph::ARROW_CLOCKWISE, "Restart & update", !busy).when(!busy, |b| {
                                b.on_click(cx.listener({
                                    let info = info.clone();
                                    move |this, _: &ClickEvent, window, cx| {
                                        this.save_settings_now();
                                        match install::apply_update(&path) {
                                            Ok(()) => {
                                                this.skip_save = true;
                                                window.remove_window();
                                            }
                                            Err(e) => this.update = UpdateState::Failed { info: info.clone(), error: format!("{e:#}") },
                                        }
                                        cx.notify();
                                    }
                                }))
                            })),
                    )
            }
            UpdateState::Failed { error, .. } => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().text_size(px(12.5)).text_color(t.bad).child(error.clone()))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(button("upd-close", &t, Kind::Ghost, "", "Close", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.show_update_dialog = false;
                            cx.notify();
                        })))
                        .child(button("upd-retry", &t, Kind::Primary, ph::ARROW_CLOCKWISE, "Try again", true).on_click(cx.listener({
                            let info = info.clone();
                            move |this, _: &ClickEvent, _, cx| {
                                this.update = UpdateState::Downloading { info: info.clone(), done: 0, total: 0 };
                                jobs::spawn_update_download(this.rt.handle(), info.clone(), this.reporter.clone());
                                cx.notify();
                            }
                        }))),
                ),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(div().size(px(46.)).flex().items_center().justify_center().rounded(px(R_SM + 2.)).bg(t.accent_soft).child(icon(ph::ROCKET_LAUNCH, 24., t.accent)))
                    .child(div().flex().flex_col().child(kicker(&t, "Launcher update")).child(title_text(&t, format!("Version {}", info.version), 20.))),
            )
            .child(div().text_size(px(13.5)).text_color(t.text_2).child(format!(
                "You have {}. The update downloads in the background, then installs into the same folder and restarts the launcher. Nothing to click through.",
                update::CURRENT_VERSION
            )))
            .child(div().mt(px(6.)).child(actions));
        Some(self.modal("update", content, |this, _| this.show_update_dialog = false, cx))
    }
}

/// A heading in the display face.
pub fn title_text(t: &Theme, text: impl Into<SharedString>, size: f32) -> impl IntoElement {
    title(t, text, size)
}

impl Focusable for Launcher {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(debug_assertions)]
        if std::env::var_os("AKULAV_TRACE_RENDER").is_some() {
            eprintln!("render {:?}", Instant::now());
        }
        for cmd in self.window_cmds.drain(..) {
            match cmd {
                WindowCmd::Minimize => window.minimize_window(),
                WindowCmd::Restore => window.activate_window(),
                WindowCmd::Close => {
                    self.skip_save = true;
                    window.remove_window();
                }
            }
        }
        let t = self.theme;
        let page: gpui::AnyElement = match self.page {
            Page::Home => self.home_page(window, cx).into_any_element(),
            Page::Console => self.console_page(window, cx).into_any_element(),
            Page::Settings => self.settings_page(window, cx).into_any_element(),
        };
        let confirm = self.confirm_view(cx);
        let update = self.update_dialog(cx);
        let sidebar = self.sidebar(cx);
        let toasts = self.toasts_view(cx);
        div()
            .id("root")
            .key_context("Launcher")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &GoPlay, _, cx| this.go(Page::Home, cx)))
            .on_action(cx.listener(|this, _: &GoConsole, _, cx| this.go(Page::Console, cx)))
            .on_action(cx.listener(|this, _: &GoSettings, _, cx| this.go(Page::Settings, cx)))
            .on_action(cx.listener(|this, _: &PlaySelected, _, cx| {
                if this.page == Page::Home && this.confirm.is_none() {
                    this.click();
                    this.start_job(JobKind::Launch, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ReloadPacks, _, cx| {
                this.reload_modpacks();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.confirm.take().is_none() && !std::mem::take(&mut this.show_update_dialog) {
                    this.drawer_open = false;
                    window.focus(&this.focus);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                this.go(Page::Console, cx);
                window.focus(&this.filter_input.focus_handle(cx));
            }))
            .size_full()
            .relative()
            .flex()
            .bg(t.bg)
            .text_color(t.text)
            .font_family(super::fonts().ui)
            .text_size(px(14.))
            .child(sidebar)
            .child(div().flex_1().h_full().min_w(px(0.)).relative().child(page))
            .child(toasts)
            .children(update)
            .children(confirm)
    }
}

/// Used by pages: the wallpaper, cut to fill.
pub fn wallpaper(image: Arc<Image>) -> impl IntoElement {
    img(image).absolute().inset_0().size_full().object_fit(ObjectFit::Cover)
}
