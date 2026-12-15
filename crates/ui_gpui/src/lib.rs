//! Pure GPUI presentation library for `uwulog-rust`.

pub mod components;
pub mod shell;
pub mod theme;
pub mod views;

pub use shell::GpuiShellRoot;
pub use theme::{
    active_gpui_theme, core_theme_to_gpui, rgba8_to_hsla, switch_gpui_theme, ui_rem, GpuiTheme,
};
