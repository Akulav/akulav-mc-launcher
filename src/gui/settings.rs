//! Settings, in tabs: Account, Game (modpack source, Java, graphics, downloads), Launcher (sounds,
//! storage) and About.

use egui_phosphor::regular as ph;
use gpui::{div, img, prelude::*, px, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};

use super::app::{Confirm, Launcher, SkinEntry, ToastKind};
use super::home::MapArg;
use super::theme::{R_LG, R_SM};
use super::widgets::*;
use crate::launcher::hardware;
use crate::launcher::settings::validate_username;
use crate::launcher::system::{self, format_bytes};
use crate::launcher::update;

const TABS: [(&str, &str); 4] = [(ph::USER, "Account"), (ph::GAME_CONTROLLER, "Game"), (ph::SLIDERS_HORIZONTAL, "Launcher"), (ph::INFO, "About")];

impl Launcher {
    pub fn settings_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let tabs = div().flex().gap(px(4.)).p(px(4.)).rounded(px(R_SM + 2.)).bg(t.surface_2).border_1().border_color(t.border).children(TABS.iter().enumerate().map(
            |(i, &(glyph, label))| {
                let active = self.settings_tab == i;
                let hover = t.surface_3;
                div()
                    .id(("tab", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(34.))
                    .px(px(14.))
                    .rounded(px(R_SM - 2.))
                    .cursor_pointer()
                    .text_size(px(13.5))
                    .when(active, |d| d.bg(t.surface).shadow_sm().font_weight(FontWeight::SEMIBOLD).text_color(t.text))
                    .when(!active, |d| d.text_color(t.text_2).hover(move |s| s.bg(hover)))
                    .child(icon(glyph, 16., if active { t.accent } else { t.text_2 }))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.settings_tab = i;
                        cx.notify();
                    }))
            },
        ));
        let body = match self.settings_tab {
            0 => self.account_tab(cx).into_any_element(),
            1 => self.game_tab(cx).into_any_element(),
            2 => self.launcher_tab(cx).into_any_element(),
            _ => self.about_tab(cx).into_any_element(),
        };
        div().id("settings").size_full().overflow_y_scroll().child(
            div()
                .mx_auto()
                .w_full()
                .max_w(px(900.))
                .px(px(36.))
                .py(px(30.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(div().flex().flex_col().gap(px(2.)).child(kicker(&t, "Preferences")).child(title(&t, "Settings", 30.)))
                .child(div().flex().child(tabs))
                .child(body),
        )
    }

    fn account_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let locked = self.game.is_some() || self.busy();
        let valid = validate_username(&self.settings.username);
        self.name_input.update(cx, |i, _| {
            i.disabled = locked;
            i.invalid = valid.is_err();
        });
        let (yaw, pitch) = (-0.6 + self.head_turn.0, 0.35 + self.head_turn.1);
        // Quantised so a drag re-renders in small steps instead of on every pixel.
        let q = |v: f32| (v * 20.0).round() / 20.0;
        let head = self.head(224, q(yaw), q(pitch));
        let real = match self.skin_status() {
            Some(SkinEntry::Ready { source, .. }) => Some(source.label()),
            _ => None,
        };
        let (glyph, text, color) = match (&valid, self.skin_status(), real) {
            (Err(e), _, _) => (ph::WARNING, e.to_string(), t.bad),
            (_, _, Some(src)) => (ph::CHECK_CIRCLE, format!("Skin found on {src}"), t.good),
            (_, Some(SkinEntry::Loading), _) | (_, None, _) => (ph::CIRCLE_NOTCH, "Looking up skin…".into(), t.text_2),
            _ => (ph::USER_CIRCLE, "No skin for this name yet: showing a generated head".into(), t.text_2),
        };
        let head_box = div()
            .id("big-head")
            .size(px(140.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(R_LG))
            .bg(t.surface_2)
            .cursor_grab()
            .tooltip(tooltip("Drag to turn"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, _| {
                    this.head_drag_from = Some(e.position);
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let (Some(from), true) = (this.head_drag_from, e.dragging()) {
                    let d = e.position - from;
                    this.head_turn.0 = (this.head_turn.0 + f32::from(d.x) * 0.012).clamp(-3.2, 3.2);
                    this.head_turn.1 = (this.head_turn.1 + f32::from(d.y) * 0.012).clamp(-0.9, 0.9);
                    this.head_drag_from = Some(e.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.head_drag_from = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.head_drag_from = None;
                }),
            )
            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                // double-click: back to the three-quarter view
                if e.click_count() >= 2 {
                    this.head_turn = (0.0, 0.0);
                    cx.notify();
                }
            }))
            .child(img(head).size(px(112.)));
        card(&t, ph::USER, "Account").child(
            div()
                .flex()
                .gap(px(20.))
                .child(head_box)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(8.))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Nickname"))
                        .child(div().max_w(px(300.)).child(self.name_input.clone()))
                        .child(div().flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(color).child(icon(glyph, 14., color)).child(text))
                        .child(div().text_size(px(12.)).text_color(t.text_3).child(
                            "Offline account. Skins are looked up by name on Mojang and Ely.by, the same places your pack's skin loader uses in game.",
                        ))
                        .when(locked, |d| d.child(div().text_size(px(12.)).text_color(t.warn).child("The nickname can't change while a pack is being prepared or played."))),
                ),
        )
    }

    fn game_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let source = card(&t, ph::GLOBE, "Modpack source")
            .child(div().text_size(px(13.)).text_color(t.text_2).child("Where the launcher gets the list of modpacks. Leave empty to use the official Akulav list."))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().min_w(px(0.)).child(self.list_url_input.clone()))
                    .child(button("apply-url", &t, Kind::Primary, "", "Apply", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.apply_list_url(cx))))
                    .child(button("default-url", &t, Kind::Ghost, ph::ARROW_COUNTER_CLOCKWISE, "Default", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.list_url_input.update(cx, |i, cx| i.set_text("", cx));
                        this.settings.modpack_list_url = None;
                        this.mark_dirty(cx);
                        this.reload_modpacks();
                    }))),
            );

        // Java: Mojang's runtime by default, or one of the installations found on this computer.
        let custom = self.settings.java_path.is_some();
        let java_text = self.java_input.read(cx).text().trim().to_string();
        let mut java = card(&t, ph::COFFEE, "Java").child(setting_row(
            &t,
            "Use my own Java",
            "By default the launcher downloads the exact Java version Mojang ships for each Minecraft release.",
            switch("java-custom", &t, custom, true, cx.listener(|this: &mut Launcher, on: &bool, _, cx| {
                this.settings.java_path = if *on { Some(this.java_input.read(cx).text().to_string()) } else { None };
                this.mark_dirty(cx);
            }).map_arg()),
        ));
        if custom {
            let ok = std::path::Path::new(&java_text).is_file();
            java = java
                .child(self.java_input.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .text_color(if ok { t.good } else { t.warn })
                        .child(icon(if ok { ph::CHECK_CIRCLE } else { ph::WARNING }, 14., if ok { t.good } else { t.warn }))
                        .child(if ok { "Found" } else { "File not found" }),
                )
                .child(match &self.java_found {
                    None => div().text_size(px(12.)).text_color(t.text_3).child("Looking for installed Java…").into_any_element(),
                    Some(list) if list.is_empty() => div().text_size(px(12.)).text_color(t.text_3).child("No Java found on this computer.").into_any_element(),
                    Some(list) => div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().text_size(px(12.5)).text_color(t.text_2).child("Found on this computer:"))
                        .children(list.iter().enumerate().map(|(i, j)| {
                            let path = j.path.display().to_string();
                            let selected = java_text == path;
                            let hover = t.surface_3;
                            div()
                                .id(("java", i))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(R_SM))
                                .bg(if selected { t.accent_soft } else { t.surface_2 })
                                .border_1()
                                .border_color(if selected { t.accent } else { t.border })
                                .cursor_pointer()
                                .when(!selected, |d| d.hover(move |s| s.bg(hover)))
                                .child(icon(ph::COFFEE, 16., if selected { t.accent } else { t.text_2 }))
                                .child(div().w(px(90.)).flex_none().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(match (&j.version, j.major) {
                                    (Some(v), _) => format!("Java {v}"),
                                    (None, Some(m)) => format!("Java {m}"),
                                    _ => "Java".into(),
                                }))
                                .child(div().flex_1().min_w(px(0.)).text_size(px(12.)).text_color(t.text_3).truncate().child(path.clone()))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.java_input.update(cx, |i, cx| i.set_text(path.clone(), cx));
                                    this.settings.java_path = Some(path.clone());
                                    this.mark_dirty(cx);
                                }))
                        }))
                        .into_any_element(),
                });
        }

        // Graphics: what's in the computer, and on a two-GPU laptop which one runs the game.
        let hybrid = hardware::is_hybrid(&self.gpus);
        let graphics = (!self.gpus.is_empty()).then(|| {
            let fast = self.gpus.iter().find(|g| g.discrete()).map(|g| g.name.clone()).unwrap_or_default();
            card(&t, ph::MONITOR, "Graphics")
                .children(self.gpus.iter().map(|g| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .text_size(px(13.))
                        .child(div().w(px(60.)).flex_none().text_color(t.text_3).child(g.vendor.label()))
                        .child(div().flex_1().min_w(px(0.)).truncate().child(g.name.clone()))
                        .child(div().text_color(t.text_3).child(match (g.vram_mb, g.discrete()) {
                            (Some(m), true) => format!("{} · dedicated", vram(m)),
                            (_, true) => "dedicated".into(),
                            _ => "built-in".into(),
                        }))
                }))
                .when(hybrid, |c| {
                    c.child(separator(&t)).child(setting_row(
                        &t,
                        "Use the fast GPU",
                        format!("Run Minecraft on {fast} instead of the built-in graphics (the same as Windows' per-app graphics setting)."),
                        switch("fast-gpu", &t, self.settings.prefer_fast_gpu, true, cx.listener(|this: &mut Launcher, on: &bool, _, cx| {
                            this.settings.prefer_fast_gpu = *on;
                            this.mark_dirty(cx);
                        }).map_arg()),
                    ))
                })
        });

        let n = self.settings.concurrent_downloads;
        let downloads = card(&t, ph::DOWNLOAD_SIMPLE, "Downloads").child(setting_row(
            &t,
            "Parallel downloads",
            "More is faster on good connections. Lower it if downloads keep failing. Interrupted downloads resume where they stopped.",
            stepper(
                "par",
                &t,
                n.to_string(),
                n > 2,
                n < 48,
                true,
                cx.listener(|this: &mut Launcher, _: &(), _, cx| {
                    this.settings.concurrent_downloads = this.settings.concurrent_downloads.saturating_sub(2).max(2);
                    this.mark_dirty(cx);
                })
                .unit(),
                cx.listener(|this: &mut Launcher, _: &(), _, cx| {
                    this.settings.concurrent_downloads = (this.settings.concurrent_downloads + 2).min(48);
                    this.mark_dirty(cx);
                })
                .unit(),
            ),
        ));

        div().flex().flex_col().gap(px(14.)).child(source).child(java).children(graphics).child(downloads)
    }

    fn launcher_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let general = card(&t, ph::SLIDERS_HORIZONTAL, "Launcher").child(setting_row(
            &t,
            "Click sound",
            "The lever sound from the original launcher.",
            switch("click-sound", &t, self.settings.click_sound, true, cx.listener(|this: &mut Launcher, on: &bool, _, cx| {
                this.settings.click_sound = *on;
                this.click();
                this.mark_dirty(cx);
            }).map_arg()),
        ));
        let busy = self.busy();
        let storage = card(&t, ph::HARD_DRIVES, "Storage")
            .child(setting_row(
                &t,
                "Data folder",
                self.paths.root.display().to_string(),
                button("open-data", &t, Kind::Ghost, ph::FOLDER_OPEN, "Open", true).on_click(cx.listener(|this, _: &ClickEvent, _, _| system::open_path(&this.paths.root))),
            ))
            .child(separator(&t))
            .child(setting_row(
                &t,
                "Download cache",
                "Leftover archives and installers, unfinished downloads and the saved copies of Mojang's lists.",
                button("clear-cache", &t, Kind::Ghost, ph::BROOM, "Clear", !busy).when(!busy, |b| {
                    b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let cache = this.paths.cache.clone();
                        let size = system::folder_size(&cache);
                        let _ = std::fs::remove_dir_all(&cache);
                        let _ = std::fs::create_dir_all(&cache);
                        this.toast(cx, ToastKind::Success, "Cache cleared", format!("Freed {}", format_bytes(size)));
                    }))
                }),
            ))
            .child(separator(&t))
            .child(setting_row(
                &t,
                "Reset settings",
                "Restore defaults for the launcher and every pack. Installed packs and worlds are kept.",
                button("reset", &t, Kind::Danger, ph::ARROW_COUNTER_CLOCKWISE, "Reset", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.confirm = Some(Confirm::ResetSettings);
                    cx.notify();
                })),
            ))
            .when(crate::launcher::install::running_installed(), |c| {
                c.child(separator(&t)).child(setting_row(
                    &t,
                    "Uninstall launcher",
                    "Remove the launcher and its shortcuts.",
                    button("uninstall-launcher", &t, Kind::Danger, ph::TRASH, "Uninstall", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.confirm = Some(Confirm::UninstallLauncher);
                        cx.notify();
                    })),
                ))
            });
        let keys = card(&t, ph::KEYBOARD, "Keyboard shortcuts").children(
            [
                ("Ctrl+1 / 2 / 3", "Play, Console, Settings"),
                ("Ctrl+Enter", "Play the selected pack"),
                ("F5", "Reload the modpack list"),
                ("Ctrl+F", "Filter the console"),
                ("Esc", "Close a dialog or the pack settings"),
            ]
            .map(|(k, v)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(13.))
                    .child(div().w(px(130.)).flex_none().child(div().flex().child(div().px(px(8.)).py(px(2.)).rounded(px(6.)).bg(t.surface_2).border_1().border_color(t.border_strong).font_family(super::fonts().mono).text_size(px(12.)).child(k))))
                    .child(div().text_color(t.text_2).child(v))
            }),
        );
        div().flex().flex_col().gap(px(14.)).child(general).child(storage).child(keys)
    }

    fn about_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let update_button = match self.update.info().cloned() {
            Some(info) => button("about-update", &t, Kind::Primary, ph::ARROW_CIRCLE_UP, format!("Update to {}", info.version), true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.show_update_dialog = true;
                cx.notify();
            })),
            None => button("about-check", &t, Kind::Ghost, ph::ARROW_CLOCKWISE, "Check for updates", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                crate::launcher::jobs::spawn_update_check(this.rt.handle(), this.reporter.clone());
                this.toast(cx, ToastKind::Info, "Checking for updates…", "");
            })),
        };
        card(&t, ph::INFO, "About").child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(img(self.app_icon.clone()).size(px(56.)).flex_none())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(2.))
                        .child(title(&t, format!("Akulav Launcher {}", update::CURRENT_VERSION), 18.))
                        .child(div().text_size(px(12.5)).text_color(t.text_2).child(format!("Made with love by {}. Source-available, no telemetry, written in Rust.", update::AUTHOR))),
                )
                .child(button("github", &t, Kind::Ghost, ph::GITHUB_LOGO, "GitHub", true).on_click(|_, _, _| {
                    let _ = open::that_detached(update::REPO_URL);
                }))
                .child(update_button),
        )
    }
}

/// Turn a `cx.listener` taking `&()` into a plain `Fn(&mut Window, &mut App)`.
pub trait Unit {
    fn unit(self) -> impl Fn(&mut Window, &mut gpui::App) + 'static;
}

impl<F: Fn(&(), &mut Window, &mut gpui::App) + 'static> Unit for F {
    fn unit(self) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
        move |w, cx| self(&(), w, cx)
    }
}

/// Video memory for people: "16 GB", "512 MB".
fn vram(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.0} GB", mb as f64 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}
