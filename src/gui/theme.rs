//! Colours, type and sizes: the design tokens Akulav's apps share (auto-node's `app.css`), in a
//! light and a dark set that follow the system's appearance.

use gpui::{rgb, rgba, Hsla, WindowAppearance};

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub surface_3: Hsla,
    pub sidebar: Hsla,
    pub text: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
    pub brand_a: Hsla,
    pub brand_b: Hsla,
    pub good: Hsla,
    pub good_soft: Hsla,
    pub warn: Hsla,
    pub bad: Hsla,
    pub bad_soft: Hsla,
    pub track: Hsla,
    pub code_bg: Hsla,
    pub code_text: Hsla,
    /// Panels laid over the Play page's wallpaper.
    pub glass: Hsla,
    pub scrim: Hsla,
}

fn c(v: u32) -> Hsla {
    rgb(v).into()
}
fn ca(v: u32) -> Hsla {
    rgba(v).into()
}

impl Theme {
    pub fn light() -> Self {
        Self {
            bg: c(0xf4f6fa),
            surface: c(0xffffff),
            surface_2: c(0xf0f2f7),
            surface_3: c(0xe5e8ef),
            sidebar: ca(0xf7f8fccc),
            text: c(0x141821),
            text_2: c(0x4b5261),
            text_3: c(0x7d8494),
            border: ca(0x141e3c14),
            border_strong: ca(0x141e3c26),
            accent: c(0x2d6fe8),
            accent_hover: c(0x3b7cf2),
            accent_soft: ca(0x2d6fe81a),
            on_accent: c(0xffffff),
            brand_a: c(0x3a8dff),
            brand_b: c(0x5e5ce6),
            good: c(0x1f9d3e),
            good_soft: ca(0x34c75924),
            warn: c(0xb25e00),
            bad: c(0xd70015),
            bad_soft: ca(0xff3b301f),
            track: c(0xe8e8ed),
            code_bg: c(0x1d1d1f),
            code_text: c(0xf5f5f7),
            glass: ca(0xffffffe0),
            scrim: ca(0x0a10204d),
        }
    }

    pub fn dark() -> Self {
        Self {
            bg: c(0x0a0c11),
            surface: c(0x13161d),
            surface_2: c(0x1b1f28),
            surface_3: c(0x262b36),
            sidebar: ca(0x0e1016c7),
            text: c(0xf2f4f8),
            text_2: c(0xc3c8d3),
            text_3: c(0x868d9c),
            border: ca(0xffffff14),
            border_strong: ca(0xffffff26),
            accent: c(0x5b9dff),
            accent_hover: c(0x7cb1ff),
            accent_soft: ca(0x5b9dff29),
            on_accent: c(0x0a0c11),
            brand_a: c(0x3a8dff),
            brand_b: c(0x5e5ce6),
            good: c(0x30d158),
            good_soft: ca(0x30d15829),
            warn: c(0xffb340),
            bad: c(0xff6961),
            bad_soft: ca(0xff453a2e),
            track: c(0x2c2c2e),
            code_bg: c(0x07080c),
            code_text: c(0xf5f5f7),
            glass: ca(0x13161de6),
            scrim: ca(0x00000099),
        }
    }

    pub fn for_appearance(a: WindowAppearance) -> Self {
        match a {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
        }
    }
}

/// `color` at `alpha` (0–1) of its own opacity.
pub fn alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: color.a * alpha, ..color }
}

// Type: Segoe UI Variable on Windows 11 (Segoe UI on 10), Cascadia Mono for logs. System fonts,
// so nothing is bundled.
pub const FONT: &str = "Segoe UI Variable Text";
pub const FONT_DISPLAY: &str = "Segoe UI Variable Display";
pub const FONT_MONO: &str = "Cascadia Mono";
pub const FONT_ICONS: &str = "Phosphor";

// Corners: 16 px cards and dialogs, 10 px controls.
pub const R_LG: f32 = 16.0;
pub const R_SM: f32 = 10.0;
