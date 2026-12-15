//! Linux native CSD caption buttons (GNOME / Libadwaita / KDE Plasma).
//! 24px x 24px circular buttons, 8px spacing, neutral/soft red hover, vector icons.

use super::icons::render_caption_glyph_hoverable;
use super::{CaptionButtonType, WindowCloseCallback};
use crate::theme::GpuiTheme;
use gpui::{
    div, px, rgb, transparent_black, AnyElement, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, WindowControlArea,
};

pub const LINUX_BTN_SIZE: f32 = 24.0;
pub const LINUX_BTN_SPACING: f32 = 8.0;

/// Total width of the 3-button Linux caption group (`88.0px`).
#[inline]
pub fn total_width() -> f32 {
    LINUX_BTN_SIZE * 3.0 + LINUX_BTN_SPACING * 2.0
}

fn render_linux_caption_button(
    id: &'static str,
    btn_type: CaptionButtonType,
    theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> AnyElement {
    let fg = theme.text.muted;
    let (hover_bg, hover_fg, control_area) = match btn_type {
        CaptionButtonType::Close => (
            rgb(0xd94854).into(),
            rgb(0xffffff).into(),
            WindowControlArea::Close,
        ),
        CaptionButtonType::Minimize => (
            theme.surfaces.surface1,
            theme.text.primary,
            WindowControlArea::Min,
        ),
        CaptionButtonType::Maximize | CaptionButtonType::Restore => (
            theme.surfaces.surface1,
            theme.text.primary,
            WindowControlArea::Max,
        ),
    };
    let group_name = SharedString::from(format!("grp-{id}"));

    div()
        .id(SharedString::from(id))
        .group(group_name.clone())
        .flex_shrink_0()
        .w(px(LINUX_BTN_SIZE))
        .h(px(LINUX_BTN_SIZE))
        .rounded_full()
        .bg(transparent_black())
        .text_color(fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(control_area)
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| match btn_type {
            CaptionButtonType::Minimize => window.minimize_window(),
            CaptionButtonType::Maximize | CaptionButtonType::Restore => window.zoom_window(),
            CaptionButtonType::Close => {
                if let Some(ref cb) = on_close {
                    cb(window, cx);
                } else {
                    window.remove_window();
                }
            }
        })
        .child(render_caption_glyph_hoverable(
            btn_type, fg, hover_fg, group_name,
        ))
        .into_any_element()
}

/// Renders Linux CSD window controls (Minimize, Maximize/Restore, Close) left-to-right.
pub fn render_linux_window_controls(is_maximized: bool, theme: &GpuiTheme) -> AnyElement {
    render_linux_window_controls_with_close(is_maximized, theme, None)
}

/// Renders Linux CSD window controls with an optional close handler (e.g. dispatching `AppAction::QuitApp`).
pub fn render_linux_window_controls_with_close(
    is_maximized: bool,
    theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> AnyElement {
    let max_type = if is_maximized {
        CaptionButtonType::Restore
    } else {
        CaptionButtonType::Maximize
    };

    div()
        .id("uwu-linux-window-controls")
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(LINUX_BTN_SPACING))
        .child(render_linux_caption_button(
            "linux-btn-min",
            CaptionButtonType::Minimize,
            theme,
            None,
        ))
        .child(render_linux_caption_button(
            "linux-btn-max",
            max_type,
            theme,
            None,
        ))
        .child(render_linux_caption_button(
            "linux-btn-close",
            CaptionButtonType::Close,
            theme,
            on_close,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_controls_total_width_matches_spec() {
        assert_eq!(total_width(), 88.0);
    }
}
