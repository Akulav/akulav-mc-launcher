//! The root view: launcher state, background events, the sidebar, toasts and dialogs.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use egui_phosphor::regular as ph;
use futures::StreamExt;
use gpui::{
    actions, div, img, prelude::*, px, AnyWindowHandle, App, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, Image, ImageFormat, KeyBinding, ObjectFit, RenderImage,
    SharedString, Subscription, Task, UniformListScrollHandle, Window,
};

use super::head;
use super::input::{InputEvent, TextInput};
use super::theme::{alpha, Theme, GAP, R_LG, R_SM, R_XL, SIDEBAR};
use super::widgets::*;
use super::CurrentTheme;
use crate::launcher::events::{Cancel, Event, LogLevel, LogLine, LogSource, Progress, ProgressUnit, Reporter};
use crate::launcher::hardware::{Gpu, JavaInstall};
use crate::launcher::install::{self, StartupInfo};
use crate::launcher::jobs::{self, LaunchRequest};
use crate::launcher::modpacks::{InstalledDb, Modpack, MODPACK_LIST_EXAMPLE};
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
    /// Deleting files (a pack, the cache). Can't be cancelled.
    Cleanup,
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
    /// The user hasn't added a modpack list yet.
    NoList,
    Loading,
    Ready,
    Failed,
}

/// Something only the window can do, asked for while events are handled.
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
    window: AnyWindowHandle,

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
        let list_url_input = cx.new(|cx| TextInput::new(cx, settings.modpack_list_url.clone().unwrap_or_default(), MODPACK_LIST_EXAMPLE));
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
            super::color_title_bar(window, &this.theme);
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
            window: window.window_handle(),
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
        jobs::spawn_update_check(app.rt.handle(), app.reporter.clone(), false);
        jobs::spawn_hardware_scan(app.rt.handle(), app.reporter.clone());
        // Look for a newer launcher every two hours while it stays open.
        app._tasks.push(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(2 * 3600)).await;
            if this.update(cx, |this, _| jobs::spawn_update_check(this.rt.handle(), this.reporter.clone(), false)).is_err() {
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
                ("confirm", _) => app.confirm = Some(Confirm::ResetSettings),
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

    pub fn reload_modpacks(&mut self) {
        let Some(url) = self.settings.list_url() else {
            self.packs.clear();
            self.packs_error = None;
            self.packs_from_cache = false;
            self.packs_state = LoadState::NoList;
            return;
        };
        self.packs_state = LoadState::Loading;
        jobs::spawn_load_modpacks(self.rt.handle(), url, self.paths.clone(), self.reporter.clone());
    }

    pub fn apply_list_url(&mut self, cx: &mut Context<Self>) {
        self.click();
        let v = self.list_url_input.read(cx).text().trim().to_string();
        self.settings.modpack_list_url = (!v.is_empty()).then_some(v);
        self.mark_dirty(cx);
        self.reload_modpacks();
        if let Some(url) = self.settings.list_url() {
            self.toast(cx, ToastKind::Info, "Loading modpacks", url);
        }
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

    /// Show that files are being deleted; `spawn` starts the work, which ends in `JobDone` or `JobFailed`.
    fn start_cleanup(&mut self, pack: String, stage: String, cx: &mut Context<Self>, spawn: impl FnOnce(&Self)) {
        if self.busy() {
            return;
        }
        self.job = Some(JobState { cancel: Cancel::default(), pack, kind: JobKind::Cleanup, stage, progress: None, rate: RateMeter::default() });
        spawn(self);
        cx.notify();
    }

    /// The cache holds the running game's temporary folder, so it stays while something runs.
    pub fn can_clear_cache(&self) -> bool {
        !self.busy() && self.game.is_none()
    }

    pub fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if !self.can_clear_cache() {
            return;
        }
        // a launcher update that is downloading or waiting to be installed lives there too
        let keep_update = matches!(self.update, UpdateState::Downloading { .. } | UpdateState::Ready { .. });
        self.start_cleanup(String::new(), "Clearing the cache".into(), cx, |this| {
            jobs::spawn_clear_cache(this.rt.handle(), this.paths.clone(), this.reporter.clone(), keep_update);
        });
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
                // an answer for an address that was changed in the meantime
                Event::ModpacksLoaded { url, .. } if Some(&url) != self.settings.list_url().as_ref() => {}
                Event::ModpacksLoaded { result, from_cache, .. } => match result {
                    Ok(list) => {
                        self.packs = list;
                        self.packs_state = LoadState::Ready;
                        self.packs_error = None;
                        self.packs_from_cache = from_cache;
                        if from_cache {
                            self.toast(cx, ToastKind::Warning, "Modpack list not updated", "It couldn't be loaded, so this is the last known list.");
                        }
                    }
                    Err(e) => {
                        self.packs_state = LoadState::Failed;
                        if !self.packs.is_empty() {
                            self.toast(cx, ToastKind::Error, "Couldn't load the modpack list", e.clone());
                        }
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
                Event::UpdateChecked { error: None } => self.toast(cx, ToastKind::Success, "You're up to date", format!("{} is the newest version.", update::CURRENT_VERSION)),
                Event::UpdateChecked { error: Some(e) } => self.toast(cx, ToastKind::Error, "Couldn't check for updates", e),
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
                    self.toast(cx, ToastKind::Success, message, "");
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
        self.run_window_cmds(cx);
        cx.notify();
    }

    /// Minimise, restore or close the window. Not left to the next draw: a minimised window isn't
    /// drawn, so it would never come back when the game closes.
    fn run_window_cmds(&mut self, cx: &mut Context<Self>) {
        if self.window_cmds.is_empty() {
            return;
        }
        let cmds = std::mem::take(&mut self.window_cmds);
        let (handle, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                for cmd in cmds {
                    match cmd {
                        WindowCmd::Minimize => window.minimize_window(),
                        WindowCmd::Restore => window.activate_window(),
                        WindowCmd::Close => {
                            let bounds = window.window_bounds();
                            let _ = this.update(cx, |this, _| {
                                super::save_window_state(&this.paths, bounds);
                                this.skip_save = true;
                            });
                            window.remove_window();
                        }
                    }
                }
            });
        });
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
            ToastAction::OpenFile(p) => system::open_file(&p),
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
            Confirm::Uninstall(name) => {
                self.drawer_open = false;
                self.start_cleanup(name.clone(), format!("Uninstalling {name}"), cx, |this| {
                    jobs::spawn_uninstall_pack(this.rt.handle(), this.paths.clone(), this.reporter.clone(), name);
                });
            }
            Confirm::ResetSettings => {
                self.settings = self.settings.reset(self.total_ram_mb);
                for input in [&self.list_url_input, &self.java_input] {
                    input.update(cx, |i, cx| i.set_text("", cx));
                }
                let name = self.settings.username.clone();
                self.name_input.update(cx, |i, cx| i.set_text(name, cx));
                self.jvm_input_pack = None;
                self.save_settings_now();
                self.reload_modpacks();
                self.lookup_skin_soon(cx, Duration::ZERO);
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
                        .bg(alpha(t.bad, 0.18))
                        .text_color(t.bad)
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .child(errors.min(99).to_string())
                        .into_any_element(),
                ),
                Page::Console if playing => Some(div().size(px(8.)).rounded_full().bg(t.good).into_any_element()),
                _ => None,
            };
            let hover = t.hover;
            div()
                .id(label)
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(38.))
                .px(px(12.))
                .rounded(px(R_SM))
                .cursor_pointer()
                .when(active, |d| d.bg(t.raised))
                .when(!active, |d| d.hover(move |s| s.bg(hover)))
                .tooltip(tooltip(keys))
                .child(icon(glyph, 18., if active { t.blue } else { t.dim }))
                .child(div().flex_1().text_size(px(14.)).font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(if active { t.text } else { t.dim }).child(label))
                .children(badge)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(page, cx)))
        }).collect();

        let update_chip = match &self.update {
            UpdateState::None => None,
            UpdateState::Available(i) => Some((format!("Update {} available", i.version), t.warn)),
            UpdateState::Downloading { done, total, .. } => {
                Some((if *total > 0 { format!("Downloading {:.0}%", *done as f32 * 100.0 / *total as f32) } else { "Downloading update…".into() }, t.blue))
            }
            UpdateState::Ready { .. } => Some(("Restart to update".into(), t.good)),
            UpdateState::Failed { .. } => Some(("Update failed".into(), t.bad)),
        }
        .map(|(text, color)| {
            div()
                .id("update-chip")
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(38.))
                .px(px(12.))
                .rounded(px(R_SM))
                .bg(alpha(color, 0.14))
                .cursor_pointer()
                .hover(move |s| s.bg(alpha(color, 0.22)))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(icon(ph::ARROW_CIRCLE_UP, 18., color))
                .child(div().min_w(px(0.)).truncate().child(text))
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
            .p(px(8.))
            .rounded(px(R_SM))
            .cursor_pointer()
            .hover(move |s| s.bg(t.hover))
            .tooltip(tooltip("Edit profile"))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.settings_tab = 0;
                this.go(Page::Settings, cx);
            }))
            .child(img(head).size(px(40.)).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(if valid.is_ok() { t.text } else { t.bad }).truncate().child(if self.settings.username.is_empty() {
                        "No nickname".to_string()
                    } else {
                        self.settings.username.clone()
                    }))
                    .child(div().text_size(px(12.)).text_color(if valid.is_ok() { t.dim } else { t.bad }).truncate().child(match valid {
                        Ok(()) => "Offline account",
                        Err(e) => e,
                    })),
            );

        div()
            .flex()
            .flex_col()
            .w(px(SIDEBAR))
            .flex_none()
            .h_full()
            .px(px(10.))
            .pt(px(6.))
            .pb(px(12.))
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .pb(px(14.))
                    .child(img(self.app_icon.clone()).size(px(28.)).flex_none())
                    .child(title(&t, "Akulav Launcher", 16.)),
            )
            .children(items)
            .children(update_chip.map(|c| div().pt(px(8.)).child(c)))
            .child(div().flex_1())
            .child(profile)
            .child(
                div()
                    .id("credit")
                    .mt(px(4.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .text_color(t.dim)
                    .cursor_pointer()
                    .hover({
                        let a = t.text;
                        move |s| s.text_color(a)
                    })
                    .tooltip(tooltip("Akulav Launcher on GitHub"))
                    .on_click(|_, _, _| {
                        let _ = open::that_detached(update::REPO_URL);
                    })
                    .child(format!("Made by {}", update::AUTHOR))
                    .child(div().text_color(t.heart).child("♥"))
                    .child(div().flex_1())
                    .child(update::CURRENT_VERSION),
            )
    }

    fn toasts_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div().absolute().top(px(GAP + 8.)).right(px(GAP * 2. + 8.)).w(px(360.)).flex().flex_col().gap(px(10.)).children(self.toasts.iter().rev().map(|toast| {
            let (color, glyph) = match toast.kind {
                ToastKind::Info => (t.blue, ph::INFO),
                ToastKind::Success => (t.good, ph::CHECK_CIRCLE),
                ToastKind::Warning => (t.warn, ph::WARNING),
                ToastKind::Error => (t.bad, ph::WARNING_CIRCLE),
            };
            let id = toast.id;
            div()
                .id(("toast", id as usize))
                .occlude()
                .flex()
                .gap(px(12.))
                .p(px(14.))
                .rounded(px(R_LG))
                .bg(t.raised)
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
                        .when(!toast.body.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(t.dim).child(toast.body.clone())))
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
                .child(icon_button(("toast-x", id as usize), &Theme { raised: t.raised_hover, ..t }, ph::X, 24., "").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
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
            // the page below gets no clicks, scrolling or hovering
            .occlude()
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
                    .p(px(24.))
                    .rounded(px(R_XL))
                    .bg(t.surface)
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
                ("Reset all settings?".into(), "Your modpack list's link is removed, and the nickname and every pack's settings go back to defaults. Installed packs and your play time are kept.".into(), "Reset")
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
            .child(title_text(&t, title, 18.))
            .child(div().text_size(px(14.)).text_color(t.dim).child(body))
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
                    .child(div().size(px(46.)).flex().items_center().justify_center().rounded(px(R_SM)).bg(t.selected).child(icon(ph::ROCKET_LAUNCH, 24., t.blue)))
                    .child(div().flex().flex_col().child(title_text(&t, format!("Version {}", info.version), 18.)).child(caption(&t, "Launcher update"))),
            )
            .child(div().text_size(px(14.)).text_color(t.dim).child(format!(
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
                if this.page == Page::Home && this.confirm.is_none() && !this.show_update_dialog {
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
            .child(div().flex_1().h_full().min_w(px(0.)).pr(px(GAP)).pb(px(GAP)).child(page))
            .child(toasts)
            .children(update)
            .children(confirm)
    }
}

/// Used by pages: the wallpaper, cut to fill.
pub fn wallpaper(image: Arc<Image>) -> impl IntoElement {
    img(image).absolute().inset_0().size_full().object_fit(ObjectFit::Cover)
}
