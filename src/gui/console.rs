//! The console: the launcher's, the installers' and the game's output, filtered and virtualised
//! (only the rows on screen are laid out, so 25 000 lines scroll as fast as 25).

use std::sync::Arc;

use egui_phosphor::regular as ph;
use gpui::{div, prelude::*, px, uniform_list, ClickEvent, ClipboardItem, Context, FontWeight, Hsla, ScrollStrategy, ScrollWheelEvent, Window};

use super::app::{Launcher, ToastKind};
use super::home::MapArg;
use super::theme::{page_width, alpha, Theme, R_LG};
use super::widgets::*;
use crate::launcher::events::{LogLevel, LogLine, LogSource};
use crate::launcher::system;
use crate::ui::console::format_line;

fn level_color(t: &Theme, l: LogLevel) -> Hsla {
    match l {
        LogLevel::Debug => t.dim,
        LogLevel::Info => t.text,
        LogLevel::Warn => t.warn,
        LogLevel::Error => t.bad,
    }
}

fn source_tag(t: &Theme, l: LogSource) -> (&'static str, Hsla) {
    match l {
        LogSource::Launcher => ("LAUNCHER", t.blue),
        LogSource::Game => ("GAME", t.dim),
        LogSource::Installer => ("INSTALL", t.violet),
    }
}

impl Launcher {
    /// The lines shown with the current filter and level, worked out again only when they change.
    fn visible_lines(&mut self, cx: &Context<Self>) -> Arc<Vec<usize>> {
        let filter = self.filter_input.read(cx).text().to_string();
        let key = (self.logs.len(), self.log_generation, filter.clone(), self.log_min_level);
        if let Some((k, idx)) = &self.log_cache {
            if *k == key {
                return idx.clone();
            }
        }
        let needle = filter.to_lowercase();
        let idx: Arc<Vec<usize>> = Arc::new(
            self.logs
                .iter()
                .enumerate()
                .filter(|(_, l)| l.level >= self.log_min_level)
                .filter(|(_, l)| needle.is_empty() || l.text.to_lowercase().contains(&needle))
                .map(|(i, _)| i)
                .collect(),
        );
        self.log_cache = Some((key, idx.clone()));
        idx
    }

    pub fn console_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.unseen_errors = 0;
        let t = self.theme;
        let idx = self.visible_lines(cx);
        let errors = self.logs.iter().filter(|l| l.level == LogLevel::Error).count();
        let warns = self.logs.iter().filter(|l| l.level == LogLevel::Warn).count();
        if self.log_follow && !idx.is_empty() {
            self.log_scroll.scroll_to_item(idx.len() - 1, ScrollStrategy::Bottom);
        }

        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(title(&t, "Console", 20.))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(chip(&t, ph::LIST, format!("{} {}", self.logs.len(), if self.logs.len() == 1 { "line" } else { "lines" }), t.dim))
                    .when(warns > 0, |d| d.child(chip(&t, ph::WARNING, warns.to_string(), t.warn)))
                    .when(errors > 0, |d| d.child(chip(&t, ph::WARNING_CIRCLE, errors.to_string(), t.bad))),
            );

        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_none().w(px(if page_width(window) < 860. { 180. } else { 260. })).child(self.filter_input.clone()))
            .child(segmented(
                "level",
                &t,
                &[(LogLevel::Debug, "All"), (LogLevel::Info, "Info+"), (LogLevel::Warn, "Warnings"), (LogLevel::Error, "Errors")],
                self.log_min_level,
                true,
                cx.listener(|this: &mut Launcher, l: &LogLevel, _, cx| {
                    this.log_min_level = *l;
                    cx.notify();
                })
                .map_arg(),
            ))
            .child(div().flex_1())
            .child(div().text_size(px(13.)).text_color(t.dim).child("Follow"))
            .child(switch("follow", &t, self.log_follow, true, cx.listener(|this: &mut Launcher, on: &bool, _, cx| {
                this.log_follow = *on;
                cx.notify();
            }).map_arg()))
            .child(icon_button("logs-folder", &t, ph::FOLDER_OPEN, 34., "Open the selected pack's logs folder").on_click(cx.listener(|this, _: &ClickEvent, _, _| {
                if let Some(p) = this.selected_pack() {
                    system::open_path(&this.paths.instance_dir(&p.name).join("logs"));
                }
            })))
            .child(icon_button("copy", &t, ph::COPY, 34., "Copy the lines shown").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let idx = this.visible_lines(cx);
                let text = idx.iter().map(|&i| format_line(&this.logs[i])).collect::<Vec<_>>().join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.toast(cx, ToastKind::Success, "Copied to clipboard", "");
            })))
            .child(icon_button("clear", &t, ph::TRASH, 34., "Clear the console").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.logs.clear();
                this.log_generation += 1;
                this.log_cache = None;
                cx.notify();
            })));

        let crash = self.last_crash.clone().map(|crash| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(R_LG))
                .bg(alpha(t.bad, 0.14))
                .child(icon(ph::BUG, 18., t.bad))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("The game crashed."))
                .child(div().flex_1().text_size(px(12.5)).text_color(t.dim).truncate().child(crash.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))
                .child(button("open-crash", &t, Kind::Ghost, ph::FILE_TEXT, "Open crash report", true).on_click({
                    let crash = crash.clone();
                    move |_, _, _| system::open_file(&crash)
                }))
                .child(icon_button("dismiss-crash", &t, ph::X, 28., "Dismiss").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.last_crash = None;
                    cx.notify();
                })))
        });

        let lines: gpui::AnyElement = if idx.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.dim)
                .font_family(super::fonts().ui)
                .child(if self.logs.is_empty() { "Nothing here yet. Launch a pack to see its output." } else { "No lines match the filter." })
                .into_any_element()
        } else {
            let list_idx = idx.clone();
            uniform_list(
                "log-lines",
                idx.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                    let t = this.theme;
                    range
                        .filter_map(|r| list_idx.get(r).and_then(|&i| this.logs.get(i)).map(|l| log_row(&t, l)))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(self.log_scroll.clone())
            .size_full()
            .into_any_element()
        };

        div().size_full().p(px(20.)).rounded(px(R_LG)).bg(t.surface).flex().flex_col().gap(px(14.)).child(header).child(toolbar).children(crash).child(
            div()
                .flex_1()
                .min_h(px(0.))
                .p(px(12.))
                .rounded(px(R_LG))
                .bg(t.bg)
                // scrolling back is for reading: stop jumping to the newest line
                .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                    if this.log_follow && e.delta.pixel_delta(px(19.)).y > px(0.) {
                        this.log_follow = false;
                        cx.notify();
                    }
                }))
                .font_family(super::fonts().mono)
                .text_size(px(12.5))
                .child(lines),
        )
    }
}

fn log_row(t: &Theme, l: &LogLine) -> gpui::AnyElement {
    let (tag, tag_color) = source_tag(t, l.source);
    div()
        .flex()
        .gap(px(10.))
        .h(px(19.))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(div().flex_none().text_color(t.dim).child(l.time.format("%H:%M:%S").to_string()))
        .child(div().flex_none().w(px(66.)).text_color(tag_color).child(tag))
        .child(div().flex_1().min_w(px(0.)).truncate().text_color(level_color(t, l.level)).child(l.text.clone()))
        .into_any_element()
}
