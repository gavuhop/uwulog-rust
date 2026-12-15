//! Pure GPUI theme adapter backed by UI-agnostic `uwu_ui_core::theme`.

use gpui::{rems, Hsla, Rems, Rgba};
use uwu_ui_core::theme::{self, Rgba8};

/// GPUI-specialized theme where every token is pre-converted to [`gpui::Hsla`].
pub type GpuiTheme = theme::Theme<Hsla>;

/// Converts a logical pixel size at `1.0x` zoom into [`gpui::Rems`] relative to the `16px`
/// base rem size so `window.set_rem_size(px(16.0 * zoom_factor))` scales UI elements uniformly.
#[inline]
pub fn ui_rem(px_at_1x: f32) -> Rems {
    rems(px_at_1x / 16.0)
}

/// Converts an 8-bit [`Rgba8`] color into a [`gpui::Hsla`] color.
#[inline]
pub fn rgba8_to_hsla(c: Rgba8) -> Hsla {
    Rgba {
        r: f32::from(c.r()) / 255.0,
        g: f32::from(c.g()) / 255.0,
        b: f32::from(c.b()) / 255.0,
        a: f32::from(c.a()) / 255.0,
    }
    .into()
}

/// Converts a UI-agnostic [`uwu_ui_core::theme::Theme`] into a [`GpuiTheme`].
#[inline]
pub fn core_theme_to_gpui(core: &theme::Theme) -> GpuiTheme {
    core.map_colors(rgba8_to_hsla)
}

/// Returns the currently active theme converted for GPUI rendering.
pub fn active_gpui_theme() -> GpuiTheme {
    core_theme_to_gpui(&theme::active())
}

/// Switches the active theme in the shared registry and returns the new [`GpuiTheme`] if found.
pub fn switch_gpui_theme(id: &str) -> Option<GpuiTheme> {
    if theme::set_active_theme_id(id) {
        Some(active_gpui_theme())
    } else {
        None
    }
}
