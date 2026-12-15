//! Pure GPUI Virtualized Log Table built on `gpui::uniform_list` (Stage 3).

pub mod autoscroll;
pub mod cell;
pub mod context_menu;
pub mod header;

use crate::theme::{ui_rem, ActiveTheme, GpuiTheme};
use crate::views::detail::{DETAIL_MAX_WIDTH, DETAIL_MIN_WIDTH};
use crate::GpuiShellRoot;
use autoscroll::{render_autoscroll_anchor_with_direction, AutoScrollDirection, AutoScrollState};
use cell::{render_cell, CellRenderState};
use gpui::{
    div, px, uniform_list, AnyElement, App, Bounds, Context, Empty, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels,
    Render, ScrollEvent, ScrollStrategy, SharedString, Styled, UniformListScrollHandle, WeakEntity,
    Window,
};
use header::{
    clamp_column_width, compute_column_spans, compute_header_anim_offset_x, render_drag_ghost,
    resolve_effective_columns, total_visible_columns_width,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use uwu_core_schema::LogEvent;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::session::StreamSummary;
use uwu_ui_core::state::{ActiveTab, ColumnItem, ScrollAlign};

pub const TABLE_ROW_HEIGHT: f32 = 24.0;
pub const MIN_SCROLLBAR_THUMB_SIZE: f32 = 24.0;
pub const SCROLLBAR_THICKNESS: f32 = 12.0;

/// Computed thumb offset & size for a custom vertical or horizontal scrollbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarGeometry {
    pub thumb_offset: f32,
    pub thumb_size: f32,
    pub visible: bool,
}

/// Per-tab isolated scroll state backed by a dedicated [`UniformListScrollHandle`].
#[derive(Clone, Debug)]
pub struct TabScrollState {
    pub list_handle: UniformListScrollHandle,
    pub h_scroll_offset: f32,
    pub last_visible_range: Rc<Cell<Option<(usize, usize)>>>,
    pub body_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub vscrollbar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub hscrollbar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pending_scroll_top_row: Rc<Cell<Option<usize>>>,
}

impl Default for TabScrollState {
    fn default() -> Self {
        Self {
            list_handle: UniformListScrollHandle::new(),
            h_scroll_offset: 0.0,
            last_visible_range: Rc::new(Cell::new(None)),
            body_bounds: Rc::new(Cell::new(None)),
            vscrollbar_bounds: Rc::new(Cell::new(None)),
            hscrollbar_bounds: Rc::new(Cell::new(None)),
            pending_scroll_top_row: Rc::new(Cell::new(None)),
        }
    }
}

impl TabScrollState {
    /// Applies a consumed `(target_row, align)` scroll command onto [`Self::list_handle`].
    pub fn scroll_to_row(&self, row: usize, align: Option<ScrollAlign>) {
        let strategy = match align {
            Some(ScrollAlign::Min) => ScrollStrategy::Top,
            Some(ScrollAlign::Center) => ScrollStrategy::Center,
            Some(ScrollAlign::Max) => ScrollStrategy::Bottom,
            None => ScrollStrategy::Nearest,
        };
        let visible_rows = (self.viewport_height_px(400.0) / TABLE_ROW_HEIGHT)
            .floor()
            .max(1.0) as usize;
        let expected_top = match align {
            Some(ScrollAlign::Min) => row,
            Some(ScrollAlign::Center) => row.saturating_sub(visible_rows / 2),
            Some(ScrollAlign::Max) => row.saturating_sub(visible_rows.saturating_sub(1)),
            None => match self.last_visible_range.get() {
                Some((start, end)) if row >= start && row < end => start,
                Some((_, end)) if row >= end => row.saturating_sub(visible_rows.saturating_sub(1)),
                _ => row,
            },
        };
        self.list_handle.scroll_to_item(row, strategy);
        self.last_visible_range.set(None);
        self.pending_scroll_top_row.set(Some(expected_top));
    }

    /// Clears cached visible-row state and any queued deferred item scroll after a direct
    /// scroll-offset mutation (e.g. wheel or autoscroll) so subsequent queries derive the live
    /// top row from [`Self::vertical_offset_px`] without being clobbered on the next frame.
    pub fn clear_cached_scroll_range(&self) {
        self.list_handle.0.borrow_mut().deferred_scroll_to_item = None;
        self.last_visible_range.set(None);
        self.pending_scroll_top_row.set(None);
    }

    /// Maximum valid horizontal scroll offset `(total_width - viewport_width).max(0.0)`.
    #[inline]
    pub fn max_horizontal_scroll(&self, total_width: f32, fallback_viewport_width: f32) -> f32 {
        if !total_width.is_finite() {
            return 0.0;
        }
        let vw = self.viewport_width_px(fallback_viewport_width);
        (total_width - vw).max(0.0)
    }

    /// Returns current positive vertical scroll offset in logical pixels.
    pub fn vertical_offset_px(&self) -> f32 {
        let off = self.list_handle.0.borrow().base_handle.offset();
        (-f32::from(off.y)).max(0.0)
    }

    /// Returns measured viewport height of the `uniform_list`, falling back to `fallback_height`.
    pub fn viewport_height_px(&self, fallback_height: f32) -> f32 {
        let h = f32::from(self.list_handle.0.borrow().base_handle.bounds().size.height);
        if h.is_finite() && h > 1.0 {
            h
        } else {
            fallback_height.max(1.0)
        }
    }

    /// Returns measured viewport width of the `uniform_list`, falling back to `fallback_width`.
    pub fn viewport_width_px(&self, fallback_width: f32) -> f32 {
        let w = f32::from(self.list_handle.0.borrow().base_handle.bounds().size.width);
        if w.is_finite() && w > 1.0 {
            w
        } else {
            fallback_width.max(1.0)
        }
    }

    /// Returns the first visible row index observed from the pending scroll target, the last
    /// virtualized render pass, or the live vertical scroll offset.
    pub fn first_visible_row(&self, row_count: usize) -> Option<usize> {
        if row_count == 0 {
            return None;
        }
        if let Some(pending_top) = self.pending_scroll_top_row.get() {
            return Some(pending_top.min(row_count - 1));
        }
        if let Some((start, _)) = self.last_visible_range.get() {
            return Some(start.min(row_count - 1));
        }
        let offset_row = (self.vertical_offset_px() / TABLE_ROW_HEIGHT).floor() as usize;
        Some(offset_row.min(row_count - 1))
    }

    /// Returns `true` when the bottom-most row is currently visible or scrolled to end.
    pub fn is_at_bottom(&self, row_count: usize) -> bool {
        if row_count == 0 {
            return true;
        }
        if let Some((_, end)) = self.last_visible_range.get() {
            if end >= row_count {
                return true;
            }
        }
        if let Some(at_end) = self.list_handle.is_scrolled_to_end() {
            return at_end;
        }
        let content_h = row_count as f32 * TABLE_ROW_HEIGHT;
        let viewport_h = self.viewport_height_px(400.0);
        self.vertical_offset_px() + viewport_h >= content_h - 1.0
    }
}

/// Per-session isolated scroll handles & horizontal offsets across Filtered and Unfiltered tabs.
#[derive(Clone, Debug, Default)]
pub struct TableSessionScrollState {
    pub filtered: TabScrollState,
    pub unfiltered: TabScrollState,
}

impl TableSessionScrollState {
    #[inline]
    pub fn tab(&self, tab: ActiveTab) -> &TabScrollState {
        match tab {
            ActiveTab::Filtered => &self.filtered,
            ActiveTab::Unfiltered => &self.unfiltered,
        }
    }

    #[inline]
    pub fn tab_mut(&mut self, tab: ActiveTab) -> &mut TabScrollState {
        match tab {
            ActiveTab::Filtered => &mut self.filtered,
            ActiveTab::Unfiltered => &mut self.unfiltered,
        }
    }
}

/// Active right-click cell context menu state owned by [`GpuiShellRoot`].
#[derive(Debug, Clone)]
pub struct OpenCellContextMenu {
    pub event_id: u64,
    pub col_name: String,
    pub raw_cell_val: String,
    pub is_row_highlighted: bool,
    pub is_raw_tab: bool,
    pub anchor_x: f32,
    pub anchor_y: f32,
}

/// Events emitted by [`LogTableView`] to [`GpuiShellRoot`].
#[derive(Debug, Clone)]
pub enum LogTableEvent {
    Action(AppAction),
    RowClick {
        row_index: usize,
        event_id: u64,
    },
    CellRightClick {
        row_index: usize,
        event_id: u64,
        col_idx: usize,
        is_row_highlighted: bool,
        is_raw_tab: bool,
        anchor_x: f32,
        anchor_y: f32,
    },
    ScrollWheel(ScrollEvent),
    MiddleDown(f32, f32),
    BeginVScrollbarDrag(f32),
    BeginHScrollbarDrag(f32),
    BeginHeaderDrag {
        col_name: String,
        width: f32,
        pointer_x: f32,
        pointer_y: f32,
    },
    BeginColumnResize {
        col_name: String,
        start_width: f32,
        pointer_x: f32,
    },
    AutoFitColumn {
        col_name: String,
        width: f32,
    },
}

/// Per-session scroll handles, column resize, scrollbar drag, and middle-mouse autoscroll state
/// owned directly by [`LogTableView`].
#[derive(Default)]
pub(crate) struct TableInteractionState {
    pub scrolls: std::collections::HashMap<uuid::Uuid, TableSessionScrollState>,
    pub column_resize_drag: Option<header::ColumnResizeDrag>,
    pub autoscroll: Option<(AutoScrollState, AutoScrollDirection)>,
    pub autoscroll_pointer: Option<(f32, f32)>,
    pub autoscroll_stepped_on_move: bool,
    pub vscrollbar_dragging: bool,
    pub hscrollbar_dragging: bool,
}

impl TableInteractionState {
    pub fn clear_autoscroll(&mut self) -> bool {
        let was_active = self.autoscroll.take().is_some();
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        was_active
    }

    pub fn clear_all_drags(&mut self) {
        self.column_resize_drag = None;
        self.clear_autoscroll();
        self.vscrollbar_dragging = false;
        self.hscrollbar_dragging = false;
    }

    pub fn is_any_drag_active(&self) -> bool {
        self.vscrollbar_dragging
            || self.hscrollbar_dragging
            || self.column_resize_drag.is_some()
            || self.autoscroll.is_some()
    }
}

/// Independent GPUI Entity for the Virtualized Log Table.
pub struct LogTableView {
    shell: WeakEntity<GpuiShellRoot>,
    focus_handle: FocusHandle,
    hovered_resize_col: Option<String>,
    interaction: TableInteractionState,
}

impl LogTableView {
    pub fn new(shell: WeakEntity<GpuiShellRoot>, cx: &mut Context<Self>) -> Self {
        Self {
            shell,
            focus_handle: cx.focus_handle(),
            hovered_resize_col: None,
            interaction: TableInteractionState::default(),
        }
    }

    #[inline]
    pub(crate) fn interaction(&self) -> &TableInteractionState {
        &self.interaction
    }

    #[inline]
    pub(crate) fn interaction_mut(&mut self) -> &mut TableInteractionState {
        &mut self.interaction
    }

    /// Measures the optimal auto-fit width for `col_name` across the header label and
    /// currently visible viewport rows (stripping ANSI codes), clamped to `[MIN_COLUMN_WIDTH, 600.0]`.
    pub(crate) fn compute_auto_fit_width(&self, col_name: &str, window: &Window, cx: &App) -> f32 {
        const AUTO_FIT_MAX_WIDTH: f32 = 600.0;
        const CELL_HORIZONTAL_PADDING: f32 = 20.0;

        let rem = window.rem_size();
        let ui_font_size = rem * (crate::theme::FONT_SIZE_PRIMARY / 16.0);
        let buf_font_size = rem * (crate::theme::FONT_SIZE_BUFFER / 16.0);
        let ui_font = crate::theme::ui_font();
        let buf_font = crate::theme::buffer_font();
        let text_system = window.text_system();

        let header_label = SharedString::from(col_name.to_uppercase());
        let header_run = gpui::TextRun {
            len: header_label.len(),
            font: ui_font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut max_text_w = f32::from(
            text_system
                .shape_line(header_label, ui_font_size, &[header_run], None)
                .width,
        );

        if let Some(shell_entity) = self.shell.upgrade() {
            let shell = shell_entity.read(cx);
            if let Some(session) = shell.active_session() {
                let sid = session.session.id;
                let tab = session.view.active_tab;
                let stream = session.view.stream(tab);
                let total_rows = stream.cached_logs.len();
                let (start, end) = self
                    .interaction
                    .scrolls
                    .get(&sid)
                    .and_then(|s| s.tab(tab).last_visible_range.get())
                    .map(|(s, e)| (s.min(total_rows), e.min(total_rows)))
                    .unwrap_or((0, total_rows.min(50)));

                for row_idx in start..end {
                    if let Some(ev) = stream.cached_logs.get(row_idx) {
                        let (display_text, _) = cell::extract_cell_content(ev, col_name);
                        let plain = uwu_core_util::strip_ansi(&display_text);
                        if plain.is_empty() {
                            continue;
                        }
                        let text = SharedString::from(plain.into_owned());
                        let run = gpui::TextRun {
                            len: text.len(),
                            font: buf_font.clone(),
                            color: gpui::black(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let w = f32::from(
                            text_system
                                .shape_line(text, buf_font_size, &[run], None)
                                .width,
                        );
                        if w > max_text_w {
                            max_text_w = w;
                        }
                    }
                }
            }
        }

        (max_text_w + CELL_HORIZONTAL_PADDING)
            .ceil()
            .clamp(header::MIN_COLUMN_WIDTH, AUTO_FIT_MAX_WIDTH)
    }
}

impl EventEmitter<LogTableEvent> for LogTableView {}

impl Focusable for LogTableView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LogTableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shell_entity) = self.shell.upgrade() else {
            return Empty.into_any_element();
        };
        let vp = window.viewport_size();
        let vw = f32::from(vp.width);
        let vh = f32::from(vp.height);
        let theme = cx.theme();

        let (
            sid,
            tab,
            table_w,
            raw_visible_cols,
            row_count,
            layout_version,
            header_drag,
            drag_pointer_x,
            drag_pointer_y,
            anim_offsets,
        ) = {
            let shell = shell_entity.read(cx);
            let Some(session) = shell.active_session() else {
                return Empty.into_any_element();
            };
            let sid = session.session.id;
            let tab = session.view.active_tab;
            let table_w = if session.view.shared.inspector.selected_log.is_some() {
                let detail_w = (vw * session.view.shared.inspector.width_ratio)
                    .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
                (vw - detail_w).max(240.0)
            } else {
                vw
            };
            let raw_visible_cols: Vec<ColumnItem> = session
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            let stream = session.view.stream(tab);
            let row_count = stream.cached_logs.len();
            let sample_ts = stream.cached_logs.front().map(|e| e.timestamp.as_str());
            let h_scroll_preview = self
                .interaction
                .scrolls
                .get(&sid)
                .map_or(0.0, |s| s.tab(tab).h_scroll_offset.max(0.0));
            let effective_cols = resolve_effective_columns(&raw_visible_cols, sample_ts, table_w);
            let spans = compute_column_spans(&effective_cols, h_scroll_preview);
            let now = Instant::now();
            let anim_offsets: Vec<f32> = effective_cols
                .iter()
                .enumerate()
                .map(|(idx, col)| {
                    let w = clamp_column_width(&col.name, col.width);
                    let span_start = spans.get(idx).map_or(0.0, |s| s.0);
                    compute_header_anim_offset_x(
                        &session.view.shared.columns,
                        &col.name,
                        span_start,
                        w,
                        now,
                    )
                })
                .collect();

            (
                sid,
                tab,
                table_w,
                effective_cols,
                row_count,
                session.view.shared.columns.layout_version,
                session.view.shared.columns.header_drag.clone(),
                shell.header_drag_pointer_x(),
                shell.header_drag_pointer_y(),
                anim_offsets,
            )
        };

        if raw_visible_cols.is_empty() {
            return div().size_full().bg(theme.surfaces.base).into_any_element();
        }

        let scroll_state = self
            .interaction
            .scrolls
            .entry(sid)
            .or_default()
            .tab(tab)
            .clone();

        let visible_cols = raw_visible_cols;
        let viewport_w = table_w;
        let viewport_h = scroll_state.viewport_height_px((vh - 96.0).max(100.0));
        let total_w = total_visible_columns_width(&visible_cols);
        let h_scroll = scroll_state.h_scroll_offset.max(0.0);
        let is_raw_tab = tab == ActiveTab::Unfiltered;
        let content_h = row_count as f32 * TABLE_ROW_HEIGHT;
        let v_offset = scroll_state.vertical_offset_px();

        let v_geom = compute_scrollbar_geometry(viewport_h, content_h, v_offset);
        let h_geom = compute_scrollbar_geometry(viewport_w, total_w, h_scroll);

        let visible_range_cell = Rc::clone(&scroll_state.last_visible_range);
        let pending_scroll_top_cell = Rc::clone(&scroll_state.pending_scroll_top_row);
        let cols_rc = Rc::new(visible_cols.clone());
        let theme_copy = theme.clone();
        let shell_weak = self.shell.clone();
        let table_weak = cx.entity().downgrade();

        let list_id = SharedString::from(format!("log-table-live-{sid}-{tab:?}-{layout_version}"));

        let list = uniform_list(list_id, row_count, move |range, _window, cx| {
            visible_range_cell.set(Some((range.start, range.end)));
            pending_scroll_top_cell.set(None);
            let Some(entity) = shell_weak.upgrade() else {
                return Vec::new();
            };
            let shell = entity.read(cx);
            let Some(sess) = shell.sessions().iter().find(|s| s.session.id == sid) else {
                return Vec::new();
            };

            let st = sess.view.stream(tab);
            let tab_state = sess.view.tab_or_main(tab);
            let target_id = tab_state.target_id();
            let selected_id = st.selected_log.as_ref().map(|l| l.id);
            let hl_terms = &sess.view.shared.inspector.highlighted_terms;

            let mut items = Vec::with_capacity(range.len());
            for row_idx in range {
                if let Some(ev) = st.cached_logs.get(row_idx) {
                    let is_selected = target_id.is_some_and(|id| id == ev.id)
                        || selected_id.is_some_and(|id| id == ev.id);
                    let is_row_highlighted = sess.is_row_highlighted(&ev.id);
                    items.push(render_table_row(
                        row_idx,
                        ev,
                        &cols_rc,
                        h_scroll,
                        total_w,
                        is_selected,
                        is_row_highlighted,
                        is_raw_tab,
                        hl_terms,
                        &theme_copy,
                        &table_weak,
                    ));
                }
            }
            items
        })
        .track_scroll(&scroll_state.list_handle)
        .size_full();

        let active_resize_col = self
            .interaction
            .column_resize_drag
            .as_ref()
            .map(|d| d.col_name.clone())
            .or_else(|| self.hovered_resize_col.clone());

        let header_el = self.render_header(
            &visible_cols,
            &anim_offsets,
            header_drag.as_ref().map(|d| d.name.as_str()),
            h_scroll,
            drag_pointer_x,
            active_resize_col.as_deref(),
            &theme,
            cx,
        );

        let dividers_el = self.render_column_dividers(
            &visible_cols,
            h_scroll,
            active_resize_col.as_deref(),
            &theme,
            cx,
        );

        let v_sb_opt = self.render_vertical_scrollbar(
            v_geom,
            viewport_h,
            &scroll_state.vscrollbar_bounds,
            &theme,
            cx,
        );
        let has_v_sb = v_sb_opt.is_some();

        let body_bounds_cell = Rc::clone(&scroll_state.body_bounds);
        let vsb_bounds_cell = Rc::clone(&scroll_state.vscrollbar_bounds);
        // Child indices inside `body_wrap`:
        //   0 = virtualized `list`, 1 = full-height `column_dividers`, 2 = optional `v_sb`.
        let mut body_wrap = div()
            .on_children_prepainted(move |children_bounds, _window, _cx| {
                if let Some(first) = children_bounds.first().copied() {
                    body_bounds_cell.set(Some(first));
                }
                if has_v_sb {
                    vsb_bounds_cell.set(children_bounds.get(2).copied());
                } else {
                    vsb_bounds_cell.set(None);
                }
            })
            .id(SharedString::from(format!("log-table-body-{sid}-{tab:?}")))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(list)
            .child(dividers_el)
            .on_scroll(cx.listener(|_, ev: &ScrollEvent, _, cx| {
                cx.emit(LogTableEvent::ScrollWheel(ev.clone()));
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|_, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(LogTableEvent::MiddleDown(
                        f32::from(ev.position.x),
                        f32::from(ev.position.y),
                    ));
                }),
            );

        if let Some(v_sb) = v_sb_opt {
            body_wrap = body_wrap.child(v_sb);
        }

        if let Some((auto_state, direction)) = self.interaction.autoscroll {
            let effective_body_bounds = scroll_state.body_bounds.get().or_else(|| {
                let b = scroll_state.list_handle.0.borrow().base_handle.bounds();
                (f32::from(b.size.width) > 1.0 && f32::from(b.size.height) > 1.0).then_some(b)
            });
            let (local_x, local_y) = autoscroll_local_origin(
                auto_state.origin_x,
                auto_state.origin_y,
                effective_body_bounds,
            );
            body_wrap = body_wrap.child(render_autoscroll_anchor_with_direction(
                local_x, local_y, direction, &theme,
            ));
        }

        let h_sb_opt = self.render_horizontal_scrollbar(
            h_geom,
            viewport_w,
            &scroll_state.hscrollbar_bounds,
            &theme,
            cx,
        );
        let h_sb_idx = h_sb_opt.as_ref().map(|_| 2);

        let hsb_bounds_cell = Rc::clone(&scroll_state.hscrollbar_bounds);
        let mut root = div()
            .on_children_prepainted(move |children_bounds, _window, _cx| {
                hsb_bounds_cell.set(h_sb_idx.and_then(|idx| children_bounds.get(idx).copied()));
            })
            .id(SharedString::from(format!("log-table-root-{sid}")))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.surfaces.base)
            .child(header_el)
            .child(body_wrap);

        if let Some(h_sb) = h_sb_opt {
            root = root.child(h_sb);
        }

        if let Some(ref drag) = header_drag {
            if let Some(px_x) = drag_pointer_x {
                let w = visible_cols
                    .iter()
                    .find(|c| c.name == drag.name)
                    .map_or(drag.width, |c| clamp_column_width(&c.name, c.width));
                root = root.child(render_drag_ghost(
                    &drag.name,
                    w,
                    px_x,
                    drag_pointer_y,
                    &theme,
                ));
            }
        }

        root.into_any_element()
    }
}

/// Computes custom scrollbar thumb geometry clamped inside `[0, viewport_extent]` with
/// minimum thumb length `>= 24.0` (or `viewport_extent` if narrower).
pub fn compute_scrollbar_geometry(
    viewport_extent: f32,
    content_extent: f32,
    scroll_offset: f32,
) -> ScrollbarGeometry {
    if !viewport_extent.is_finite()
        || !content_extent.is_finite()
        || viewport_extent <= 0.0
        || content_extent <= viewport_extent + 0.5
    {
        return ScrollbarGeometry {
            thumb_offset: 0.0,
            thumb_size: 0.0,
            visible: false,
        };
    }

    let min_thumb = MIN_SCROLLBAR_THUMB_SIZE.min(viewport_extent);
    let raw_thumb = (viewport_extent / content_extent) * viewport_extent;
    let thumb_size = raw_thumb.clamp(min_thumb, viewport_extent);

    let max_scroll = (content_extent - viewport_extent).max(1.0);
    let clamped_scroll = if scroll_offset.is_finite() {
        scroll_offset.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let max_thumb_offset = (viewport_extent - thumb_size).max(0.0);
    let thumb_offset =
        ((clamped_scroll / max_scroll) * max_thumb_offset).clamp(0.0, max_thumb_offset);

    ScrollbarGeometry {
        thumb_offset,
        thumb_size,
        visible: true,
    }
}

/// Computes normalized scrollbar ratio in `0.0..=1.0` from a window-space pointer coordinate
/// and the scrollbar track's painted `(track_origin, track_extent)`.
#[inline]
pub fn compute_scrollbar_click_ratio(
    pointer_coord: f32,
    track_origin: f32,
    track_extent: f32,
) -> f32 {
    if !pointer_coord.is_finite()
        || !track_origin.is_finite()
        || !track_extent.is_finite()
        || track_extent <= 0.0
    {
        return 0.0;
    }
    ((pointer_coord - track_origin) / track_extent).clamp(0.0, 1.0)
}

/// Converts window-space autoscroll anchor coordinates into `body_wrap`-local coordinates by
/// subtracting the painted `body_bounds.origin`.
#[inline]
pub fn autoscroll_local_origin(
    origin_x: f32,
    origin_y: f32,
    body_bounds: Option<Bounds<Pixels>>,
) -> (f32, f32) {
    let ox = if origin_x.is_finite() { origin_x } else { 0.0 };
    let oy = if origin_y.is_finite() { origin_y } else { 0.0 };
    match body_bounds {
        Some(bounds) => (
            ox - f32::from(bounds.origin.x),
            oy - f32::from(bounds.origin.y),
        ),
        None => (ox, oy),
    }
}

/// Returns `true` when scrolling near the top of a paused stream should fetch older log pages.
pub fn should_trigger_reverse_pagination(
    first_visible_row: Option<usize>,
    summary: StreamSummary,
) -> bool {
    if summary.is_live
        || summary.reached_oldest
        || summary.is_loading_older
        || summary.had_forced_scroll
    {
        return false;
    }
    first_visible_row.is_some_and(|row| row <= 2)
}

impl LogTableView {
    fn render_vertical_scrollbar(
        &self,
        geom: ScrollbarGeometry,
        viewport_height: f32,
        vscrollbar_bounds: &Rc<Cell<Option<Bounds<Pixels>>>>,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !geom.visible {
            return None;
        }
        let bounds_cell = Rc::clone(vscrollbar_bounds);
        let fallback_vh = viewport_height.max(1.0);
        let track = div()
            .id("table-vertical-scrollbar")
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(SCROLLBAR_THICKNESS + 2.0))
            .bg(theme.surfaces.crust.opacity(0.45))
            .child(
                div()
                    .absolute()
                    .top(px(geom.thumb_offset))
                    .left(px(1.0))
                    .w(px(SCROLLBAR_THICKNESS))
                    .h(px(geom.thumb_size))
                    .rounded(px(SCROLLBAR_THICKNESS * 0.5))
                    .bg(theme.surfaces.surface1.opacity(0.75))
                    .hover(|s| s.bg(theme.surfaces.surface1)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let (origin_y, height) = match bounds_cell.get() {
                        Some(b) if f32::from(b.size.height) > 1.0 => {
                            (f32::from(b.origin.y), f32::from(b.size.height))
                        }
                        _ => (0.0, fallback_vh),
                    };
                    let ratio = compute_scrollbar_click_ratio(
                        f32::from(event.position.y),
                        origin_y,
                        height,
                    );
                    cx.emit(LogTableEvent::BeginVScrollbarDrag(ratio));
                }),
            );

        Some(track.into_any_element())
    }

    fn render_horizontal_scrollbar(
        &self,
        geom: ScrollbarGeometry,
        viewport_width: f32,
        hscrollbar_bounds: &Rc<Cell<Option<Bounds<Pixels>>>>,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !geom.visible {
            return None;
        }
        let bounds_cell = Rc::clone(hscrollbar_bounds);
        let fallback_vw = viewport_width.max(1.0);
        let track = div()
            .id("table-horizontal-scrollbar")
            .w_full()
            .h(px(SCROLLBAR_THICKNESS + 2.0))
            .flex_shrink_0()
            .relative()
            .bg(theme.surfaces.crust.opacity(0.55))
            .border_t_1()
            .border_color(theme.borders.border_subtle)
            .child(
                div()
                    .absolute()
                    .left(px(geom.thumb_offset))
                    .top(px(1.0))
                    .h(px(SCROLLBAR_THICKNESS))
                    .w(px(geom.thumb_size))
                    .rounded(px(SCROLLBAR_THICKNESS * 0.5))
                    .bg(theme.surfaces.surface1.opacity(0.75))
                    .hover(|s| s.bg(theme.surfaces.surface1)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let (origin_x, width) = match bounds_cell.get() {
                        Some(b) if f32::from(b.size.width) > 1.0 => {
                            (f32::from(b.origin.x), f32::from(b.size.width))
                        }
                        _ => (0.0, fallback_vw),
                    };
                    let ratio =
                        compute_scrollbar_click_ratio(f32::from(event.position.x), origin_x, width);
                    cx.emit(LogTableEvent::BeginHScrollbarDrag(ratio));
                }),
            );

        Some(track.into_any_element())
    }
}

#[allow(clippy::too_many_arguments)]
fn render_table_row(
    row_index: usize,
    event: &LogEvent,
    visible_cols: &[ColumnItem],
    h_scroll_offset: f32,
    total_w: f32,
    is_selected: bool,
    is_row_highlighted: bool,
    is_raw_tab: bool,
    highlighted_terms: &std::collections::HashSet<String>,
    theme: &GpuiTheme,
    table_weak: &WeakEntity<LogTableView>,
) -> AnyElement {
    let row_color = theme.log_color(event.color);
    let base_bg = if is_row_highlighted {
        theme.log.row_highlight
    } else if is_selected {
        theme.log.row_selected
    } else {
        theme.surfaces.base
    };
    let hover_bg = if is_row_highlighted {
        theme.log.row_highlight_hover
    } else {
        theme.log.row_hover
    };

    let row_weak = table_weak.clone();
    let event_id = event.id;
    let mut row = div()
        .id(SharedString::from(format!("table-row-{row_index}")))
        .relative()
        .left(px(-h_scroll_offset))
        .w(px(total_w))
        .min_w_full()
        .h(ui_rem(TABLE_ROW_HEIGHT))
        .flex()
        .items_center()
        .bg(base_bg)
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            let _ = row_weak.update(cx, |_, cx| {
                cx.emit(LogTableEvent::RowClick {
                    row_index,
                    event_id,
                });
            });
        });

    let cell_state = CellRenderState {
        is_selected,
        is_row_highlighted,
    };

    for (col_idx, col) in visible_cols.iter().enumerate() {
        let w = clamp_column_width(&col.name, col.width);
        let rendered_cell = render_cell(
            event,
            &col.name,
            row_color,
            highlighted_terms,
            cell_state,
            w,
            theme,
        );

        let cell_weak = table_weak.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!(
                    "table-cell-{row_index}-{col_idx}"
                )))
                .w(px(w))
                .h(ui_rem(TABLE_ROW_HEIGHT))
                .flex_shrink_0()
                .on_mouse_down(MouseButton::Right, move |mouse_ev, _, cx| {
                    cx.stop_propagation();
                    let _ = cell_weak.update(cx, |_, cx| {
                        cx.emit(LogTableEvent::CellRightClick {
                            row_index,
                            event_id,
                            col_idx,
                            is_row_highlighted,
                            is_raw_tab,
                            anchor_x: f32::from(mouse_ev.position.x),
                            anchor_y: f32::from(mouse_ev.position.y),
                        });
                    });
                })
                .child(rendered_cell),
        );
    }

    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_geometry_clamps_extremes_and_enforces_min_thumb() {
        let g_small = compute_scrollbar_geometry(500.0, 200.0, 0.0);
        assert!(!g_small.visible);

        let g_huge = compute_scrollbar_geometry(400.0, 1_000_000.0, 999_999.0);
        assert!(g_huge.visible);
        assert!(g_huge.thumb_size >= MIN_SCROLLBAR_THUMB_SIZE);
        assert!(g_huge.thumb_offset + g_huge.thumb_size <= 400.01);

        let g_neg = compute_scrollbar_geometry(400.0, 2000.0, -50.0);
        assert!(g_neg.visible);
        assert_eq!(g_neg.thumb_offset, 0.0);
    }

    #[test]
    fn scrollbar_click_ratio_and_autoscroll_local_origin_account_for_origin_offset() {
        // Track starts at y = 84.0 (32px header + 26px tabbar + 26px column header), height = 400.0
        assert_eq!(compute_scrollbar_click_ratio(84.0, 84.0, 400.0), 0.0);
        assert_eq!(compute_scrollbar_click_ratio(40.0, 84.0, 400.0), 0.0);
        assert!((compute_scrollbar_click_ratio(284.0, 84.0, 400.0) - 0.5).abs() < 1e-5);
        assert_eq!(compute_scrollbar_click_ratio(484.0, 84.0, 400.0), 1.0);
        assert_eq!(compute_scrollbar_click_ratio(600.0, 84.0, 400.0), 1.0);
        assert_eq!(compute_scrollbar_click_ratio(f32::NAN, 84.0, 400.0), 0.0);

        let body_bounds = Bounds {
            origin: gpui::point(px(12.0), px(84.0)),
            size: gpui::size(px(788.0), px(400.0)),
        };
        assert_eq!(
            autoscroll_local_origin(212.0, 284.0, Some(body_bounds)),
            (200.0, 200.0)
        );
        assert_eq!(autoscroll_local_origin(212.0, 284.0, None), (212.0, 284.0));
    }

    #[test]
    fn reverse_pagination_trigger_respects_all_guards() {
        let base = StreamSummary {
            is_live: false,
            reached_oldest: false,
            is_loading_older: false,
            had_forced_scroll: false,
        };
        assert!(should_trigger_reverse_pagination(Some(0), base));
        assert!(should_trigger_reverse_pagination(Some(2), base));
        assert!(!should_trigger_reverse_pagination(Some(3), base));
        assert!(!should_trigger_reverse_pagination(None, base));
        assert!(!should_trigger_reverse_pagination(
            Some(0),
            StreamSummary {
                is_loading_older: true,
                ..base
            }
        ));
        assert!(!should_trigger_reverse_pagination(
            Some(0),
            StreamSummary {
                had_forced_scroll: true,
                ..base
            }
        ));
    }
}
