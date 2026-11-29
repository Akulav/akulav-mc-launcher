//! Small building blocks shared by the pages: buttons, switches, chips, cards, progress bars and
//! tooltips, in the shared design language (16 px cards, 10 px controls, a visible focus ring).

use gpui::{
    div, point, prelude::*, px, AnyElement, AnyView, App, BoxShadow, Context, Div, ElementId, FontWeight, Hsla, IntoElement, SharedString, Stateful,
    Window,
};

use super::theme::{alpha, Theme, R_LG, R_SM};

/// A Phosphor icon (`egui_phosphor::regular::*` are the code points).
pub fn icon(glyph: &'static str, size: f32, color: Hsla) -> Div {
    div().font_family(super::theme::FONT_ICONS).text_size(px(size)).line_height(px(size)).text_color(color).flex_none().child(glyph)
}

/// The focus ring: an accent outline drawn outside the control.
pub fn ring(t: &Theme) -> Vec<BoxShadow> {
    vec![BoxShadow { color: alpha(t.accent, 0.55), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.) }]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Ghost,
    Danger,
    Subtle,
}

/// A button. `glyph` may be empty. Disabled buttons don't react.
pub fn button(id: impl Into<ElementId>, t: &Theme, kind: Kind, glyph: &'static str, label: impl Into<SharedString>, enabled: bool) -> Stateful<Div> {
    let label: SharedString = label.into();
    let (bg, hover, fg, border) = match kind {
        Kind::Primary => (t.accent, t.accent_hover, t.on_accent, t.accent),
        Kind::Ghost => (t.surface_2, t.surface_3, t.text, t.border_strong),
        Kind::Danger => (t.bad_soft, alpha(t.bad, 0.25), t.bad, alpha(t.bad, 0.4)),
        Kind::Subtle => (alpha(t.surface_2, 0.0), t.surface_2, t.text_2, alpha(t.border, 0.0)),
    };
    let t2 = *t;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(34.))
        .px(px(14.))
        .rounded(px(R_SM))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .text_size(px(13.5))
        .font_weight(FontWeight::SEMIBOLD)
        .when(!glyph.is_empty(), |d| d.child(icon(glyph, 16., fg)))
        .when(!label.is_empty(), |d| d.child(label))
        .when(enabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)).focus(move |s| s.shadow(ring(&t2))))
        .when(!enabled, |d| d.opacity(0.45))
}

/// A square button with only an icon, and a tooltip.
pub fn icon_button(id: impl Into<ElementId>, t: &Theme, glyph: &'static str, size: f32, tip: &'static str) -> Stateful<Div> {
    let hover = t.surface_3;
    let d = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(R_SM))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(icon(glyph, (size * 0.5).max(14.), t.text_2));
    if tip.is_empty() {
        d
    } else {
        d.tooltip(tooltip(tip))
    }
}

/// A switch. `on_toggle` gets the new value.
pub fn switch(id: impl Into<ElementId>, t: &Theme, on: bool, enabled: bool, on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t2 = *t;
    div()
        .id(id)
        .flex_none()
        .w(px(40.))
        .h(px(22.))
        .rounded_full()
        .border_1()
        .border_color(if on { t.accent } else { t.border_strong })
        .bg(if on { t.accent } else { t.surface_3 })
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .child(div().size(px(16.)).rounded_full().bg(if on { t.on_accent } else { t.text_2 }))
        .when(enabled, |d| d.cursor_pointer().focus(move |s| s.shadow(ring(&t2))).on_click(move |_, w, cx| on_toggle(!on, w, cx)))
        .when(!enabled, |d| d.opacity(0.45))
}

/// A label with an icon in a pill (pack facts, counts).
pub fn chip(t: &Theme, glyph: &'static str, text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(10.))
        .rounded_full()
        .bg(t.glass)
        .border_1()
        .border_color(t.border)
        .text_size(px(12.5))
        .text_color(color)
        .child(icon(glyph, 14., color))
        .child(text.into())
}

/// A segmented choice: one of `options`, the current one highlighted.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    t: &Theme,
    options: &[(T, &'static str)],
    current: T,
    enabled: bool,
    on_pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let on_pick = std::rc::Rc::new(on_pick);
    div().flex().flex_wrap().gap(px(4.)).p(px(3.)).rounded(px(R_SM)).bg(t.surface_2).border_1().border_color(t.border).children(options.iter().enumerate().map(
        |(i, &(value, label))| {
            let selected = value == current;
            let on_pick = on_pick.clone();
            let hover = t.surface_3;
            div()
                .id((id, i))
                .px(px(12.))
                .h(px(28.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(13.))
                .text_color(if selected { t.text } else { t.text_2 })
                .when(selected, |d| d.bg(t.surface).shadow_sm().font_weight(FontWeight::SEMIBOLD))
                .when(!selected && enabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
                .when(enabled, |d| d.on_click(move |_, w, cx| on_pick(value, w, cx)))
                .child(label)
        },
    ))
}

/// A number with − and + buttons (RAM, parallel downloads, window size).
#[allow(clippy::too_many_arguments)]
pub fn stepper(
    id: &'static str,
    t: &Theme,
    value: String,
    can_down: bool,
    can_up: bool,
    enabled: bool,
    on_down: impl Fn(&mut Window, &mut App) + 'static,
    on_up: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let b = |n: usize, glyph: &'static str, ok: bool| {
        let hover = t.surface_3;
        div()
            .id((id, n))
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .child(icon(glyph, 15., if ok && enabled { t.text } else { t.text_3 }))
            .when(ok && enabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(R_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.border_strong)
        .child(b(0, egui_phosphor::regular::MINUS, can_down).when(can_down && enabled, |d| d.on_click(move |_, w, cx| on_down(w, cx))))
        .when(!value.is_empty(), |d| d.child(div().min_w(px(60.)).flex().justify_center().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(value)))
        .child(b(1, egui_phosphor::regular::PLUS, can_up).when(can_up && enabled, |d| d.on_click(move |_, w, cx| on_up(w, cx))))
}

/// A progress bar. `None` draws a steady half-filled track: an indeterminate bar would need a
/// frame every 16 ms, and the stage text already says something is happening.
pub fn progress_bar(t: &Theme, fraction: Option<f32>, height: f32) -> Div {
    let f = fraction.unwrap_or(0.0).clamp(0.0, 1.0);
    div().w_full().h(px(height)).rounded_full().bg(t.track).overflow_hidden().child(
        div()
            .h_full()
            .rounded_full()
            .when(fraction.is_some(), |d| d.w(gpui::relative(f)).bg(gpui::linear_gradient(90., gpui::linear_color_stop(t.brand_a, 0.), gpui::linear_color_stop(t.brand_b, 1.))))
            .when(fraction.is_none(), |d| d.w(gpui::relative(0.35)).bg(alpha(t.accent, 0.5))),
    )
}

/// A card: surface, hairline border, 16 px corners, a titled header.
pub fn card(t: &Theme, glyph: &'static str, title: &'static str) -> Div {
    div().flex().flex_col().gap(px(12.)).p(px(20.)).rounded(px(R_LG)).bg(t.surface).border_1().border_color(t.border).shadow_sm().child(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon(glyph, 18., t.accent))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(title)),
    )
}

/// A row in a card: title and description on the left, a control on the right.
pub fn setting_row(t: &Theme, title: impl Into<SharedString>, desc: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(title.into()))
                .child(div().text_size(px(12.5)).text_color(t.text_3).child(desc.into())),
        )
        .child(control)
}

pub fn separator(t: &Theme) -> Div {
    div().w_full().h(px(1.)).bg(t.border)
}

/// Small capitals above a title ("PREFERENCES").
pub fn kicker(t: &Theme, text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.accent).child(SharedString::from(text.to_uppercase()))
}

/// A page title.
pub fn title(t: &Theme, text: impl Into<SharedString>, size: f32) -> Div {
    div().font_family(super::fonts().display).text_size(px(size)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(text.into())
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<super::CurrentTheme>().0;
        div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(t.surface_3)
            .border_1()
            .border_color(t.border_strong)
            .shadow_md()
            .text_size(px(12.5))
            .text_color(t.text)
            .font_family(super::fonts().ui)
            .child(self.0.clone())
    }
}

/// A tooltip builder for `.tooltip(...)`.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// A pack's tile: its initials on a colour from its name (packs have no artwork).
pub fn pack_tile(name: &str, size: f32) -> AnyElement {
    let h = crate::ui::widgets::hash32(name);
    let hue = (h % 360) as f32 / 360.0;
    let bg = gpui::hsla(hue, 0.55, 0.42, 1.0);
    let bg2 = gpui::hsla((hue + 0.08) % 1.0, 0.6, 0.32, 1.0);
    let initials: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(R_SM + 2.))
        .bg(gpui::linear_gradient(135., gpui::linear_color_stop(bg, 0.), gpui::linear_color_stop(bg2, 1.)))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.36))
        .font_weight(FontWeight::BOLD)
        .text_color(gpui::white())
        .child(if initials.is_empty() { "?".to_string() } else { initials })
        .into_any_element()
}
