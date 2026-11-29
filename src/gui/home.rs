//! The Play page: the selected pack over the wallpaper, the library, the play bar and the pack
//! settings drawer.

use egui_phosphor::regular as ph;
use gpui::{div, img, linear_color_stop, linear_gradient, prelude::*, px, ClickEvent, Context, FontWeight, Window};

use super::app::{wallpaper, JobKind, Launcher, LoadState, Page};
use super::theme::{alpha, R_LG, R_SM};
use super::widgets::*;
use crate::launcher::events::ProgressUnit;
use crate::launcher::minecraft::loader::LoaderSpec;
use crate::launcher::modpacks::PackStatus;
use crate::launcher::settings::{recommended_ram_mb, AfterLaunch, DEFAULT_JVM_ARGS};
use crate::launcher::system::{self, format_bytes};
use crate::ui::home::format_duration;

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
        let base = div().size_full().relative().overflow_hidden().child(wallpaper(self.background.clone())).child(
            // darken towards the bottom so text and panels read on any part of the picture
            div().absolute().inset_0().bg(linear_gradient(180., linear_color_stop(alpha(t.bg, 0.15), 0.), linear_color_stop(alpha(t.bg, 0.9), 1.))),
        );

        let state_page = |kick: &'static str, head: String, body: Option<String>, actions: Option<gpui::AnyElement>| {
            div()
                .absolute()
                .inset_0()
                .p(px(48.))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(10.))
                .child(kicker(&t, kick))
                .child(title(&t, head, 40.))
                .children(body.map(|b| div().max_w(px(560.)).text_size(px(14.5)).text_color(t.text_2).child(b)))
                .children(actions)
        };

        match self.packs_state {
            LoadState::Loading if self.packs.is_empty() => {
                return base.child(state_page("Loading", "Fetching modpacks…".into(), None, Some(div().w(px(380.)).child(progress_bar(&t, None, 4.)).into_any_element())));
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
                return base.child(state_page("Offline", "Couldn't load modpacks".into(), self.packs_error.clone(), Some(actions)));
            }
            _ => {}
        }
        let Some(pack) = self.selected_pack().cloned() else {
            return base.child(state_page("Library", "No modpacks yet".into(), Some("The modpack list is empty.".into()), None));
        };
        self.sync_jvm_input(cx);
        let total = self.total_ram_mb;
        let status = self.installed.status(&pack);
        let spec = LoaderSpec::parse(&pack.api);
        let ps = self.settings.pack(&pack.name, total).clone();

        // ---- hero
        let mut chips = vec![chip(&t, ph::CUBE, spec.display(), t.text)];
        if let Some(mc) = spec.minecraft_version().filter(|_| !matches!(spec, LoaderSpec::Vanilla(_))) {
            chips.push(chip(&t, ph::GAME_CONTROLLER, format!("Minecraft {mc}"), t.text));
        }
        chips.push(chip(&t, ph::TAG, format!("v{}", pack.version), t.text));
        chips.push(match &status {
            PackStatus::UpToDate => chip(&t, ph::CHECK_CIRCLE, "Installed", t.good),
            PackStatus::UpdateAvailable { installed } => chip(&t, ph::ARROW_CIRCLE_UP, format!("Update {installed} → {}", pack.version), t.warn),
            PackStatus::NotInstalled => chip(&t, ph::DOWNLOAD_SIMPLE, "Not installed", t.text_2),
        });
        if ps.play_seconds > 0 {
            chips.push(chip(&t, ph::CLOCK, format!("{} played", format_duration(ps.play_seconds)), t.text_2));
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
            .child(kicker(&t, if self.packs_from_cache { "Modpack · offline" } else { "Modpack" }))
            .child(title(&t, pack.name.clone(), 52.))
            .child(div().text_size(px(15.)).text_color(t.text_2).child(desc))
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
                    PackStatus::NotInstalled => (t.text_3, format!("v{}", p.version)),
                };
                let name = p.name.clone();
                let hover = t.border_strong;
                div()
                    .id(("pack", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(12.))
                    .w(px(250.))
                    .p(px(12.))
                    .rounded(px(R_SM + 2.))
                    .bg(if sel { t.accent_soft } else { t.glass })
                    .border_1()
                    .border_color(if sel { t.accent } else { t.border })
                    .when(!busy && !sel, |d| d.cursor_pointer().hover(move |s| s.border_color(hover)))
                    .when(!busy, |d| {
                        d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if this.settings.selected_pack.as_deref() != Some(name.as_str()) {
                                this.click();
                                this.settings.selected_pack = Some(name.clone());
                                this.mark_dirty(cx);
                            }
                        }))
                    })
                    .child(pack_tile(&p.name, 48.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .gap(px(3.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).truncate().child(p.name.clone()))
                            .child(div().flex().items_center().gap(px(6.)).child(div().size(px(7.)).rounded_full().bg(dot)).child(div().text_size(px(12.)).text_color(t.text_2).child(sub))),
                    )
            })
            .collect();
        let library = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().gap(px(8.)).items_center().child(kicker(&t, "Library")).child(div().text_size(px(11.)).text_color(t.text_3).child(self.packs.len().to_string())))
            .child(div().id("library").flex().gap(px(10.)).overflow_x_scroll().pb(px(4.)).children(cards));

        // ---- play bar
        let head = self.head(108, -0.55, 0.32);
        let play_bar = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .h(px(92.))
            .px(px(20.))
            .rounded(px(R_LG))
            .bg(t.glass)
            .border_1()
            .border_color(t.border)
            .shadow_lg()
            .child(img(head).size(px(54.)).flex_none())
            .child(div().flex_1().min_w(px(0.)).child(self.status_block(&status, &ps)))
            .child(icon_button("open-folder", &t, ph::FOLDER_OPEN, 40., "Open pack folder").on_click(cx.listener({
                let name = pack.name.clone();
                move |this, _: &ClickEvent, _, _| system::open_path(&this.paths.instance_dir(&name))
            })))
            .child(icon_button("pack-settings", &t, ph::SLIDERS_HORIZONTAL, 40., "Pack settings").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.click();
                this.drawer_open = !this.drawer_open;
                cx.notify();
            })))
            .child(self.play_button(&status, cx));

        let content = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .justify_end()
            .gap(px(22.))
            .px(px(40.))
            .py(px(32.))
            .child(div().flex_1())
            .child(hero)
            .child(library)
            .child(play_bar);

        let drawer = (self.drawer_open).then(|| self.pack_drawer(&pack, window, cx));
        base.child(content).children(drawer)
    }

    fn status_block(&self, status: &PackStatus, ps: &crate::launcher::settings::PackSettings) -> impl IntoElement {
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
                        .children(frac.map(|f| div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.accent).child(format!("{:.0}%", f * 100.0)))),
                )
                .child(progress_bar(&t, frac, 5.))
                .child(div().text_size(px(12.)).text_color(t.text_2).truncate().child(detail));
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
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(format!("Playing {}", game.pack))),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(t.text_2)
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
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(head))
            .child(div().text_size(px(12.5)).text_color(t.text_2).truncate().child(format!(
                "{}  ·  {:.1} GB RAM  ·  {}",
                self.settings.username,
                ps.ram_mb as f32 / 1024.0,
                if ps.custom_resolution { format!("{}×{}", ps.width, ps.height) } else { "default window".into() }
            )))
    }

    fn play_button(&self, status: &PackStatus, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let base = div()
            .id("play")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .w(px(210.))
            .h(px(56.))
            .rounded(px(R_SM + 2.))
            .text_size(px(16.))
            .font_weight(FontWeight::BOLD);
        if let Some(job) = &self.job {
            let frac = job.progress.as_ref().filter(|p| p.total > 0).map(|p| p.done as f32 / p.total as f32);
            let label = if job.kind == JobKind::Repair {
                "Repairing…".to_string()
            } else {
                frac.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_else(|| "Preparing…".into())
            };
            let bad = t.bad_soft;
            return base
                .relative()
                .overflow_hidden()
                .bg(t.surface_3)
                .border_1()
                .border_color(alpha(t.accent, 0.5))
                .text_color(t.text)
                .cursor_pointer()
                .hover(move |s| s.bg(bad))
                .tooltip(tooltip("Cancel (downloaded files are kept)"))
                .children(frac.map(|f| div().absolute().left(px(0.)).top(px(0.)).bottom(px(0.)).w(gpui::relative(f)).bg(t.accent_soft)))
                .child(div().relative().child(label))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(j) = &this.job {
                        j.cancel.cancel();
                    }
                    cx.notify();
                }));
        }
        if self.game.is_some() {
            return base.bg(t.good_soft).border_1().border_color(alpha(t.good, 0.5)).text_color(t.good).child(icon(ph::GAME_CONTROLLER, 18., t.good)).child("Running");
        }
        let (glyph, label) = match status {
            PackStatus::UpToDate => (ph::PLAY, "Play"),
            PackStatus::UpdateAvailable { .. } => (ph::ARROW_CIRCLE_UP, "Update & play"),
            PackStatus::NotInstalled => (ph::DOWNLOAD_SIMPLE, "Install"),
        };
        let hover = t.accent_hover;
        let t2 = t;
        base.bg(linear_gradient(135., linear_color_stop(t.brand_a, 0.), linear_color_stop(t.brand_b, 1.)))
            .text_color(gpui::white())
            .cursor_pointer()
            .shadow_md()
            .hover(move |s| s.bg(hover))
            .focus(move |s| s.shadow(ring(&t2)))
            .tooltip(tooltip("Ctrl+Enter"))
            .child(icon(glyph, 18., gpui::white()))
            .child(label)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.click();
                this.start_job(JobKind::Launch, cx);
            }))
    }

    fn pack_drawer(&mut self, pack: &crate::launcher::modpacks::Modpack, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let total = self.total_ram_mb;
        let locked = self.busy() || self.game.as_ref().is_some_and(|g| g.pack == pack.name);
        let ps = self.settings.pack(&pack.name, total).clone();
        let name = pack.name.clone();
        self.jvm_input.update(cx, |i, _| i.disabled = locked);

        // Memory: half a GB steps, from 1 GB up to what the computer has minus 1 GB for the system.
        let max_mb = (total.saturating_sub(1024)).max(2048) as u32;
        let rec = recommended_ram_mb(total);
        let step = |delta: i64| {
            let name = name.clone();
            cx.listener(move |this: &mut Launcher, _: &ClickEvent, _, cx| {
                let total = this.total_ram_mb;
                let max = (total.saturating_sub(1024)).max(2048) as i64;
                let ps = this.settings.pack(&name, total);
                ps.ram_mb = (ps.ram_mb as i64 + delta).clamp(1024, max) as u32;
                this.mark_dirty(cx);
            })
        };
        let down = step(-512);
        let up = step(512);
        let memory = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(section_title(&t, ph::MEMORY, "Memory"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(6.))
                            .child(div().text_size(px(26.)).font_weight(FontWeight::BOLD).text_color(t.text).child(format!("{:.1} GB", ps.ram_mb as f32 / 1024.0)))
                            .child(div().text_size(px(12.5)).text_color(t.text_3).child(format!("of {:.0} GB", total as f32 / 1024.0))),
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
                    )),
            )
            .child(progress_bar(&t, Some(ps.ram_mb as f32 / total.max(1) as f32), 4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(12.)).text_color(t.text_3).child(format!("Recommended {:.1} GB for this computer", rec as f32 / 1024.0)))
                    .when(ps.ram_mb != rec && !locked, |d| {
                        d.child(button("ram-rec", &t, Kind::Subtle, "", "Use", true).h(px(24.)).px(px(8.)).on_click(cx.listener({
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
                d.child(div().text_size(px(12.)).text_color(t.warn).child("That leaves little memory for Windows; the game may stutter."))
            });

        // Window size
        let res_toggle = {
            let name = name.clone();
            switch("res-toggle", &t, ps.custom_resolution, !locked, cx.listener(move |this: &mut Launcher, on: &bool, _, cx| {
                let total = this.total_ram_mb;
                this.settings.pack(&name, total).custom_resolution = *on;
                this.mark_dirty(cx);
            }).map_arg())
        };
        let presets = [(1280u32, 720u32), (1600, 900), (1920, 1080), (2560, 1440)];
        let current = (ps.width, ps.height);
        let window_size = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().items_center().justify_between().child(section_title(&t, ph::MONITOR, "Custom window size")).child(res_toggle))
            .when(ps.custom_resolution, |d| {
                let name = name.clone();
                d.child(segmented(
                    "res",
                    &t,
                    &[(presets[0], "1280×720"), (presets[1], "1600×900"), (presets[2], "1920×1080"), (presets[3], "2560×1440")],
                    if presets.contains(&current) { current } else { (0, 0) },
                    !locked,
                    cx.listener(move |this: &mut Launcher, v: &(u32, u32), _, cx| {
                        let total = this.total_ram_mb;
                        let ps = this.settings.pack(&name, total);
                        (ps.width, ps.height) = *v;
                        this.mark_dirty(cx);
                    })
                    .map_arg(),
                ))
            });

        // After launch
        let after = {
            let name = name.clone();
            div().flex().flex_col().gap(px(8.)).child(section_title(&t, ph::ROCKET_LAUNCH, "When the game starts")).child(segmented(
                "after",
                &t,
                &AfterLaunch::ALL.map(|a| (a, a.label())),
                ps.after_launch,
                !locked,
                cx.listener(move |this: &mut Launcher, v: &AfterLaunch, _, cx| {
                    let total = this.total_ram_mb;
                    this.settings.pack(&name, total).after_launch = *v;
                    this.mark_dirty(cx);
                })
                .map_arg(),
            ))
        };

        // JVM arguments
        let jvm = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().flex().items_center().justify_between().child(section_title(&t, ph::COFFEE, "Java arguments")).when(ps.jvm_args != DEFAULT_JVM_ARGS && !locked, |d| {
                    d.child(button("jvm-reset", &t, Kind::Subtle, "", "Reset", true).h(px(24.)).px(px(8.)).on_click(cx.listener({
                        let name = name.clone();
                        move |this, _: &ClickEvent, _, cx| {
                            let total = this.total_ram_mb;
                            this.settings.pack(&name, total).jvm_args = DEFAULT_JVM_ARGS.into();
                            this.jvm_input.update(cx, |i, cx| i.set_text(DEFAULT_JVM_ARGS, cx));
                            this.mark_dirty(cx);
                        }
                    })))
                }),
            )
            .child(self.jvm_input.clone())
            .child(div().text_size(px(11.5)).text_color(t.text_3).child("Memory (-Xmx) is set from Memory above."));

        // Info and actions
        let info = self.installed.packs.get(&pack.name).map(|inst| {
            let row = |k: &'static str, v: String| div().flex().gap(px(12.)).child(div().w(px(80.)).text_color(t.text_3).child(k)).child(div().flex_1().min_w(px(0.)).truncate().child(v));
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(13.))
                .text_color(t.text)
                .child(row("Installed", format!("v{}", inst.version)))
                .child(row("Loader", inst.resolved_version.clone().unwrap_or(inst.api.clone())))
                .child(row("Updated", inst.installed_at.with_timezone(&chrono::Local).format("%d %b %Y, %H:%M").to_string()))
                .child(row("Play time", format_duration(ps.play_seconds)))
        });
        let installed = self.installed.packs.contains_key(&pack.name);
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(button("drawer-folder", &t, Kind::Ghost, ph::FOLDER_OPEN, "Open folder", true).on_click(cx.listener({
                let name = name.clone();
                move |this, _: &ClickEvent, _, _| system::open_path(&this.paths.instance_dir(&name))
            })))
            .child(button("repair", &t, Kind::Ghost, ph::WRENCH, "Repair", !locked).tooltip(tooltip("Re-download the pack and verify every game file")).when(!locked, |b| {
                b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.click();
                    this.start_job(JobKind::Repair, cx);
                }))
            }))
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

        div()
            .id("drawer")
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .bottom(px(16.))
            .w(px(380.))
            .flex()
            .flex_col()
            .rounded(px(R_LG))
            .bg(t.surface)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .p(px(22.))
                    .pb(px(12.))
                    .child(div().flex().flex_col().gap(px(2.)).child(kicker(&t, "Pack settings")).child(title(&t, pack.name.clone(), 19.)))
                    .child(icon_button("drawer-close", &t, ph::X, 32., "Close (Esc)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.drawer_open = false;
                        cx.notify();
                    }))),
            )
            .child(
                div()
                    .id("drawer-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(22.))
                    .pb(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .when(locked, |d| d.child(div().text_size(px(12.5)).text_color(t.warn).child("Settings are locked while this pack is being prepared or played.")))
                    .child(memory)
                    .child(separator(&t))
                    .child(window_size)
                    .child(separator(&t))
                    .child(after)
                    .child(separator(&t))
                    .child(jvm)
                    .child(separator(&t))
                    .children(info)
                    .child(actions),
            )
    }
}

fn section_title(t: &super::theme::Theme, glyph: &'static str, text: &'static str) -> impl IntoElement {
    div().flex().items_center().gap(px(8.)).child(icon(glyph, 16., t.text_2)).child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(text))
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
