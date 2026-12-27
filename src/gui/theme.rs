//! Colours, type and sizes: the look of Fast Apps (`crates/common/src/theme.rs` there), in a light
//! and a dark set that follow the system's appearance. Flat colours, no gradients, no outlines
//! around cards: what sits on what is told by the shade alone.

use gpui::{rgb, Hsla, Rgba, WindowAppearance};

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Behind everything, and the cards on a panel.
    pub bg: Hsla,
    /// The panels: the page, the pack settings, dialogs.
    pub surface: Hsla,
    /// Buttons, what is chosen, tracks.
    pub raised: Hsla,
    /// What the mouse is over: `raised` and `accent`, a little lighter (darker in the light theme).
    pub raised_hover: Hsla,
    pub accent_hover: Hsla,
    /// The mouse over something that has no box of its own.
    pub hover: Hsla,
    pub line: Hsla,
    pub text: Hsla,
    pub dim: Hsla,
    pub accent: Hsla,
    /// Text and symbols on the accent colour.
    pub on_accent: Hsla,
    /// The accent as an ink: symbols and numbers on a panel or a card.
    pub blue: Hsla,
    /// The box of what is selected in a list.
    pub selected: Hsla,
    pub violet: Hsla,
    pub good: Hsla,
    pub warn: Hsla,
    pub bad: Hsla,
    pub heart: Hsla,
    /// Panels laid over the Play page's wallpaper.
    pub glass: Hsla,
    pub scrim: Hsla,
}

fn c(v: u32) -> Hsla {
    rgb(v).into()
}

/// `over` painted on `under` at `amount` (0–1), as one solid colour.
pub fn mix(under: Hsla, over: Hsla, amount: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (under.into(), over.into());
    let m = |x: f32, y: f32| x + (y - x) * amount;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: 1.0 }.into()
}

/// `color` at `alpha` (0–1) of its own opacity.
pub fn alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: color.a * alpha, ..color }
}

/// The eight colours a set is made of; the rest are mixed from them.
struct Base {
    bg: u32,
    surface: u32,
    raised: u32,
    line: u32,
    text: u32,
    dim: u32,
    accent: u32,
    blue: u32,
    violet: u32,
    good: u32,
    warn: u32,
    bad: u32,
    heart: u32,
    selected: f32,
    scrim: f32,
}

impl Theme {
    fn from(b: Base) -> Self {
        let (surface, raised, text, accent) = (c(b.surface), c(b.raised), c(b.text), c(b.accent));
        Self {
            bg: c(b.bg),
            surface,
            raised,
            raised_hover: mix(raised, text, 0.09),
            accent_hover: mix(accent, gpui::white(), 0.09),
            hover: alpha(raised, 0.5),
            line: c(b.line),
            text,
            dim: c(b.dim),
            accent,
            on_accent: gpui::white(),
            blue: c(b.blue),
            selected: mix(surface, accent, b.selected),
            violet: c(b.violet),
            good: c(b.good),
            warn: c(b.warn),
            bad: c(b.bad),
            heart: c(b.heart),
            glass: alpha(c(b.bg), 0.8),
            scrim: gpui::hsla(0., 0., 0., b.scrim),
        }
    }

    pub fn light() -> Self {
        Self::from(Base {
            bg: 0xf3f5f9,
            surface: 0xffffff,
            raised: 0xe2e7f0,
            line: 0xdce1ea,
            text: 0x14171f,
            dim: 0x586072,
            accent: 0x2563d9,
            blue: 0x2563d9,
            violet: 0x7a45d6,
            good: 0x0f7f50,
            warn: 0x946b00,
            bad: 0xc42b2b,
            heart: 0xe0345a,
            selected: 0.16,
            scrim: 0.35,
        })
    }

    pub fn dark() -> Self {
        Self::from(Base {
            bg: 0x0a0c11,
            surface: 0x13161d,
            raised: 0x262b36,
            line: 0x1f242e,
            text: 0xf2f4f8,
            dim: 0x959cab,
            accent: 0x2d6fe8,
            blue: 0x6aa5ff,
            violet: 0xb794ff,
            good: 0x3ecf8e,
            warn: 0xf4cc52,
            bad: 0xff6b6b,
            heart: 0xff5c7a,
            selected: 0.30,
            scrim: 0.6,
        })
    }

    pub fn for_appearance(a: WindowAppearance) -> Self {
        // Debug builds only: look at the window in both without changing Windows' setting.
        #[cfg(debug_assertions)]
        match std::env::var("AKULAV_UI_THEME").as_deref() {
            Ok("light") => return Self::light(),
            Ok("dark") => return Self::dark(),
            _ => {}
        }
        match a {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
        }
    }
}

// Type: Segoe UI Variable on Windows 11 (Segoe UI on 10), Cascadia Mono for logs. System fonts,
// so nothing is bundled.
pub const FONT: &str = "Segoe UI Variable Text";
pub const FONT_DISPLAY: &str = "Segoe UI Variable Display";
pub const FONT_MONO: &str = "Cascadia Mono";
pub const FONT_ICONS: &str = "Phosphor";

/// Dialogs.
pub const R_XL: f32 = 16.0;
/// The sidebar's width.
pub const SIDEBAR: f32 = 216.0;

/// The width of the page beside the sidebar. Columns get their width from this in pixels: with
/// `w_full().max_w(…)` GPUI lays text out for the width before the maximum, and it runs out.
pub fn page_width(window: &gpui::Window) -> f32 {
    f32::from(window.viewport_size().width) - SIDEBAR - GAP
}
/// Panels and cards.
pub const R_LG: f32 = 12.0;
/// Buttons, fields and rows.
pub const R_SM: f32 = 10.0;
/// Room between the window's edge and its panels.
pub const GAP: f32 = 8.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let light = |h: Hsla| {
            let c: Rgba = h.into();
            let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// The contrast WCAG asks for in normal text, in both themes.
    #[test]
    fn readable() {
        for t in [Theme::dark(), Theme::light()] {
            for behind in [t.bg, t.surface, t.raised, t.selected] {
                assert!(contrast(t.text, behind) >= 7.0, "text on {behind:?}");
                assert!(contrast(t.dim, behind) >= 4.4, "dim on {behind:?}: {}", contrast(t.dim, behind));
            }
            for ink in [t.blue, t.violet, t.good, t.warn, t.bad] {
                for behind in [t.bg, t.surface] {
                    assert!(contrast(ink, behind) >= 4.4, "{ink:?} on {behind:?}: {}", contrast(ink, behind));
                }
            }
            assert!(contrast(t.on_accent, t.accent) >= 4.5);
        }
    }
}
