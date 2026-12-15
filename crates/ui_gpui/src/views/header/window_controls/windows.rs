//! Windows 10/11 native caption buttons (Minimize, Maximize/Restore, Close).
//! 46px x 32px rectangular, contiguous (0px spacing), red close hover.

use super::icons::render_caption_glyph_hoverable;
use super::{CaptionButtonType, WindowCloseCallback};
use crate::theme::GpuiTheme;
use gpui::{
    div, px, rgb, transparent_black, AnyElement, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, WindowControlArea,
};

pub const WINDOW_CONTROL_BTN_WIDTH: f32 = 46.0;
pub const WINDOW_CONTROL_BTN_HEIGHT: f32 = 32.0;

/// Total width of the 3 contiguous Windows caption buttons (`138.0px`).
#[inline]
pub fn total_width() -> f32 {
    WINDOW_CONTROL_BTN_WIDTH * 3.0
}

fn render_windows_caption_button(
    id: &'static str,
    btn_type: CaptionButtonType,
    theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> AnyElement {
    let fg = theme.text.muted;
    let (hover_bg, hover_fg, control_area) = match btn_type {
        CaptionButtonType::Close => (
            rgb(0xe81123).into(),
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
        .w(px(WINDOW_CONTROL_BTN_WIDTH))
        .h(px(WINDOW_CONTROL_BTN_HEIGHT))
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

/// Renders Windows 10/11 caption buttons (Minimize, Maximize/Restore, Close) flush to the top-right.
pub fn render_windows_window_controls(is_maximized: bool, theme: &GpuiTheme) -> AnyElement {
    render_windows_window_controls_with_close(is_maximized, theme, None)
}

/// Renders Windows 10/11 caption buttons with an optional close handler (e.g. dispatching `AppAction::QuitApp`).
pub fn render_windows_window_controls_with_close(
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
        .id("uwu-windows-window-controls")
        .flex_shrink_0()
        .flex()
        .items_center()
        .child(render_windows_caption_button(
            "win-btn-min",
            CaptionButtonType::Minimize,
            theme,
            None,
        ))
        .child(render_windows_caption_button(
            "win-btn-max",
            max_type,
            theme,
            None,
        ))
        .child(render_windows_caption_button(
            "win-btn-close",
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
    fn windows_controls_total_width_is_138() {
        assert_eq!(total_width(), 138.0);
    }
}
