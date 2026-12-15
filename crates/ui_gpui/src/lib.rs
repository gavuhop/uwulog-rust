//! Pure GPUI presentation library for `uwulog-rust`.

pub mod components;
pub mod fonts;
pub mod theme;
pub mod views;
pub mod workspace;

use gpui::{
    px, size, Bounds, Pixels, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
};
use std::sync::{Arc, OnceLock};

/// Canonical OS application identifier matching `packaging/assets/uwulog.desktop` (`StartupWMClass=uwulog`).
pub const APP_ID: &str = "uwulog";

const EMBEDDED_APP_ICON_PNG: &[u8] = include_bytes!("../../../packaging/assets/icon_256.png");

/// Decodes and caches the embedded 256×256 PNG app icon for platforms that read `WindowOptions::icon` (X11).
pub fn load_app_icon() -> Option<Arc<image::RgbaImage>> {
    static ICON: OnceLock<Option<Arc<image::RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        image::load_from_memory_with_format(EMBEDDED_APP_ICON_PNG, image::ImageFormat::Png)
            .ok()
            .map(|img| Arc::new(img.to_rgba8()))
    })
    .clone()
}

/// Builds standard `WindowOptions` for main and secondary `uwu-gui` windows,
/// including `app_id` (Wayland/X11 taskbar icon & grouping) and `icon` (X11 `_NET_WM_ICON`).
pub fn build_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // Coordinate client-side decorations across Linux/Windows/macOS:
        // - Linux (X11/Wayland): request WindowDecorations::Client so no duplicate server titlebar renders.
        // - Windows: appears_transparent hides the native titlebar while preserving resize/snap borders.
        // - macOS: appears_transparent + app_owns_titlebar_drag + set_native_titlebar_visibility(false)
        //   yields dragging/buttons to our custom titlebar without native traffic-light overlap.
        titlebar: Some(TitlebarOptions {
            title: Some("Uwu Log".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_id: Some(APP_ID.to_string()),
        icon: load_app_icon(),
        window_decorations: Some(WindowDecorations::Client),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(800.0), px(500.0))),
        ..Default::default()
    }
}

pub use fonts::load_embedded_fonts;
pub use theme::{
    active_gpui_theme, core_theme_to_gpui, rgba8_to_hsla, switch_gpui_theme, ui_rem, GpuiTheme,
    StyledTypography, TextSize,
};
pub use workspace as shell;
pub use workspace::GpuiShellRoot;
