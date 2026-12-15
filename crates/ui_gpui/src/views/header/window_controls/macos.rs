//! macOS native Traffic Lights window controls (Close: Red, Minimize: Yellow, Zoom: Green).
//! Supports inactive-window dimming, group-hover inner glyphs, and native click/WindowControlArea actions.

use super::WindowCloseCallback;
use crate::theme::GpuiTheme;
use gpui::{
    div, px, rgb, transparent_black, AnyElement, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    WindowControlArea,
};
use uwu_icons::{gpui_svg, IconName};

pub const TRAFFIC_LIGHT_DIAMETER: f32 = 12.0;
pub const TRAFFIC_LIGHT_SPACING: f32 = 8.0;
const TRAFFIC_LIGHT_GROUP: &str = "uwu-macos-traffic-lights-grp";

/// Width of the 3 traffic light circles and their gaps (`52.0px`).
#[inline]
pub fn total_width() -> f32 {
    TRAFFIC_LIGHT_DIAMETER * 3.0 + TRAFFIC_LIGHT_SPACING * 2.0
}

/// Safe width reserved on the top-left of the titlebar including padding (`72.0px`).
#[inline]
pub fn safe_width() -> f32 {
    total_width() + 20.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrafficLightKind {
    Close,
    Minimize,
    Zoom,
}

struct TrafficLightPalette {
    fill: Hsla,
    border: Hsla,
    active_fill: Hsla,
    glyph_color: Hsla,
    icon: IconName,
    control_area: WindowControlArea,
}

fn traffic_light_palette(kind: TrafficLightKind) -> TrafficLightPalette {
    match kind {
        TrafficLightKind::Close => TrafficLightPalette {
            fill: rgb(0xff5f56).into(),
            border: rgb(0xe0443e).into(),
            active_fill: rgb(0xbf4942).into(),
            glyph_color: rgb(0x4a1214).into(),
            icon: IconName::Close,
            control_area: WindowControlArea::Close,
        },
        TrafficLightKind::Minimize => TrafficLightPalette {
            fill: rgb(0xffbd2e).into(),
            border: rgb(0xdea123).into(),
            active_fill: rgb(0xc18e22).into(),
            glyph_color: rgb(0x7a4900).into(),
            icon: IconName::Dash,
            control_area: WindowControlArea::Min,
        },
        TrafficLightKind::Zoom => TrafficLightPalette {
            fill: rgb(0x27c93f).into(),
            border: rgb(0x1aab29).into(),
            active_fill: rgb(0x1d9730).into(),
            glyph_color: rgb(0x0a4d14).into(),
            icon: IconName::Plus,
            control_area: WindowControlArea::Max,
        },
    }
}

fn traffic_light_dot(
    id: &'static str,
    kind: TrafficLightKind,
    is_window_active: bool,
    on_close: Option<WindowCloseCallback>,
) -> AnyElement {
    let pal = traffic_light_palette(kind);
    let inactive_fill: Hsla = rgb(0x4a4c54).into();
    let inactive_border: Hsla = rgb(0x3e4046).into();

    let (base_fill, base_border) = if is_window_active {
        (pal.fill, pal.border)
    } else {
        (inactive_fill, inactive_border)
    };

    let fill_on_group_hover = pal.fill;
    let border_on_group_hover = pal.border;
    let active_fill = pal.active_fill;
    let glyph_color = pal.glyph_color;

    div()
        .id(SharedString::from(id))
        .flex_shrink_0()
        .w(px(TRAFFIC_LIGHT_DIAMETER))
        .h(px(TRAFFIC_LIGHT_DIAMETER))
        .rounded_full()
        .bg(base_fill)
        .border_1()
        .border_color(base_border)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(pal.control_area)
        .group_hover(TRAFFIC_LIGHT_GROUP, move |style| {
            style
                .bg(fill_on_group_hover)
                .border_color(border_on_group_hover)
        })
        .active(move |style| style.bg(active_fill))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| match kind {
            TrafficLightKind::Close => {
                if let Some(ref cb) = on_close {
                    cb(window, cx);
                } else {
                    window.remove_window();
                }
            }
            TrafficLightKind::Minimize => window.minimize_window(),
            TrafficLightKind::Zoom => window.zoom_window(),
        })
        .child(
            gpui_svg(pal.icon)
                .size(px(7.0))
                .text_color(transparent_black())
                .group_hover(TRAFFIC_LIGHT_GROUP, move |style| {
                    style.text_color(glyph_color)
                }),
        )
        .into_any_element()
}

/// Renders the macOS Traffic Lights cluster (Close, Minimize, Zoom) on the left of the titlebar.
pub fn render_macos_window_controls(theme: &GpuiTheme) -> AnyElement {
    render_macos_window_controls_with_state(true, theme, None)
}

/// Renders macOS Traffic Lights with explicit window-active dimming state and optional close callback.
pub fn render_macos_window_controls_with_state(
    is_window_active: bool,
    _theme: &GpuiTheme,
    on_close: Option<WindowCloseCallback>,
) -> AnyElement {
    div()
        .id("uwu-macos-window-controls")
        .group(TRAFFIC_LIGHT_GROUP)
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(TRAFFIC_LIGHT_SPACING))
        .pr(px(8.0))
        .child(traffic_light_dot(
            "macos-btn-close",
            TrafficLightKind::Close,
            is_window_active,
            on_close,
        ))
        .child(traffic_light_dot(
            "macos-btn-min",
            TrafficLightKind::Minimize,
            is_window_active,
            None,
        ))
        .child(traffic_light_dot(
            "macos-btn-zoom",
            TrafficLightKind::Zoom,
            is_window_active,
            None,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_traffic_lights_widths_match_spec() {
        assert_eq!(total_width(), 52.0);
        assert_eq!(safe_width(), 72.0);
    }
}
