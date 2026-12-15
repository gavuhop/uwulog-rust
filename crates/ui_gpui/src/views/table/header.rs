//! Pure GPUI Log Table Header (resizable & drag-reorderable columns — Stage 3).

use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Styled, Window,
};
use std::rc::Rc;
use std::time::Instant;
use uwu_core_schema::StandardField;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::animation::{Point2D, Rect2D};
use uwu_ui_core::state::{ColumnItem, ColumnState};

pub const TABLE_HEADER_HEIGHT: f32 = 28.0;

const MIN_TIMESTAMP_WIDTH: f32 = 130.0;
const MIN_LEVEL_WIDTH: f32 = 60.0;
const MIN_MESSAGE_WIDTH: f32 = 100.0;
const MIN_CUSTOM_WIDTH: f32 = 40.0;
const MAX_COLUMN_WIDTH: f32 = 4096.0;

/// Callback invoked when the user begins dragging a column header to reorder it.
/// Arguments: `(column_name, column_width, pointer_x, window, app)`.
pub type HeaderDragStartCallback = Rc<dyn Fn(String, f32, f32, &mut Window, &mut App) + 'static>;

/// Callback invoked when the user begins dragging a column's right resize handle.
/// Arguments: `(column_name, initial_width, pointer_x, window, app)`.
pub type HeaderResizeStartCallback = Rc<dyn Fn(String, f32, f32, &mut Window, &mut App) + 'static>;

/// Active header column resize state tracked during pointer drag.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnResizeDrag {
    pub col_name: String,
    pub start_pointer_x: f32,
    pub start_width: f32,
}

/// Interactive callbacks for [`render_table_header_interactive`].
#[derive(Default, Clone)]
pub struct TableHeaderCallbacks {
    pub on_drag_start: Option<HeaderDragStartCallback>,
    pub on_resize_start: Option<HeaderResizeStartCallback>,
}

/// Enforces minimum & finite column widths per [`StandardField`] role:
/// `Timestamp >= 130.0`, `Level >= 60.0`, `Message >= 100.0`, custom `>= 40.0`.
pub fn clamp_column_width(col_name: &str, requested_width: f32) -> f32 {
    let min_w = match StandardField::from_alias(col_name) {
        Some(StandardField::Timestamp) => MIN_TIMESTAMP_WIDTH,
        Some(StandardField::Level) => MIN_LEVEL_WIDTH,
        Some(StandardField::Message) => MIN_MESSAGE_WIDTH,
        Some(StandardField::Id) | None => MIN_CUSTOM_WIDTH,
    };
    if requested_width.is_finite() {
        requested_width.clamp(min_w, MAX_COLUMN_WIDTH)
    } else {
        min_w
    }
}

/// Computes horizontal `(start_x, end_x)` spans for `visible_cols` after applying `h_scroll_offset`.
pub fn compute_column_spans(visible_cols: &[ColumnItem], h_scroll_offset: f32) -> Vec<(f32, f32)> {
    let scroll_x = if h_scroll_offset.is_finite() {
        h_scroll_offset.max(0.0)
    } else {
        0.0
    };
    let mut spans = Vec::with_capacity(visible_cols.len());
    let mut cursor = -scroll_x;
    for col in visible_cols {
        let w = clamp_column_width(&col.name, col.width);
        spans.push((cursor, cursor + w));
        cursor += w;
    }
    spans
}

/// Computes effective display columns for rendering:
/// - Ensures `Timestamp` fits `sample_ts` (so ISO-8601 timestamps never clip) and `Level` fits standard badges.
/// - Expands `Message` (or the last visible column) to fill any remaining `viewport_width` so no
///   empty dead space appears on the right edge.
pub fn resolve_effective_columns(
    visible_cols: &[ColumnItem],
    sample_ts: Option<&str>,
    viewport_width: f32,
) -> Vec<ColumnItem> {
    if visible_cols.is_empty() {
        return Vec::new();
    }

    let ts_chars = sample_ts.map(|s| s.chars().count()).unwrap_or(19);
    let ts_needed = (ts_chars as f32 * 8.6 + 24.0).clamp(180.0, 296.0);
    let level_needed = 86.0_f32;

    let mut effective: Vec<ColumnItem> = visible_cols
        .iter()
        .map(|col| {
            let mut c = col.clone();
            let base_w = clamp_column_width(&c.name, c.width);
            c.width = match StandardField::from_alias(&c.name) {
                Some(StandardField::Timestamp) => base_w.max(ts_needed),
                Some(StandardField::Level) => base_w.max(level_needed),
                _ => base_w,
            };
            c
        })
        .collect();

    if viewport_width.is_finite() && viewport_width > 0.0 {
        let total_w: f32 = effective.iter().map(|c| c.width).sum();
        // Reserve subtle breathing room for the overlay vertical scrollbar
        let target_w = (viewport_width - 2.0).max(0.0);
        if total_w < target_w {
            let extra = target_w - total_w;
            let expand_idx = effective
                .iter()
                .position(|c| {
                    matches!(
                        StandardField::from_alias(&c.name),
                        Some(StandardField::Message)
                    )
                })
                .unwrap_or(effective.len() - 1);
            if let Some(target_col) = effective.get_mut(expand_idx) {
                target_col.width = clamp_column_width(&target_col.name, target_col.width + extra);
            }
        }
    }

    effective
}

/// Computes total content width of all visible columns.
pub fn total_visible_columns_width(visible_cols: &[ColumnItem]) -> f32 {
    visible_cols
        .iter()
        .map(|col| clamp_column_width(&col.name, col.width))
        .sum()
}

/// Finds the drop target column index when dragging `dragged_name` over `col_spans` at `pointer_x`,
/// matching `crates/ui_gui/src/views/table/header.rs`.
pub fn find_drop_target_idx(
    dragged_name: &str,
    visible_cols: &[ColumnItem],
    col_spans: &[(f32, f32)],
    pointer_x: f32,
) -> Option<usize> {
    if col_spans.is_empty() || col_spans.len() != visible_cols.len() || !pointer_x.is_finite() {
        return None;
    }
    let first_min = col_spans.first()?.0;
    let last_max = col_spans.last()?.1;
    if pointer_x < first_min || pointer_x > last_max {
        return None;
    }
    let target_idx = (0..col_spans.len() - 1)
        .position(|i| pointer_x < (col_spans[i].1 + col_spans[i + 1].0) * 0.5)
        .unwrap_or(col_spans.len() - 1);
    (visible_cols[target_idx].name != dragged_name).then_some(target_idx)
}

/// Computes the active horizontal reorder animation offset for `col_name` at `now`.
/// Returns `0.0` once the animation finishes or is reset so headers never freeze at stale positions.
pub fn compute_header_anim_offset_x(
    columns: &ColumnState,
    col_name: &str,
    span_start: f32,
    width: f32,
    now: Instant,
) -> f32 {
    if !columns.table_animations.is_animating(col_name, now) {
        return 0.0;
    }
    let logical_rect =
        Rect2D::from_min_size(Point2D::new(span_start, 0.0), width, TABLE_HEADER_HEIGHT);
    let visual_rect = columns
        .table_animations
        .visual_rect_2d(col_name, logical_rect, now);
    let offset = visual_rect.min.x - logical_rect.min.x;
    if offset.is_finite() {
        offset
    } else {
        0.0
    }
}

/// Renders the pure GPUI log table column header bar synchronized with `h_scroll_offset`.
pub fn render_table_header(
    visible_cols: &[ColumnItem],
    columns: &ColumnState,
    h_scroll_offset: f32,
    theme: &GpuiTheme,
) -> AnyElement {
    render_table_header_interactive(
        visible_cols,
        columns,
        h_scroll_offset,
        None,
        theme,
        TableHeaderCallbacks::default(),
    )
}

/// Renders the interactive pure GPUI log table header with resize handles, drag-reorder triggers,
/// drop-target edge highlights, and `MoveAnimationManager` visual offsets.
pub fn render_table_header_interactive(
    visible_cols: &[ColumnItem],
    columns: &ColumnState,
    h_scroll_offset: f32,
    drag_pointer_x: Option<f32>,
    theme: &GpuiTheme,
    callbacks: TableHeaderCallbacks,
) -> AnyElement {
    let scroll_x = if h_scroll_offset.is_finite() {
        h_scroll_offset.max(0.0)
    } else {
        0.0
    };
    let dragged_name = columns.header_drag.as_ref().map(|d| d.name.as_str());
    let dragged_idx = dragged_name.and_then(|d| visible_cols.iter().position(|c| c.name == d));
    let spans = compute_column_spans(visible_cols, scroll_x);
    let drop_target_idx = dragged_name
        .zip(drag_pointer_x)
        .and_then(|(dragged, px_x)| find_drop_target_idx(dragged, visible_cols, &spans, px_x));

    let now = Instant::now();
    let total_w = total_visible_columns_width(visible_cols);

    let mut row = div()
        .relative()
        .left(px(-scroll_x))
        .w(px(total_w))
        .min_w_full()
        .h(ui_rem(TABLE_HEADER_HEIGHT))
        .flex()
        .items_center();

    for (col_idx, col) in visible_cols.iter().enumerate() {
        let w = clamp_column_width(&col.name, col.width);
        let span_start = spans.get(col_idx).map_or(0.0, |s| s.0);
        let anim_offset_x = compute_header_anim_offset_x(columns, &col.name, span_start, w, now);

        let is_dragged = dragged_name == Some(col.name.as_str());
        let is_drop_target = drop_target_idx == Some(col_idx);
        let drop_on_right = match (dragged_idx, is_drop_target) {
            (Some(d), true) => Some(col_idx > d),
            _ => None,
        };

        let bg = if is_dragged {
            theme.surfaces.surface1
        } else if is_drop_target {
            theme.surfaces.surface0
        } else {
            theme.surfaces.mantle
        };
        let hover_bg = theme.log.row_hover;
        let text_color = if is_dragged || is_drop_target {
            theme.text.primary
        } else {
            theme.text.muted
        };

        let mut cell = div()
            .id(SharedString::from(format!("table-hdr-col-{col_idx}")))
            .relative()
            .left(px(anim_offset_x))
            .w(px(w))
            .min_w(px(w))
            .max_w(px(w))
            .h(ui_rem(TABLE_HEADER_HEIGHT))
            .flex_shrink_0()
            .bg(bg)
            .border_r_1()
            .border_color(theme.borders.border_subtle)
            .flex()
            .items_center()
            .pl(px(8.0))
            .pr(px(8.0))
            .overflow_hidden()
            .cursor_grab()
            .hover(move |s| s.bg(hover_bg))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_ui_sm()
                    .ui_label_line_height()
                    .text_color(text_color)
                    .child(col.name.to_uppercase()),
            );

        if let Some(ref on_drag_start) = callbacks.on_drag_start {
            let cb = Rc::clone(on_drag_start);
            let name = col.name.clone();
            cell = cell.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                cx.stop_propagation();
                cb(name.clone(), w, f32::from(event.position.x), window, cx);
            });
        }

        // Insertion edge indicator bar when this column is the active drop target
        if let Some(on_right) = drop_on_right {
            let mut edge = div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(3.0))
                .bg(theme.text.accent);
            edge = if on_right {
                edge.right_0()
            } else {
                edge.left_0()
            };
            cell = cell.child(edge);
        }

        // Right-edge 6px interactive resize handle
        let mut resize_handle = div()
            .id(SharedString::from(format!("table-hdr-resize-{col_idx}")))
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(6.0))
            .cursor_col_resize();

        if let Some(ref on_resize_start) = callbacks.on_resize_start {
            let cb = Rc::clone(on_resize_start);
            let name = col.name.clone();
            resize_handle =
                resize_handle.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    cb(name.clone(), w, f32::from(event.position.x), window, cx);
                });
        }

        cell = cell.child(resize_handle);
        row = row.child(cell);
    }

    div()
        .id("table-header-bar")
        .w_full()
        .h(ui_rem(TABLE_HEADER_HEIGHT))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(theme.surfaces.mantle)
        .border_b_1()
        .border_color(theme.borders.border_subtle)
        .child(row)
        .into_any_element()
}

/// Renders the floating column drag ghost chip tracking `pointer_x`.
pub fn render_drag_ghost(
    col_name: &str,
    width: f32,
    pointer_x: f32,
    theme: &GpuiTheme,
) -> AnyElement {
    let ghost_w = if width.is_finite() {
        width.max(30.0)
    } else {
        80.0
    };
    let px_x = if pointer_x.is_finite() {
        pointer_x
    } else {
        0.0
    };
    let left = (px_x - ghost_w * 0.5).max(0.0);

    div()
        .id("table-header-drag-ghost")
        .absolute()
        .top_0()
        .left(px(left))
        .w(px(ghost_w))
        .h(ui_rem(TABLE_HEADER_HEIGHT))
        .rounded(px(4.0))
        .bg(theme.surfaces.surface0.opacity(0.95))
        .border_1()
        .border_color(theme.text.accent)
        .px(px(6.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .overflow_hidden()
        .child(
            gpui_svg(IconName::GripVertical)
                .size(px(10.0))
                .flex_shrink_0()
                .text_color(theme.text.accent),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_ui_sm()
                .text_color(theme.text.primary)
                .child(col_name.to_uppercase()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_width_clamping_respects_standard_aliases_and_non_finite_values() {
        assert_eq!(clamp_column_width("ts", 10.0), 130.0);
        assert_eq!(clamp_column_width("timestamp", 200.0), 200.0);
        assert_eq!(clamp_column_width("lvl", 20.0), 60.0);
        assert_eq!(clamp_column_width("msg", 50.0), 100.0);
        assert_eq!(clamp_column_width("service", 15.0), 40.0);
        assert_eq!(clamp_column_width("service", f32::NAN), 40.0);
    }

    #[test]
    fn header_anim_offset_returns_zero_after_completion_or_reset() {
        let mut columns = ColumnState::default();
        let start = Instant::now() - std::time::Duration::from_millis(500);
        columns.table_animations.start(
            "level",
            Point2D::new(0.0, 0.0),
            Point2D::new(150.0, 0.0),
            start,
        );
        // Even if update_step has not run yet, a finished animation must yield 0.0 offset
        // instead of freezing at stale `anim.to` after horizontal scroll.
        let now = Instant::now();
        assert_eq!(
            compute_header_anim_offset_x(&columns, "level", 50.0, 60.0, now),
            0.0
        );

        // Active animation produces a non-zero offset until reset, then strictly 0.0.
        columns.table_animations.start(
            "level",
            Point2D::new(0.0, 0.0),
            Point2D::new(150.0, 0.0),
            now,
        );
        assert!(
            compute_header_anim_offset_x(&columns, "level", 150.0, 60.0, now).abs() > 1.0,
            "Active reorder animation should produce non-zero visual offset"
        );
        columns.table_animations.reset();
        assert_eq!(
            compute_header_anim_offset_x(&columns, "level", 100.0, 60.0, now),
            0.0
        );
    }
}
