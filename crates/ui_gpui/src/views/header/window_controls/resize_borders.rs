//! Client-side window resize border hit zones (4 edges & 4 corners).

use super::{linux, macos, windows, WindowControlsPlatform, TITLEBAR_HEIGHT};
use gpui::{
    div, px, AnyElement, CursorStyle, InteractiveElement, IntoElement, MouseButton, SharedString,
    Styled,
};

pub const RESIZE_BORDER_THICKNESS: f32 = 5.0;
pub const RESIZE_CORNER_SIZE: f32 = 14.0;

/// Resize border inset thickness in logical pixels.
#[inline]
pub fn resize_border_inset() -> f32 {
    RESIZE_BORDER_THICKNESS
}

/// Cardinal/diagonal window resize hit-test zones for frameless/CSD windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeEdge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ResizeEdge {
    /// Converts to GPUI's native [`gpui::ResizeEdge`] for `window.start_window_resize(...)`.
    #[inline]
    pub fn to_gpui(self) -> gpui::ResizeEdge {
        match self {
            Self::Top => gpui::ResizeEdge::Top,
            Self::Bottom => gpui::ResizeEdge::Bottom,
            Self::Left => gpui::ResizeEdge::Left,
            Self::Right => gpui::ResizeEdge::Right,
            Self::TopLeft => gpui::ResizeEdge::TopLeft,
            Self::TopRight => gpui::ResizeEdge::TopRight,
            Self::BottomLeft => gpui::ResizeEdge::BottomLeft,
            Self::BottomRight => gpui::ResizeEdge::BottomRight,
        }
    }

    /// Returns the appropriate platform resize cursor icon for this edge/corner.
    #[inline]
    pub fn cursor_style(self) -> CursorStyle {
        match self {
            Self::Top | Self::Bottom => CursorStyle::ResizeUpDown,
            Self::Left | Self::Right => CursorStyle::ResizeLeftRight,
            Self::TopLeft | Self::BottomRight => CursorStyle::ResizeUpLeftDownRight,
            Self::TopRight | Self::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
        }
    }
}

/// Computes which resize edge (if any) contains `(x, y)` inside `(width, height)`,
/// excluding top caption button safe zones (full [`TITLEBAR_HEIGHT`]) so window controls remain unobstructed.
pub fn hit_test_resize_edge(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    platform: WindowControlsPlatform,
) -> Option<ResizeEdge> {
    if width <= RESIZE_CORNER_SIZE * 2.0 || height <= RESIZE_CORNER_SIZE * 2.0 {
        return None;
    }

    let t = RESIZE_BORDER_THICKNESS;
    let c = RESIZE_CORNER_SIZE;

    let near_left = x >= 0.0 && x <= t;
    let near_right = x >= width - t && x <= width;
    let near_top = y >= 0.0 && y <= t;
    let near_bottom = y >= height - t && y <= height;

    // Exclude caption button / traffic light zones across the entire titlebar height
    let in_top_controls = (0.0..=TITLEBAR_HEIGHT).contains(&y)
        && match platform {
            WindowControlsPlatform::MacOs => x <= macos::safe_width(),
            WindowControlsPlatform::Windows => x >= width - windows::total_width(),
            WindowControlsPlatform::Linux => x >= width - linux::total_width() - 8.0,
        };
    if in_top_controls {
        return None;
    }

    let in_corner_left = x >= 0.0 && x <= c;
    let in_corner_right = x >= width - c && x <= width;
    let in_corner_top = y >= 0.0 && y <= c;
    let in_corner_bottom = y >= height - c && y <= height;

    if (near_top && in_corner_left) || (near_left && in_corner_top) {
        return Some(ResizeEdge::TopLeft);
    }
    if (near_top && in_corner_right) || (near_right && in_corner_top) {
        return Some(ResizeEdge::TopRight);
    }
    if (near_bottom && in_corner_left) || (near_left && in_corner_bottom) {
        return Some(ResizeEdge::BottomLeft);
    }
    if (near_bottom && in_corner_right) || (near_right && in_corner_bottom) {
        return Some(ResizeEdge::BottomRight);
    }

    if near_top {
        Some(ResizeEdge::Top)
    } else if near_bottom {
        Some(ResizeEdge::Bottom)
    } else if near_left {
        Some(ResizeEdge::Left)
    } else if near_right {
        Some(ResizeEdge::Right)
    } else {
        None
    }
}

fn resize_zone(id: &'static str, edge: ResizeEdge) -> gpui::Stateful<gpui::Div> {
    let gpui_edge = edge.to_gpui();
    div()
        .id(SharedString::from(id))
        .absolute()
        .cursor(edge.cursor_style())
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(gpui_edge);
        })
}

/// Renders transparent edge and corner resize hit zones for frameless/CSD windows,
/// respecting platform caption button safe zones and omitting them when maximized.
pub fn render_resize_borders(
    platform: WindowControlsPlatform,
    is_maximized: bool,
) -> Vec<AnyElement> {
    if is_maximized {
        return Vec::new();
    }

    let t = RESIZE_BORDER_THICKNESS;
    let c = RESIZE_CORNER_SIZE;
    let is_mac = platform == WindowControlsPlatform::MacOs;
    let right_controls_safe = match platform {
        WindowControlsPlatform::Windows => windows::total_width(),
        WindowControlsPlatform::Linux => linux::total_width() + 8.0,
        WindowControlsPlatform::MacOs => 0.0,
    };

    let mut zones = Vec::with_capacity(7);

    // Top edge (excludes traffic lights on macOS or right caption controls on Windows/Linux)
    let top_left_inset = if is_mac { macos::safe_width() } else { c };
    let top_right_inset = if is_mac { c } else { right_controls_safe };
    zones.push(
        resize_zone("uwu-resize-top", ResizeEdge::Top)
            .top_0()
            .left(px(top_left_inset))
            .right(px(top_right_inset))
            .h(px(t))
            .into_any_element(),
    );

    // Bottom edge
    zones.push(
        resize_zone("uwu-resize-bottom", ResizeEdge::Bottom)
            .bottom_0()
            .left(px(c))
            .right(px(c))
            .h(px(t))
            .into_any_element(),
    );

    // Left edge (starts below titlebar on macOS to avoid traffic lights)
    let left_top_inset = if is_mac { TITLEBAR_HEIGHT } else { c };
    zones.push(
        resize_zone("uwu-resize-left", ResizeEdge::Left)
            .left_0()
            .top(px(left_top_inset))
            .bottom(px(c))
            .w(px(t))
            .into_any_element(),
    );

    // Right edge (starts below titlebar on Windows/Linux to avoid Close button)
    let right_top_inset = if is_mac { c } else { TITLEBAR_HEIGHT };
    zones.push(
        resize_zone("uwu-resize-right", ResizeEdge::Right)
            .right_0()
            .top(px(right_top_inset))
            .bottom(px(c))
            .w(px(t))
            .into_any_element(),
    );

    // Top corner opposite the caption buttons
    if !is_mac {
        zones.push(
            resize_zone("uwu-resize-top-left", ResizeEdge::TopLeft)
                .top_0()
                .left_0()
                .w(px(c))
                .h(px(c))
                .into_any_element(),
        );
    } else {
        zones.push(
            resize_zone("uwu-resize-top-right", ResizeEdge::TopRight)
                .top_0()
                .right_0()
                .w(px(c))
                .h(px(c))
                .into_any_element(),
        );
    }

    // Bottom corners (always active on all platforms)
    zones.push(
        resize_zone("uwu-resize-bottom-left", ResizeEdge::BottomLeft)
            .bottom_0()
            .left_0()
            .w(px(c))
            .h(px(c))
            .into_any_element(),
    );
    zones.push(
        resize_zone("uwu-resize-bottom-right", ResizeEdge::BottomRight)
            .bottom_0()
            .right_0()
            .w(px(c))
            .h(px(c))
            .into_any_element(),
    );

    zones
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_hit_test_detects_edges_and_respects_caption_safe_zone() {
        assert_eq!(resize_border_inset(), RESIZE_BORDER_THICKNESS);
        assert_eq!(
            hit_test_resize_edge(640.0, 2.0, 1280.0, 800.0, WindowControlsPlatform::Linux),
            Some(ResizeEdge::Top)
        );
        assert_eq!(
            hit_test_resize_edge(1278.0, 798.0, 1280.0, 800.0, WindowControlsPlatform::Linux),
            Some(ResizeEdge::BottomRight)
        );
        // Inside Windows close button zone at top-right (both top strip and y in (5, 14])
        assert_eq!(
            hit_test_resize_edge(1260.0, 2.0, 1280.0, 800.0, WindowControlsPlatform::Windows),
            None
        );
        assert_eq!(
            hit_test_resize_edge(1278.0, 10.0, 1280.0, 800.0, WindowControlsPlatform::Windows),
            None
        );
        // Inside Linux close button zone at y in (5, 14]
        assert_eq!(
            hit_test_resize_edge(1278.0, 10.0, 1280.0, 800.0, WindowControlsPlatform::Linux),
            None
        );
        // Inside macOS traffic light zone at top-left (both top strip and y in (5, 14])
        assert_eq!(
            hit_test_resize_edge(20.0, 2.0, 1280.0, 800.0, WindowControlsPlatform::MacOs),
            None
        );
        assert_eq!(
            hit_test_resize_edge(2.0, 10.0, 1280.0, 800.0, WindowControlsPlatform::MacOs),
            None
        );
        // Right edge below TITLEBAR_HEIGHT still resizes cleanly
        assert_eq!(
            hit_test_resize_edge(1278.0, 40.0, 1280.0, 800.0, WindowControlsPlatform::Windows),
            Some(ResizeEdge::Right)
        );
        // Rendered resize borders exist when windowed and are omitted when maximized
        assert_eq!(
            render_resize_borders(WindowControlsPlatform::Linux, false).len(),
            7
        );
        assert!(render_resize_borders(WindowControlsPlatform::Linux, true).is_empty());
    }
}
