//! Pure GPUI presentation library for `uwulog-rust`.

pub mod components;
pub mod fonts;
pub mod theme;
pub mod views;
pub mod workspace;

pub use fonts::load_embedded_fonts;
pub use theme::{
    active_gpui_theme, core_theme_to_gpui, rgba8_to_hsla, switch_gpui_theme, ui_rem, GpuiTheme,
    StyledTypography, TextSize,
};
pub use workspace as shell;
pub use workspace::GpuiShellRoot;
