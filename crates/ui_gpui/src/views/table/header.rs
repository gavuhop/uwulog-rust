//! Pure GPUI Log Table Header (resizable & drag-reorderable columns — Stage 3).

use super::{LogTableEvent, LogTableView};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    div, px, AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled,
};
use std::time::Instant;
use uwu_ui_core::animation::{Point2D, Rect2D};
use uwu_ui_core::state::{ColumnItem, ColumnState};

pub const TABLE_HEADER_HEIGHT: f32 = 28.0;

pub const MIN_COLUMN_WIDTH: f32 = 40.0;
/// Minimum width of the `message` column when in Auto-fill mode (`width == 0.0`).
pub const DEFAULT_MESSAGE_MIN_WIDTH: f32 = 350.0;
const MAX_COLUMN_WIDTH: f32 = 4096.0;

/// Active header column resize state tracked during pointer drag.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnResizeDrag {
    pub col_name: String,
    pub start_pointer_x: f32,
    pub start_width: f32,
}

/// Enforces uniform minimum (`40.0px`) and maximum (`4096.0px`) finite column widths.
pub fn clamp_column_width(_col_name: &str, requested_width: f32) -> f32 {
    if requested_width.is_finite() {
        requested_width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
    } else {
        MIN_COLUMN_WIDTH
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
/// - Preserves exact clamped pixel widths for all columns with `width > 0.0`.
/// - When the canonical `message` column has `width == 0.0` (the Auto-fill sentinel), expands it
///   to fill any remaining horizontal `viewport_width` (never shrinking below `350.0px`).
pub fn resolve_effective_columns(
    visible_cols: &[ColumnItem],
    _sample_ts: Option<&str>,
    viewport_width: f32,
) -> Vec<ColumnItem> {
    let mut auto_msg_idx: Option<usize> = None;
    let mut resolved: Vec<ColumnItem> = visible_cols
        .iter()
        .enumerate()
        .map(|(idx, col)| {
            let mut c = col.clone();
            if c.width == 0.0
                && uwu_core_schema::StandardField::from_alias(&c.name)
                    == Some(uwu_core_schema::StandardField::Message)
            {
                auto_msg_idx = Some(idx);
                c.width = DEFAULT_MESSAGE_MIN_WIDTH;
            } else {
                c.width = clamp_column_width(&c.name, c.width);
            }
            c
        })
        .collect();

    if let Some(msg_idx) = auto_msg_idx {
        if viewport_width.is_finite() && viewport_width > 0.0 {
            let other_width: f32 = resolved
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != msg_idx)
                .map(|(_, c)| c.width)
                .sum();
            let remaining = (viewport_width - other_width).max(0.0);
            let target = DEFAULT_MESSAGE_MIN_WIDTH.max(remaining);
            resolved[msg_idx].width = clamp_column_width(&resolved[msg_idx].name, target);
        }
    }

    resolved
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

impl LogTableView {
    pub(super) fn set_hovered_resize_col(
        &mut self,
        col_name: String,
        is_hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let changed = if is_hovered {
            if self.hovered_resize_col.as_deref() != Some(col_name.as_str()) {
                self.hovered_resize_col = Some(col_name);
                true
            } else {
                false
            }
        } else if self.hovered_resize_col.as_deref() == Some(col_name.as_str()) {
            self.hovered_resize_col = None;
            true
        } else {
            false
        };
        if changed {
            cx.notify();
        }
    }

    /// Renders the interactive pure GPUI log table header with resize handles, drag-reorder triggers,
    /// drop-target edge highlights, and `MoveAnimationManager` visual offsets.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_header(
        &self,
        visible_cols: &[ColumnItem],
        anim_offsets: &[f32],
        dragged_name: Option<&str>,
        h_scroll_offset: f32,
        drag_pointer_x: Option<f32>,
        active_resize_col: Option<&str>,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scroll_x = if h_scroll_offset.is_finite() {
            h_scroll_offset.max(0.0)
        } else {
            0.0
        };
        let is_any_dragging = dragged_name.is_some();
        let dragged_idx = dragged_name.and_then(|d| visible_cols.iter().position(|c| c.name == d));
        let spans = compute_column_spans(visible_cols, scroll_x);
        let drop_target_idx = dragged_name
            .zip(drag_pointer_x)
            .and_then(|(dragged, px_x)| find_drop_target_idx(dragged, visible_cols, &spans, px_x));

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
            let anim_offset_x = anim_offsets.get(col_idx).copied().unwrap_or(0.0);

            let is_dragged = dragged_name == Some(col.name.as_str());
            let is_drop_target = drop_target_idx == Some(col_idx);
            let drop_on_right = match (dragged_idx, is_drop_target) {
                (Some(d), true) => Some(col_idx > d),
                _ => None,
            };

            let hover_bg = theme.log.row_hover;
            let text_color = if is_dragged || is_drop_target {
                theme.text.primary
            } else {
                theme.text.muted
            };
            let pill_bg = if is_dragged {
                theme.text.accent.opacity(0.24)
            } else if is_drop_target {
                theme.surfaces.surface1
            } else if is_any_dragging {
                theme.surfaces.surface0.opacity(0.65)
            } else {
                gpui::transparent_black()
            };

            let mut inner_pill = div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .overflow_hidden();

            if is_any_dragging {
                inner_pill = inner_pill
                    .mx(px(2.0))
                    .my(px(2.0))
                    .px(px(6.0))
                    .rounded(px(3.0))
                    .bg(pill_bg);
            } else {
                inner_pill = inner_pill.px(px(8.0));
            }

            inner_pill = inner_pill.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_ui()
                    .ui_label_line_height()
                    .text_color(text_color)
                    .child(col.name.to_uppercase()),
            );

            // Insertion edge indicator bar when this column is the active drop target
            if let Some(on_right) = drop_on_right {
                let mut edge = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(3.0))
                    .bg(theme.text.primary);
                edge = if on_right {
                    edge.right_0()
                } else {
                    edge.left_0()
                };
                inner_pill = inner_pill.child(edge);
            }

            let drag_name = col.name.clone();
            let mut cell = div()
                .id(SharedString::from(format!("table-hdr-col-{col_idx}")))
                .relative()
                .left(px(anim_offset_x))
                .w(px(w))
                .min_w(px(w))
                .max_w(px(w))
                .h(ui_rem(TABLE_HEADER_HEIGHT))
                .flex_shrink_0()
                .bg(theme.surfaces.mantle)
                .border_r_1()
                .border_color(theme.borders.border)
                .flex()
                .items_center()
                .overflow_hidden();

            cell = if is_any_dragging {
                cell.cursor_grabbing()
            } else {
                cell.cursor_grab().hover(move |s| s.bg(hover_bg))
            };
            cell = cell.child(inner_pill).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(LogTableEvent::BeginHeaderDrag {
                        col_name: drag_name.clone(),
                        width: w,
                        pointer_x: f32::from(event.position.x),
                        pointer_y: f32::from(event.position.y),
                    });
                }),
            );

            // Right-edge 7px interactive resize handle with active/hover 2px accent indicator
            let is_resize_active = active_resize_col == Some(col.name.as_str());
            let hover_name = col.name.clone();
            let resize_name = col.name.clone();
            let mut resize_handle = div()
                .id(SharedString::from(format!("table-hdr-resize-{col_idx}")))
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(7.0))
                .cursor_col_resize()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.set_hovered_resize_col(hover_name.clone(), *hovered, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if event.click_count >= 2 {
                            let width = this.compute_auto_fit_width(&resize_name, window, cx);
                            cx.emit(LogTableEvent::AutoFitColumn {
                                col_name: resize_name.clone(),
                                width,
                            });
                        } else {
                            cx.emit(LogTableEvent::BeginColumnResize {
                                col_name: resize_name.clone(),
                                start_width: w,
                                pointer_x: f32::from(event.position.x),
                            });
                        }
                    }),
                );

            if is_resize_active {
                resize_handle = resize_handle.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(2.0))
                        .bg(theme.text.accent),
                );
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

    /// Renders full-height interactive vertical column divider & resize bars aligned with
    /// `visible_cols` and `h_scroll_offset`. Uses the exact same flex-row column layout and
    /// `border_r_1()` geometry as [`Self::render_header`] so vertical dividers stay
    /// pixel-aligned with header borders across all DPI scale factors and fractional widths.
    pub(super) fn render_column_dividers(
        &self,
        visible_cols: &[ColumnItem],
        h_scroll_offset: f32,
        active_resize_col: Option<&str>,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scroll_x = if h_scroll_offset.is_finite() {
            h_scroll_offset.max(0.0)
        } else {
            0.0
        };
        let total_w = total_visible_columns_width(visible_cols);

        let mut row = div()
            .relative()
            .left(px(-scroll_x))
            .w(px(total_w))
            .min_w_full()
            .h_full()
            .flex()
            .items_stretch();

        for (col_idx, col) in visible_cols.iter().enumerate() {
            let w = clamp_column_width(&col.name, col.width);
            let is_active = active_resize_col == Some(col.name.as_str());

            let mut col_wrap = div()
                .relative()
                .w(px(w))
                .min_w(px(w))
                .max_w(px(w))
                .h_full()
                .flex_shrink_0()
                .border_r_1()
                .border_color(theme.borders.border);

            if is_active {
                col_wrap = col_wrap.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(2.0))
                        .bg(theme.text.accent),
                );
            }

            let hover_name = col.name.clone();
            let resize_name = col.name.clone();
            let strip = div()
                .id(SharedString::from(format!("table-col-divider-{col_idx}")))
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-3.0))
                .w(px(7.0))
                .cursor_col_resize()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.set_hovered_resize_col(hover_name.clone(), *hovered, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if event.click_count >= 2 {
                            let width = this.compute_auto_fit_width(&resize_name, window, cx);
                            cx.emit(LogTableEvent::AutoFitColumn {
                                col_name: resize_name.clone(),
                                width,
                            });
                        } else {
                            cx.emit(LogTableEvent::BeginColumnResize {
                                col_name: resize_name.clone(),
                                start_width: w,
                                pointer_x: f32::from(event.position.x),
                            });
                        }
                    }),
                );

            col_wrap = col_wrap.child(strip);
            row = row.child(col_wrap);
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .child(row)
            .into_any_element()
    }
}

/// Renders the floating column drag ghost pill tracking `(pointer_x, pointer_y)`.
pub fn render_drag_ghost(
    col_name: &str,
    width: f32,
    pointer_x: f32,
    pointer_y: Option<f32>,
    theme: &GpuiTheme,
) -> AnyElement {
    let ghost_w = if width.is_finite() {
        width.clamp(110.0, 220.0)
    } else {
        140.0
    };
    let ghost_h = 26.0;
    let px_x = if pointer_x.is_finite() {
        pointer_x
    } else {
        0.0
    };
    let left = (px_x - ghost_w * 0.5).max(0.0);
    let top = pointer_y
        .filter(|y| y.is_finite())
        .map(|y| (y - crate::views::TITLEBAR_HEIGHT - ghost_h * 0.5).max(0.0))
        .unwrap_or(1.0);

    div()
        .id("table-header-drag-ghost")
        .absolute()
        .top(px(top))
        .left(px(left))
        .w(px(ghost_w))
        .h(ui_rem(ghost_h))
        .rounded(px(5.0))
        .bg(theme.surfaces.surface1.opacity(0.95))
        .border_1()
        .border_color(theme.borders.border)
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.18),
            offset: gpui::point(px(0.0), px(3.0)),
            blur_radius: px(8.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .px(px(8.0))
        .flex()
        .items_center()
        .overflow_hidden()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_ui()
                .ui_label_line_height()
                .text_color(theme.text.primary)
                .child(col_name.to_uppercase()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_width_clamping_enforces_uniform_minimum_and_handles_non_finite_values() {
        assert_eq!(clamp_column_width("ts", 10.0), 40.0);
        assert_eq!(clamp_column_width("timestamp", 200.0), 200.0);
        assert_eq!(clamp_column_width("lvl", 20.0), 40.0);
        assert_eq!(clamp_column_width("msg", 35.0), 40.0);
        assert_eq!(clamp_column_width("msg", 50.0), 50.0);
        assert_eq!(clamp_column_width("service", 15.0), 40.0);
        assert_eq!(clamp_column_width("service", f32::NAN), 40.0);
        assert_eq!(clamp_column_width("service", 9000.0), MAX_COLUMN_WIDTH);
    }

    #[test]
    fn resolve_effective_columns_expands_auto_message_and_preserves_explicit_widths() {
        let cols = vec![
            ColumnItem {
                name: "timestamp".to_string(),
                visible: true,
                width: 150.0,
            },
            ColumnItem {
                name: "level".to_string(),
                visible: true,
                width: 56.0,
            },
            ColumnItem {
                name: "message".to_string(),
                visible: true,
                width: 0.0,
            },
        ];

        // Wide viewport: auto message (0.0) expands to fill remaining width (1280 - 206 = 1074)
        let effective_wide = resolve_effective_columns(&cols, None, 1280.0);
        assert_eq!(effective_wide[0].width, 150.0);
        assert_eq!(effective_wide[1].width, 56.0);
        assert_eq!(effective_wide[2].width, 1074.0);

        // Narrow viewport: auto message never shrinks below 350.0
        let effective_narrow = resolve_effective_columns(&cols, None, 400.0);
        assert_eq!(effective_narrow[2].width, 350.0);

        // Explicit message width (even 350.0) is preserved without auto-expanding
        let mut explicit_cols = cols;
        explicit_cols[2].width = 350.0;
        let effective_locked = resolve_effective_columns(&explicit_cols, None, 1920.0);
        assert_eq!(effective_locked[2].width, 350.0);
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
