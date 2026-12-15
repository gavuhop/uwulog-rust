//! Multiplatform Window Controls (Windows, macOS, Linux) for pure GPUI.

pub mod icons;
pub mod linux;
pub mod macos;
pub mod resize_borders;
pub mod windows;

pub use resize_borders::render_resize_borders;
pub use windows::{WINDOW_CONTROL_BTN_HEIGHT, WINDOW_CONTROL_BTN_WIDTH};

use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Styled, Window, WindowControlArea,
};
use std::rc::Rc;

/// Optional callback invoked when the user clicks the Close caption button / traffic light.
/// When omitted, caption buttons fall back to `window.remove_window()`.
pub type WindowCloseCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Standard titlebar / header height (`32px`, matching Windows 10/11 & Zed).
pub const TITLEBAR_HEIGHT: f32 = 32.0;

/// Platform caption button style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowControlsPlatform {
    Windows,
    MacOs,
    Linux,
}

impl WindowControlsPlatform {
    #[inline]
    fn platform_default() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            Self::Linux
        }
    }

    /// Resolves platform style from an optional override string (e.g. `UWU_WINDOW_CONTROLS_STYLE`).
    pub fn from_style_override(raw: Option<&str>) -> Self {
        if let Some(val) = raw {
            match val.trim().to_ascii_lowercase().as_str() {
                "mac" | "macos" | "darwin" | "apple" => return Self::MacOs,
                "windows" | "win" => return Self::Windows,
                "linux" | "gnome" | "adwaita" | "kde" => return Self::Linux,
                _ => {}
            }
        }
        Self::platform_default()
    }

    /// Detects the active platform style, honoring `UWU_WINDOW_CONTROLS_STYLE` when set.
    pub fn current() -> Self {
        let env_val = std::env::var("UWU_WINDOW_CONTROLS_STYLE").ok();
        Self::from_style_override(env_val.as_deref())
    }

    /// Returns `true` if window controls are placed on the left side (macOS Traffic Lights).
    #[inline]
    pub fn controls_on_left(self) -> bool {
        matches!(self, Self::MacOs)
    }

    /// Returns total logical width consumed by the caption buttons for this platform.
    #[inline]
    pub fn controls_total_width(self) -> f32 {
        match self {
            Self::Windows => windows::total_width(),
            Self::MacOs => macos::total_width(),
            Self::Linux => linux::total_width(),
        }
    }

    /// Horizontal `(left_padding, right_padding)` for the titlebar matching the egui oracle.
    #[inline]
    pub fn titlebar_padding(self) -> (f32, f32) {
        match self {
            Self::Windows => (10.0, 0.0),
            Self::MacOs => (12.0, 10.0),
            Self::Linux => (10.0, 8.0),
        }
    }
}

/// Caption button action kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionButtonType {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl CaptionButtonType {
    #[inline]
    pub fn segoe_glyph(self) -> &'static str {
        match self {
            Self::Minimize => "\u{e921}",
            Self::Restore => "\u{e923}",
            Self::Maximize => "\u{e922}",
            Self::Close => "\u{e8bb}",
        }
    }

    #[inline]
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Minimize => "Minimize",
            Self::Restore => "Restore Down",
            Self::Maximize => "Maximize",
            Self::Close => "Close",
        }
    }
}

/// Renders left-aligned window controls (`Some` only on macOS).
pub fn render_left_window_controls(
    platform: WindowControlsPlatform,
    theme: &GpuiTheme,
) -> Option<AnyElement> {
    render_left_window_controls_interactive(platform, true, theme, None)
}

/// Renders left-aligned window controls (`Some` only on macOS) with window-active dimming and close callback.
pub fn render_left_window_controls_interactive(
    platform: WindowControlsPlatform,
    is_window_active: bool,
    theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> Option<AnyElement> {
    match platform {
        WindowControlsPlatform::MacOs => Some(macos::render_macos_window_controls_with_state(
            is_window_active,
            theme,
            on_close,
        )),
        WindowControlsPlatform::Windows | WindowControlsPlatform::Linux => None,
    }
}

/// Renders right-aligned window controls (`Some` on Windows and Linux; `None` on macOS).
pub fn render_right_window_controls(
    platform: WindowControlsPlatform,
    is_maximized: bool,
    theme: &GpuiTheme,
) -> Option<AnyElement> {
    render_right_window_controls_interactive(platform, is_maximized, theme, None)
}

/// Renders right-aligned window controls (`Some` on Windows and Linux; `None` on macOS) with close callback.
pub fn render_right_window_controls_interactive(
    platform: WindowControlsPlatform,
    is_maximized: bool,
    theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> Option<AnyElement> {
    match platform {
        WindowControlsPlatform::Windows => Some(
            windows::render_windows_window_controls_with_close(is_maximized, theme, on_close),
        ),
        WindowControlsPlatform::Linux => Some(linux::render_linux_window_controls_with_close(
            is_maximized,
            theme,
            on_close,
        )),
        WindowControlsPlatform::MacOs => None,
    }
}

/// Renders the full 32px custom titlebar chrome for `platform`.
pub fn render_titlebar_chrome(
    platform: WindowControlsPlatform,
    title: &str,
    is_maximized: bool,
    theme: &GpuiTheme,
) -> AnyElement {
    render_titlebar_chrome_interactive(platform, title, is_maximized, true, theme, None)
}

/// Renders the full 32px custom titlebar chrome with drag region, double-click zoom,
/// inactive-window dimming (macOS), and wired caption/close controls.
pub fn render_titlebar_chrome_interactive(
    platform: WindowControlsPlatform,
    title: &str,
    is_maximized: bool,
    is_window_active: bool,
    theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> AnyElement {
    let (pad_left, pad_right) = platform.titlebar_padding();

    let mut bar = div()
        .id("uwu-titlebar-chrome")
        .flex_shrink_0()
        .w_full()
        .h(ui_rem(TITLEBAR_HEIGHT))
        .overflow_hidden()
        .pl(px(pad_left))
        .pr(px(pad_right))
        .bg(theme.surfaces.mantle)
        .border_b_1()
        .border_color(theme.borders.border_subtle)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0));

    if let Some(left_controls) =
        render_left_window_controls_interactive(platform, is_window_active, theme, on_close.clone())
    {
        bar = bar.child(left_controls);
    }

    bar = bar.child(
        div()
            .id("uwu-titlebar-drag-region")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .flex()
            .items_center()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count >= 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .text_size(ui_rem(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text.primary)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title.to_string()),
            ),
    );

    if let Some(right_controls) =
        render_right_window_controls_interactive(platform, is_maximized, theme, on_close)
    {
        bar = bar.child(right_controls);
    }

    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_widths_and_paddings_are_consistent() {
        assert_eq!(
            WindowControlsPlatform::Windows.controls_total_width(),
            138.0
        );
        assert_eq!(WindowControlsPlatform::MacOs.controls_total_width(), 52.0);
        assert_eq!(WindowControlsPlatform::Linux.controls_total_width(), 88.0);
        assert_eq!(
            WindowControlsPlatform::Windows.titlebar_padding(),
            (10.0, 0.0)
        );
        assert_eq!(
            WindowControlsPlatform::MacOs.titlebar_padding(),
            (12.0, 10.0)
        );
        assert_eq!(
            WindowControlsPlatform::Linux.titlebar_padding(),
            (10.0, 8.0)
        );
        assert_eq!(CaptionButtonType::Close.segoe_glyph(), "\u{e8bb}");
    }
}
