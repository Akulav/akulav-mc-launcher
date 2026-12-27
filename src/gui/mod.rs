//! The launcher's window on Windows, in GPUI (Zed's UI framework): a normal Windows window with
//! the system's own title bar and full-size caption buttons (minimise, maximise with snap
//! layouts, close). Linux and macOS, and `--legacy-ui` on Windows, use the egui window in `ui/`.
//!
//! Nothing here runs a frame loop: the window is drawn when something changes (an event from a
//! background job, input, a timer for a toast), so an idle launcher uses no CPU.

mod app;
mod console;
mod head;
mod home;
mod input;
mod settings;
mod theme;
mod widgets;

use std::borrow::Cow;
use std::sync::OnceLock;

use gpui::{prelude::*, px, size, App, Application, Bounds, Global, Point, TitlebarOptions, WindowBounds, WindowOptions};
use serde::{Deserialize, Serialize};

use crate::launcher::install::StartupInfo;
use crate::launcher::paths::Paths;
pub use theme::Theme;

/// The theme of the window, for views drawn without access to the root (text fields).
pub struct CurrentTheme(pub Theme);
impl Global for CurrentTheme {}

/// Font families, picked once from what this Windows has (Segoe UI Variable is Windows 11 only).
pub struct Fonts {
    pub ui: &'static str,
    pub display: &'static str,
    pub mono: &'static str,
}

static FONTS: OnceLock<Fonts> = OnceLock::new();

pub fn fonts() -> &'static Fonts {
    FONTS.get_or_init(|| Fonts { ui: "Segoe UI", display: "Segoe UI", mono: "Consolas" })
}

fn pick_fonts(cx: &App) {
    let names = cx.text_system().all_font_names();
    let has = |n: &str| names.iter().any(|f| f == n);
    let first = |options: &[&'static str], fallback: &'static str| options.iter().copied().find(|n| has(n)).unwrap_or(fallback);
    let _ = FONTS.set(Fonts {
        ui: first(&[theme::FONT, "Segoe UI"], "Segoe UI"),
        display: first(&[theme::FONT_DISPLAY, "Segoe UI Semibold", "Segoe UI"], "Segoe UI"),
        mono: first(&[theme::FONT_MONO, "Consolas"], "Consolas"),
    });
}

/// Where the window was, kept in the install folder like everything else.
#[derive(Serialize, Deserialize)]
struct WindowState {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}

const WINDOW_FILE: &str = "window.json";

fn load_window_state(paths: &Paths) -> Option<WindowState> {
    let s: WindowState = serde_json::from_slice(&std::fs::read(paths.root.join(WINDOW_FILE)).ok()?).ok()?;
    (s.width >= 400.0 && s.height >= 300.0).then_some(s)
}

/// Paint the title bar in the window's own background (Windows 11; older ones ignore it), so the
/// window is one surface like Fast Apps' are.
pub(crate) fn color_title_bar(window: &gpui::Window, theme: &Theme) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: *mut core::ffi::c_void, attribute: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }
    const DWMWA_CAPTION_COLOR: u32 = 35;
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let c: gpui::Rgba = theme.bg.into();
    let byte = |v: f32| (v * 255.0).round() as u32;
    let colorref = byte(c.r) | byte(c.g) << 8 | byte(c.b) << 16;
    // SAFETY: the window is open, and the attribute is a 4-byte COLORREF that outlives the call.
    unsafe {
        DwmSetWindowAttribute(h.hwnd.get() as *mut _, DWMWA_CAPTION_COLOR, (&raw const colorref).cast(), 4);
    }
}

pub(crate) fn save_window_state(paths: &Paths, bounds: WindowBounds) {
    let (b, maximized) = match bounds {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    let s = WindowState { x: b.origin.x.into(), y: b.origin.y.into(), width: b.size.width.into(), height: b.size.height.into(), maximized };
    if let Ok(bytes) = serde_json::to_vec(&s) {
        let _ = crate::launcher::paths::write_atomic(&paths.root.join(WINDOW_FILE), &bytes);
    }
}

/// Open the window and run until it closes. Returns false when the window couldn't be opened (no
/// usable graphics), so `main` can show the egui window instead.
pub fn run(startup: StartupInfo) -> bool {
    let paths = Paths::detect().unwrap_or_else(|_| Paths::at(std::env::temp_dir().join("AkulavLauncher")));
    let saved = load_window_state(&paths);
    let opened_ok = std::rc::Rc::new(std::cell::Cell::new(false));
    let ok = opened_ok.clone();
    Application::new().run(move |cx: &mut App| {
        let _ = cx.text_system().add_fonts(vec![Cow::Borrowed(include_bytes!("../../assets/fonts/Phosphor.ttf").as_slice())]);
        pick_fonts(cx);
        input::bind_keys(cx);
        app::bind_keys(cx);

        let default = Bounds::centered(None, size(px(1180.), px(720.)), cx);
        let bounds = match &saved {
            Some(s) => {
                let b = Bounds { origin: Point { x: px(s.x), y: px(s.y) }, size: size(px(s.width), px(s.height)) };
                // a saved spot on a monitor that's gone would open the window off screen
                let on_screen = cx.displays().iter().any(|d| d.bounds().intersects(&b));
                match (on_screen, s.maximized) {
                    (false, _) => WindowBounds::Windowed(default),
                    (true, true) => WindowBounds::Maximized(b),
                    (true, false) => WindowBounds::Windowed(b),
                }
            }
            None => WindowBounds::Windowed(default),
        };
        let options = WindowOptions {
            window_bounds: Some(bounds),
            // The system's title bar: Windows draws the caption buttons at full size, with snap
            // layouts on the maximise button, and handles dragging, double-click and Alt+Space.
            titlebar: Some(TitlebarOptions { title: Some("Akulav Launcher".into()), appears_transparent: false, traffic_light_position: None }),
            window_min_size: Some(size(px(960.), px(600.))),
            app_id: Some("akulav-launcher".into()),
            focus: true,
            show: true,
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let theme = Theme::for_appearance(window.appearance());
            cx.set_global(CurrentTheme(theme));
            color_title_bar(window, &theme);
            cx.new(|cx| app::Launcher::new(window, cx, paths.clone(), startup.clone()))
        });
        match opened {
            Ok(_) => ok.set(true),
            Err(e) => {
                eprintln!("Akulav Launcher could not open its GPUI window: {e:#}");
                cx.quit();
            }
        }
        cx.activate(true);
    });
    opened_ok.get()
}
