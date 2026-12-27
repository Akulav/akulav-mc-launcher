//! The Play page: the selected pack over the wallpaper, the library, the play bar and the pack
//! settings in a panel beside it.

use egui_phosphor::regular as ph;
use gpui::{div, img, linear_color_stop, linear_gradient, prelude::*, px, ClickEvent, Context, FontWeight, Window};

use super::app::{wallpaper, JobKind, Launcher, LoadState, Page};
use super::theme::{page_width, alpha, mix, GAP, R_LG, R_SM};
use super::widgets::*;
use crate::launcher::events::ProgressUnit;
use crate::launcher::minecraft::loader::LoaderSpec;
use crate::launcher::modpacks::PackStatus;
use crate::launcher::settings::{max_ram_mb, recommended_ram_mb, AfterLaunch, DEFAULT_JVM_ARGS};
use crate::launcher::system::{self, format_bytes};
use crate::ui::home::format_duration;

/// The narrowest window that keeps the pack settings docked beside the Play page.
const DOCK_MIN_WIDTH: f32 = 1100.;

fn time_ago(t: chrono::DateTime<chrono::Utc>) -> String {
    let d = chrono::Utc::now().signed_duration_since(t);
    if d.num_days() > 0 {
        format!("{}d ago", d.num_days())
    } else if d.num_hours() > 0 {
        format!("{}h ago", d.num_hours())
    } else if d.num_minutes() > 0 {
        format!("{}m ago", d.num_minutes())
    } else {
        "just now".into()
    }
}

impl Launcher {
    pub fn home_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let base = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .child(wallpaper(self.background.clone()))
            // fade towards the bottom so text and panels read on any part of the picture
            .child(div().absolute().inset_0().bg(linear_gradient(180., linear_color_stop(alpha(t.surface, 0.1), 0.), linear_color_stop(alpha(t.surface, 0.97), 0.85))))
            // The panel's round corners. A picture cut to fill can't have them itself, so a frame in
            // the window's colour lies on top: its outer part is cut off, the inner edge is round.
            .child(div().absolute().inset(px(-R_LG)).border(px(R_LG)).border_color(t.bg).rounded(px(R_LG * 2.)));

        let state_page = |head: String, body: Option<String>, actions: Option<gpui::AnyElement>| {
            div()
                .absolute()
                .inset_0()
                .p(px(32.))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(10.))
                .child(title(&t, head, 32.))
                .children(body.map(|b| div().max_w(px(560.)).text_size(px(14.)).text_color(t.dim).child(b)))
                .children(actions)
        };

        match self.packs_state {
            LoadState::NoList => {
                let actions = div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(6.))
                    .w(px((page_width(window) - 64.).min(560.)))
                    .child(div().flex_1().min_w(px(0.)).child(self.list_url_input.clone()))
                    .child(button("add-list", &t, Kind::Primary, ph::PLUS, "Add", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.apply_list_url(cx);
                        cx.notify();
                    })))
                    .into_any_element();
                let body = "Paste the link of a modpack list. Whoever makes your modpacks can give you one. You can change it later in Settings.";
                return base.child(state_page("Add your modpack list".into(), Some(body.into()), Some(actions)));
            }
            LoadState::Loading if self.packs.is_empty() => {
                return base.child(state_page("Loading modpacks…".into(), None, Some(div().w(px(380.)).child(progress_bar(&t, None, 4.)).into_any_element())));
            }
            LoadState::Failed if self.packs.is_empty() => {
                let actions = div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(6.))
                    .child(button("retry", &t, Kind::Primary, ph::ARROW_CLOCKWISE, "Try again", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.click();
                        this.reload_modpacks();
                        cx.notify();
                    })))
                    .child(button("source", &t, Kind::Ghost, ph::GEAR_SIX, "Modpack source", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.settings_tab = 1;
                        this.go(Page::Settings, cx);
                    })))
                    .into_any_element();
                return base.child(state_page("Couldn't load the modpacks".into(), self.packs_error.clone(), Some(actions)));
            }
            _ => {}
        }
        let Some(pack) = self.selected_pack().cloned() else {
            return base.child(state_page("No modpacks yet".into(), Some("The modpack list is empty.".into()), None));
        };
        self.sync_jvm_input(cx);
        let total = self.total_ram_mb;
        let status = self.installed.status(&pack);
        let spec = LoaderSpec::parse(&pack.api);
        let ps = self.settings.pack(&pack.name, total).clone();
        // With the pack settings open the page gets narrower: dock them beside it when there is room,
        // else lay them over its right edge; a narrow page gets a compact play bar.
        let width = f32::from(window.viewport_size().width);
        let docked = width >= DOCK_MIN_WIDTH;
        let compact = self.drawer_open && docked && width < 1400.;

        // ---- hero
        let mut chips = vec![chip(&t, ph::CUBE, spec.display(), t.text)];
        if let Some(mc) = spec.minecraft_version().filter(|_| !matches!(spec, LoaderSpec::Vanilla(_))) {
            chips.push(chip(&t, ph::GAME_CONTROLLER, format!("Minecraft {mc}"), t.text));
        }
        chips.push(chip(&t, ph::TAG, format!("v{}", pack.version), t.text));
        chips.push(match &status {
            PackStatus::UpToDate => chip(&t, ph::CHECK_CIRCLE, "Installed", t.good),
            PackStatus::UpdateAvailable { installed } => chip(&t, ph::ARROW_CIRCLE_UP, format!("Update {installed} → {}", pack.version), t.warn),
            PackStatus::NotInstalled => chip(&t, ph::DOWNLOAD_SIMPLE, "Not installed", t.dim),
        });
        if ps.play_seconds > 0 {
            chips.push(chip(&t, ph::CLOCK, format!("{} played", format_duration(ps.play_seconds)), t.dim));
        }
        if self.packs_from_cache {
            chips.push(chip(&t, ph::CLOUD_SLASH, "Saved list", t.warn));
        }
        let desc = pack.description.clone().unwrap_or_else(|| match &status {
            PackStatus::NotInstalled => format!("Press Install to download {} and everything it needs. Java and Minecraft are set up automatically.", pack.name),
            PackStatus::UpdateAvailable { .. } => "A new version of this pack is out. Your worlds, screenshots and options are kept when updating.".into(),
            PackStatus::UpToDate => match ps.last_played {
                Some(when) => format!("Last played {}. Everything is up to date.", time_ago(when)),
                None => "Everything is installed and ready to go.".into(),
            },
        });
        let hero = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .max_w(px(760.))
            .child(title(&t, pack.name.clone(), if compact { 34. } else { 44. }))
            .child(div().text_size(px(15.)).text_color(t.text).child(desc))
            .child(div().flex().flex_wrap().gap(px(6.)).children(chips));

        // ---- library
        let selected = pack.name.clone();
        let busy = self.busy();
        let cards: Vec<_> = self
            .packs
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let st = self.installed.status(p);
                let sel = p.name == selected;
                let (dot, sub) = match st {
                    PackStatus::UpToDate => (t.good, format!("v{} · installed", p.version)),
                    PackStatus::UpdateAvailable { .. } => (t.warn, format!("v{} · update", p.version)),
                    PackStatus::NotInstalled => (t.dim, format!("v{}", p.version)),
                };
                let name = p.name.clone();
                div()
                    .id(("pack", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(12.))
                    .w(px(240.))
                    .p(px(10.))
                    .rounded(px(R_LG))
                    .bg(if sel { t.selected } else { t.glass })
                    .when(!busy && !sel, |d| d.cursor_pointer().hover(move |s| s.bg(t.raised)))
                    .when(!busy, |d| {
                        d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if this.settings.selected_pack.as_deref() != Some(name.as_str()) {
                                this.click();
                                this.settings.selected_pack = Some(name.clone());
                                this.mark_dirty(cx);
                            }
                        }))
                    })
                    .child(pack_tile(&p.name, 44.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .gap(px(3.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).truncate().child(p.name.clone()))
                            .child(div().flex().items_center().gap(px(6.)).child(div().size(px(7.)).rounded_full().bg(dot)).child(div().text_size(px(12.5)).text_color(t.dim).child(sub))),
                    )
            })
            .collect();
        let library = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().gap(px(8.)).items_center().child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Library")).child(caption(&t, self.packs.len().to_string())))
            .child(div().id("library").flex().gap(px(10.)).overflow_x_scroll().pb(px(4.)).children(cards));

        // ---- play bar
        let head = self.head(108, -0.55, 0.32);
        let play_bar = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .h(px(80.))
            .px(px(16.))
            .rounded(px(R_LG))
            .bg(t.glass)
            .when(!compact, |d| d.child(img(head).size(px(48.)).flex_none()))
            .child(div().flex_1().min_w(px(0.)).child(self.status_block(&status, &ps, compact)))
            .child(icon_button("open-folder", &t, ph::FOLDER_OPEN, 38., "Open pack folder").on_click(cx.listener({
                let name = pack.name.clone();
                move |this, _: &ClickEvent, _, _| system::open_path(&this.paths.instance_dir(&name))
            })))
            .child(
                icon_button("pack-settings", &t, ph::SLIDERS_HORIZONTAL, 38., "Pack settings")
                    .when(self.drawer_open, |d| d.bg(t.selected))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.click();
                        this.drawer_open = !this.drawer_open;
                        cx.notify();
                    })),
            )
            .child(self.play_button(&status, cx).when(compact, |d| d.w(px(160.))));

        let content = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .justify_end()
            .gap(px(20.))
            .p(px(24.))
            .child(div().flex_1())
            .child(hero)
            .child(library)
            .child(play_bar);

        // The pack settings are a panel beside the page, which makes room for them instead of being
        // covered. In a narrow window they lie over its right side.
        let drawer = (self.drawer_open).then(|| self.pack_drawer(&pack, window, cx));
        if docked {
            div().size_full().flex().gap(px(GAP)).child(base.flex_1().min_w(px(0.)).child(content)).children(drawer)
        } else {
            div().size_full().relative().child(base.child(content)).children(drawer.map(|d| {
                // the same gap in the window's colour as between docked panels
                div().occlude().absolute().top_0().right_0().h_full().pl(px(GAP)).bg(t.bg).child(d)
            }))
        }
    }

    fn status_block(&self, status: &PackStatus, ps: &crate::launcher::settings::PackSettings, compact: bool) -> impl IntoElement {
        let t = self.theme;
        if let Some(job) = &self.job {
            let (frac, detail) = match &job.progress {
                Some(p) if p.total > 0 => {
                    let f = p.done as f32 / p.total as f32;
                    let detail = match p.unit {
                        ProgressUnit::Bytes => {
                            let mut s = format!("{} / {}", format_bytes(p.done), format_bytes(p.total));
                            if job.rate.bytes_per_sec > 1.0 {
                                let eta = (p.total.saturating_sub(p.done)) as f64 / job.rate.bytes_per_sec;
                                s.push_str(&format!("  ·  {}/s  ·  {} left", format_bytes(job.rate.bytes_per_sec as u64), format_duration(eta as u64)));
                            }
                            s
                        }
                        ProgressUnit::Items => format!("{} / {} files", p.done, p.total),
                    };
                    (Some(f), detail)
                }
                Some(p) if p.unit == ProgressUnit::Bytes && p.done > 0 => (None, format_bytes(p.done)),
                _ => (None, String::new()),
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).truncate().child(job.stage.clone()))
                        .children(frac.map(|f| div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.blue).child(format!("{:.0}%", f * 100.0)))),
                )
                .child(progress_bar(&t, frac, 5.))
                .child(div().text_size(px(12.5)).text_color(t.dim).truncate().child(detail));
        }
        if let Some(game) = &self.game {
            return div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().size(px(9.)).rounded_full().bg(t.good))
                        .child(div().min_w(px(0.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).truncate().child(format!("Playing {}", game.pack))),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(t.dim)
                        .truncate()
                        .child(format!("Session {}  ·  as {}", format_duration(game.started.elapsed().as_secs()), self.settings.username)),
                );
        }
        let (head, color) = match status {
            PackStatus::UpToDate => ("Ready to play", t.text),
            PackStatus::UpdateAvailable { .. } => ("Update available", t.warn),
            PackStatus::NotInstalled => ("Not installed yet", t.text),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(color).truncate().child(head))
            .child(div().w_full().text_size(px(12.5)).text_color(t.dim).truncate().child(format!(
                "{}{:.1} GB RAM  ·  {}",
                // no room for the name beside docked pack settings; the sidebar shows it too
                if compact { String::new() } else { format!("{}  ·  ", self.settings.username) },
                ps.ram_mb as f32 / 1024.0,
                if ps.custom_resolution { format!("{}×{}", ps.width, ps.height) } else { "default window".into() }
            )))
    }

    fn play_button(&self, status: &PackStatus, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let t = self.theme;
        let base = div()
            // a new id when it turns into Cancel, else the old tooltip stays up
            .id(if self.job.is_some() { "cancel" } else { "play" })
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .w(px(190.))
            .h(px(48.))
            .rounded(px(R_SM))
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD);
        if let Some(job) = &self.job {
            let frac = job.progress.as_ref().filter(|p| p.total > 0).map(|p| p.done as f32 / p.total as f32);
            let stopping = job.cancel.is_cancelled();
            let label = match job.kind {
                _ if stopping => "Cancelling…".to_string(),
                JobKind::Cleanup => "One moment…".into(),
                JobKind::Repair => "Repairing…".into(),
                JobKind::Launch => frac.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_else(|| "Preparing…".into()),
            };
            let base = base.bg(t.raised).text_color(t.text);
            if stopping || job.kind == JobKind::Cleanup {
                return base.child(label);
            }
            let bad = mix(t.raised, t.bad, 0.2);
            return base
                .relative()
                .overflow_hidden()
                .cursor_pointer()
                .hover(move |s| s.bg(bad))
                .tooltip(tooltip("Cancel (downloaded files are kept)"))
                .children(frac.map(|f| div().absolute().left(px(0.)).top(px(0.)).bottom(px(0.)).w(gpui::relative(f)).bg(alpha(t.accent, 0.4))))
                .child(div().relative().flex().items_center().gap(px(10.)).child(label).child(icon(ph::X, 14., t.dim)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(j) = &this.job {
                        j.cancel.cancel();
                    }
                    cx.notify();
                }));
        }
        if self.game.is_some() {
            return base.bg(alpha(t.good, 0.16)).text_color(t.good).child(icon(ph::GAME_CONTROLLER, 18., t.good)).child("Running");
        }
        let (glyph, label) = match status {
            PackStatus::UpToDate => (ph::PLAY, "Play"),
            PackStatus::UpdateAvailable { .. } => (ph::ARROW_CIRCLE_UP, "Update & play"),
            PackStatus::NotInstalled => (ph::DOWNLOAD_SIMPLE, "Install"),
        };
        let hover = t.accent_hover;
        let t2 = t;
        base.bg(t.accent)
            .text_color(t.on_accent)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus(move |s| s.shadow(ring(&t2)))
            .tooltip(tooltip("Ctrl+Enter"))
            .child(icon(glyph, 18., t.on_accent))
            .child(label)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.click();
                this.start_job(JobKind::Launch, cx);
            }))
    }

    fn pack_drawer(&mut self, pack: &crate::launcher::modpacks::Modpack, _window: &mut Window, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let t = self.theme;
        let total = self.total_ram_mb;
        let locked = self.busy() || self.game.as_ref().is_some_and(|g| g.pack == pack.name);
        let ps = self.settings.pack(&pack.name, total).clone();
        let name = pack.name.clone();
        self.jvm_input.update(cx, |i, _| i.disabled = locked);

        // Memory: half a GB steps, from 1 GB up to what the computer has minus 1 GB for the system.
        let max_mb = max_ram_mb(total);
        let rec = recommended_ram_mb(total).min(max_mb);
        let step = |delta: i64| {
            let name = name.clone();
            cx.listener(move |this: &mut Launcher, _: &ClickEvent, _, cx| {
                let total = this.total_ram_mb;
                let max = max_ram_mb(total) as i64;
                let ps = this.settings.pack(&name, total);
                ps.ram_mb = (ps.ram_mb as i64 + delta).clamp(1024, max) as u32;
                this.mark_dirty(cx);
            })
        };
        let down = step(-512);
        let up = step(512);
        let memory = group(&t)
            .child(
                row().child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(6.))
                        .child(div().text_size(px(24.)).font_weight(FontWeight::BOLD).text_color(t.text).child(format!("{:.1} GB", ps.ram_mb as f32 / 1024.0)))
                        .child(div().text_size(px(12.5)).text_color(t.dim).child(format!("of {:.0} GB", total as f32 / 1024.0))),
                )
                .child(stepper(
                    "ram",
                    &t,
                    String::new(),
                    ps.ram_mb > 1024,
                    ps.ram_mb < max_mb,
                    !locked,
                    move |w, cx| down(&ClickEvent::default(), w, cx),
                    move |w, cx| up(&ClickEvent::default(), w, cx),
                ))
                .pt(px(6.)),
            )
            .child(div().px(px(16.)).child(progress_bar(&t, Some(ps.ram_mb as f32 / total.max(1) as f32), 4.)))
            .child(
                row()
                    .min_h(px(44.))
                    .py(px(6.))
                    .child(div().text_size(px(12.5)).text_color(t.dim).child(format!("Recommended: {:.1} GB", rec as f32 / 1024.0)))
                    .when(ps.ram_mb != rec && !locked, |d| {
                        d.child(button("ram-rec", &t, Kind::Ghost, "", "Use recommended", true).h(px(28.)).px(px(10.)).text_size(px(12.5)).on_click(cx.listener({
                            let name = name.clone();
                            move |this, _: &ClickEvent, _, cx| {
                                let total = this.total_ram_mb;
                                this.settings.pack(&name, total).ram_mb = rec;
                                this.mark_dirty(cx);
                            }
                        })))
                    }),
            )
            .when(ps.ram_mb as u64 > total * 3 / 4, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(16.))
                        .pb(px(12.))
                        .text_size(px(12.))
                        .text_color(t.warn)
                        .child(icon(ph::WARNING, 14., t.warn))
                        .child("That leaves little memory for Windows; the game may stutter."),
                )
            });

        // Window size: a switch, then the sizes as an even 2 × 2 grid.
        let res_toggle = {
            let name = name.clone();
            switch("res-toggle", &t, ps.custom_resolution, !locked, cx.listener(move |this: &mut Launcher, on: &bool, _, cx| {
                let total = this.total_ram_mb;
                this.settings.pack(&name, total).custom_resolution = *on;
                this.mark_dirty(cx);
            }).map_arg())
        };
        const PRESETS: [(u32, u32); 4] = [(1280, 720), (1600, 900), (1920, 1080), (2560, 1440)];
        let current = (ps.width, ps.height);
        let preset = |i: usize, cx: &mut Context<Self>| {
            let (w, h) = PRESETS[i];
            let selected = current == (w, h);
            let hover = t.raised;
            let name = name.clone();
            div()
                .id(("res", i))
                .flex_1()
                .h(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .rounded(px(R_SM))
                .text_size(px(13.))
                .when(selected, |d| d.bg(t.accent).text_color(t.on_accent).font_weight(FontWeight::SEMIBOLD))
                .when(!selected, |d| d.bg(t.surface).text_color(t.text))
                .when(!selected && !locked, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
                .when(locked, |d| d.opacity(0.45))
                .child(format!("{w} × {h}"))
                .when(!locked, |d| {
                    d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let total = this.total_ram_mb;
                        let ps = this.settings.pack(&name, total);
                        (ps.width, ps.height) = (w, h);
                        this.mark_dirty(cx);
                    }))
                })
        };
        let display = group(&t).child(row().child(row_text(&t, "Custom window size", "Otherwise Minecraft picks its own")).child(res_toggle)).when(ps.custom_resolution, |d| {
            let grid = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(16.))
                .pb(px(14.))
                .child(div().flex().gap(px(6.)).child(preset(0, cx)).child(preset(1, cx)))
                .child(div().flex().gap(px(6.)).child(preset(2, cx)).child(preset(3, cx)))
                .when(!PRESETS.contains(&current), |d| {
                    d.child(div().text_size(px(12.)).text_color(t.dim).child(format!("Currently {} × {} (set by hand in settings.json)", current.0, current.1)))
                });
            d.child(grid)
        });

        // After launch: one row per choice, the current one ticked.
        let after = group(&t).children(AfterLaunch::ALL.iter().enumerate().map(|(i, &a)| {
            let selected = ps.after_launch == a;
            let name = name.clone();
            div()
                .id(("after", i))
                .when(i > 0, |d| d.border_t_1().border_color(t.line))
                .h(px(40.))
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(13.5))
                .text_color(if selected { t.text } else { t.dim })
                .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!selected && !locked, |d| d.cursor_pointer().hover(move |s| s.bg(t.hover)))
                .when(locked, |d| d.opacity(0.45))
                .child(
                    div()
                        .size(px(16.))
                        .flex_none()
                        .rounded_full()
                        .bg(if selected { t.accent } else { t.raised })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |d| d.child(div().size(px(6.)).rounded_full().bg(t.on_accent))),
                )
                .child(a.label())
                .when(!locked, |d| {
                    d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let total = this.total_ram_mb;
                        this.settings.pack(&name, total).after_launch = a;
                        this.mark_dirty(cx);
                    }))
                })
        }));

        // JVM arguments
        let jvm_reset = (ps.jvm_args != DEFAULT_JVM_ARGS && !locked).then(|| {
            button("jvm-reset", &t, Kind::Subtle, ph::ARROW_COUNTER_CLOCKWISE, "Reset", true).h(px(24.)).px(px(8.)).text_size(px(12.)).on_click(cx.listener({
                let name = name.clone();
                move |this, _: &ClickEvent, _, cx| {
                    let total = this.total_ram_mb;
                    this.settings.pack(&name, total).jvm_args = DEFAULT_JVM_ARGS.into();
                    this.jvm_input.update(cx, |i, cx| i.set_text(DEFAULT_JVM_ARGS, cx));
                    this.mark_dirty(cx);
                }
            }))
        });
        let jvm = group(&t).child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(16.))
                .child(self.jvm_input.clone())
                .child(div().text_size(px(12.)).text_color(t.dim).child("Memory (-Xmx) comes from the Memory setting above.")),
        );

        // Details of what's installed
        let info = self.installed.packs.get(&pack.name).map(|inst| {
            let kv = |i: usize, k: &'static str, v: String| {
                row()
                    .h(px(38.))
                    .when(i > 0, |d| d.border_t_1().border_color(t.line))
                    .text_size(px(13.))
                    .child(div().flex_none().text_color(t.dim).child(k))
                    .child(div().min_w(px(0.)).truncate().text_color(t.text).child(v))
            };
            group(&t)
                .child(kv(0, "Version", format!("v{}", inst.version)))
                .child(kv(1, "Loader", inst.resolved_version.clone().unwrap_or(inst.api.clone())))
                .child(kv(2, "Installed", inst.installed_at.with_timezone(&chrono::Local).format("%d %b %Y, %H:%M").to_string()))
                .child(kv(3, "Play time", format_duration(ps.play_seconds)))
        });

        // Actions, pinned to the bottom of the sheet
        let installed = self.installed.packs.contains_key(&pack.name);
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(20.))
            .py(px(14.))
            .border_t_1()
            .border_color(t.line)
            .child(button("drawer-folder", &t, Kind::Ghost, ph::FOLDER_OPEN, "Folder", true).on_click(cx.listener({
                let name = name.clone();
                move |this, _: &ClickEvent, _, _| system::open_path(&this.paths.instance_dir(&name))
            })))
            .child(button("repair", &t, Kind::Ghost, ph::WRENCH, "Repair", !locked).tooltip(tooltip("Re-download the pack and verify every game file")).when(!locked, |b| {
                b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.click();
                    this.start_job(JobKind::Repair, cx);
                }))
            }))
            .child(div().flex_1())
            .when(installed, |d| {
                d.child(button("uninstall", &t, Kind::Danger, ph::TRASH, "Uninstall", !locked).when(!locked, |b| {
                    b.on_click(cx.listener({
                        let name = name.clone();
                        move |this, _: &ClickEvent, _, cx| {
                            this.confirm = Some(super::app::Confirm::Uninstall(name.clone()));
                            cx.notify();
                        }
                    }))
                }))
            });

        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(20.))
            .pt(px(18.))
            .pb(px(14.))
            .child(pack_tile(&pack.name, 40.))
            .child(div().flex().flex_col().flex_1().min_w(px(0.)).gap(px(1.)).child(title(&t, pack.name.clone(), 16.).truncate()).child(caption(&t, "Pack settings")))
            .child(icon_button("drawer-close", &t, ph::X, 32., "Close (Esc)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.drawer_open = false;
                cx.notify();
            })));

        let body = div()
            .id("drawer-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(20.))
            .pt(px(4.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(locked, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .p(px(12.))
                        .rounded(px(R_SM))
                        .bg(alpha(t.warn, 0.14))
                        .text_size(px(12.5))
                        .text_color(t.text)
                        .child(icon(ph::LOCK_SIMPLE, 16., t.warn))
                        .child("Locked while this pack is being prepared or played."),
                )
            })
            .child(section(&t, ph::MEMORY, "Memory", None).child(memory))
            .child(section(&t, ph::MONITOR, "Display", None).child(display))
            .child(section(&t, ph::ROCKET_LAUNCH, "When the game starts", None).child(after))
            .child(section(&t, ph::COFFEE, "Java arguments", jvm_reset.map(|b| b.into_any_element())).child(jvm))
            .children(info.map(|i| section(&t, ph::INFO, "Installed", None).child(i)));

        div()
            .id("drawer")
            // over the page in a narrow window: what lies below must not be pressed through it
            .occlude()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(380.))
            .h_full()
            .rounded(px(R_LG))
            .bg(t.surface)
            .child(header)
            .child(body)
            .child(footer)
    }
}

/// A labelled block of the drawer: an icon and small title, an optional control on the right, then
/// the content.
fn section(t: &super::theme::Theme, glyph: &'static str, text: &'static str, trailing: Option<gpui::AnyElement>) -> gpui::Div {
    div().flex().flex_col().gap(px(8.)).child(
        div()
            .flex()
            .items_center()
            .h(px(24.))
            .gap(px(8.))
            .child(icon(glyph, 15., t.blue))
            .child(div().flex_1().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(text))
            .children(trailing),
    )
}

/// A rounded group that holds rows, like the Settings cards.
fn group(t: &super::theme::Theme) -> gpui::Div {
    div().flex().flex_col().rounded(px(R_LG)).bg(t.bg).overflow_hidden()
}

/// A row in a group: content on the left, a control on the right.
fn row() -> gpui::Div {
    div().flex().items_center().justify_between().gap(px(12.)).min_h(px(52.)).px(px(16.))
}

fn row_text(t: &super::theme::Theme, title: &'static str, desc: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .gap(px(1.))
        .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(title))
        .child(div().text_size(px(12.)).text_color(t.dim).child(desc))
}

/// Turn a `cx.listener` taking `&T` into the `Fn(T, …)` the widgets want.
pub trait MapArg<T> {
    fn map_arg(self) -> impl Fn(T, &mut Window, &mut gpui::App) + 'static;
}

impl<T: 'static, F: Fn(&T, &mut Window, &mut gpui::App) + 'static> MapArg<T> for F {
    fn map_arg(self) -> impl Fn(T, &mut Window, &mut gpui::App) + 'static {
        move |v, w, cx| self(&v, w, cx)
    }
}
