//! Pure GPUI Virtualized Log Table built on `gpui::uniform_list` (Stage 3).

pub mod autoscroll;
pub mod cell;
pub mod context_menu;
pub mod header;

use crate::components::ui::{AppButton, ButtonVariant, IconButton};
use crate::theme::{ui_rem, GpuiTheme};
use crate::views::detail::{DETAIL_MAX_WIDTH, DETAIL_MIN_WIDTH};
use crate::GpuiShellRoot;
use autoscroll::{render_autoscroll_anchor_with_direction, AutoScrollDirection, AutoScrollState};
use cell::{extract_cell_content, render_cell, CellRenderState};
use gpui::{
    div, px, uniform_list, AnyElement, App, Bounds, Context, Empty, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    ScrollEvent, ScrollStrategy, SharedString, Styled, UniformListScrollHandle, WeakEntity, Window,
};
use header::{
    clamp_column_width, render_column_dividers, render_drag_ghost, render_table_header_interactive,
    resolve_effective_columns, total_visible_columns_width, TableHeaderCallbacks,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use uwu_core_schema::LogEvent;
use uwu_icons::IconName;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::session::{GuiSession, StreamSummary};
use uwu_ui_core::state::{ActiveTab, ColumnItem, ScrollAlign};

pub const TABLE_ROW_HEIGHT: f32 = 24.0;
pub const MIN_SCROLLBAR_THUMB_SIZE: f32 = 24.0;
pub const SCROLLBAR_THICKNESS: f32 = 8.0;
pub const TABLE_TAB_BAR_HEIGHT: f32 = 26.0;

/// Maximum rows cloned into a stateless [`render_log_table`] snapshot so 100k+ row calls stay O(1).
const STATELESS_SNAPSHOT_HEAD_LIMIT: usize = 256;
const STATELESS_SNAPSHOT_TAIL_LIMIT: usize = 64;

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

/// Callback invoked when a table control emits an [`AppAction`].
pub type TableActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user clicks a log table row.
pub type TableRowClickCallback = Rc<dyn Fn(LogEvent, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user right-clicks a table cell to open its context menu.
pub type TableCellContextMenuCallback =
    Rc<dyn Fn(OpenCellContextMenu, &mut Window, &mut App) + 'static>;
/// Callback invoked on table scroll wheel events.
pub type TableScrollWheelCallback = Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App) + 'static>;
/// Callback invoked when middle mouse button is pressed on the table body.
pub type TableMiddleDownCallback = Rc<dyn Fn(f32, f32, &mut Window, &mut App) + 'static>;
/// Callback invoked when a custom scrollbar track is clicked (`normalized_ratio` in `0.0..=1.0`).
pub type TableScrollbarJumpCallback = Rc<dyn Fn(f32, &mut Window, &mut App) + 'static>;

/// Interactive callbacks wired from [`GpuiShellRoot`] into [`render_log_table_live`].
#[derive(Default, Clone)]
pub struct TableCallbacks {
    pub on_action: Option<TableActionCallback>,
    pub on_row_click: Option<TableRowClickCallback>,
    pub on_cell_context_menu: Option<TableCellContextMenuCallback>,
    pub on_scroll_wheel: Option<TableScrollWheelCallback>,
    pub on_middle_down: Option<TableMiddleDownCallback>,
    pub on_vscrollbar_jump: Option<TableScrollbarJumpCallback>,
    pub on_hscrollbar_jump: Option<TableScrollbarJumpCallback>,
    pub header: TableHeaderCallbacks,
}

/// Events emitted by [`LogTableView`] to [`GpuiShellRoot`].
#[derive(Debug, Clone)]
pub enum LogTableEvent {
    Action(AppAction),
    RowClick(LogEvent),
    OpenCellContextMenu(OpenCellContextMenu),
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
}

/// Independent GPUI Entity for the Virtualized Log Table.
pub struct LogTableView {
    shell: WeakEntity<GpuiShellRoot>,
    focus_handle: FocusHandle,
    hovered_resize_col: Option<String>,
}

impl LogTableView {
    pub fn new(shell: WeakEntity<GpuiShellRoot>, cx: &mut Context<Self>) -> Self {
        Self {
            shell,
            focus_handle: cx.focus_handle(),
            hovered_resize_col: None,
        }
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
        let shell = shell_entity.read(cx);
        let Some(session) = shell.active_session() else {
            return Empty.into_any_element();
        };
        let sid = session.session.id;
        let Some(session_scroll) = shell.table_scroll_state(sid) else {
            return Empty.into_any_element();
        };
        let tab = session.view.active_tab;
        let vp = window.viewport_size();
        let vw = f32::from(vp.width);
        let vh = f32::from(vp.height);
        let table_w = if session.view.shared.inspector.selected_log.is_some() {
            let detail_w = (vw * session.view.shared.inspector.width_ratio)
                .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
            (vw - detail_w).max(240.0)
        } else {
            vw
        };

        let weak_act = cx.entity().downgrade();
        let weak_row = cx.entity().downgrade();
        let weak_ctx = cx.entity().downgrade();
        let weak_wheel = cx.entity().downgrade();
        let weak_middle = cx.entity().downgrade();
        let weak_vsb = cx.entity().downgrade();
        let weak_hsb = cx.entity().downgrade();
        let weak_hdr_drag = cx.entity().downgrade();
        let weak_hdr_resize = cx.entity().downgrade();
        let weak_hdr_resize_hover = cx.entity().downgrade();

        let callbacks = TableCallbacks {
            on_action: Some(Rc::new(move |action, _window, cx| {
                let _ = weak_act.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::Action(action));
                });
            })),
            on_row_click: Some(Rc::new(move |event, _window, cx| {
                let _ = weak_row.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::RowClick(event));
                });
            })),
            on_cell_context_menu: Some(Rc::new(move |menu, _window, cx| {
                let _ = weak_ctx.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::OpenCellContextMenu(menu));
                });
            })),
            on_scroll_wheel: Some(Rc::new(move |ev, _window, cx| {
                let ev_cloned = ev.clone();
                let _ = weak_wheel.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::ScrollWheel(ev_cloned));
                });
            })),
            on_middle_down: Some(Rc::new(move |ox, oy, _window, cx| {
                let _ = weak_middle.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::MiddleDown(ox, oy));
                });
            })),
            on_vscrollbar_jump: Some(Rc::new(move |ratio, _window, cx| {
                let _ = weak_vsb.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::BeginVScrollbarDrag(ratio));
                });
            })),
            on_hscrollbar_jump: Some(Rc::new(move |ratio, _window, cx| {
                let _ = weak_hsb.update(cx, |_, cx| {
                    cx.emit(LogTableEvent::BeginHScrollbarDrag(ratio));
                });
            })),
            header: TableHeaderCallbacks {
                on_drag_start: Some(Rc::new(move |name, width, px_x, px_y, _window, cx| {
                    let _ = weak_hdr_drag.update(cx, |_, cx| {
                        cx.emit(LogTableEvent::BeginHeaderDrag {
                            col_name: name,
                            width,
                            pointer_x: px_x,
                            pointer_y: px_y,
                        });
                    });
                })),
                on_resize_start: Some(Rc::new(move |name, start_w, px_x, _window, cx| {
                    let _ = weak_hdr_resize.update(cx, |_, cx| {
                        cx.emit(LogTableEvent::BeginColumnResize {
                            col_name: name,
                            start_width: start_w,
                            pointer_x: px_x,
                        });
                    });
                })),
                on_resize_hover: Some(Rc::new(move |name, is_hovered, _window, cx| {
                    let _ = weak_hdr_resize_hover.update(cx, |view, cx| {
                        let changed = if is_hovered {
                            if view.hovered_resize_col.as_deref() != Some(name.as_str()) {
                                view.hovered_resize_col = Some(name);
                                true
                            } else {
                                false
                            }
                        } else if view.hovered_resize_col.as_deref() == Some(name.as_str()) {
                            view.hovered_resize_col = None;
                            true
                        } else {
                            false
                        };
                        if changed {
                            cx.notify();
                        }
                    });
                })),
            },
        };

        let active_resize_col = shell
            .active_column_resize_col()
            .or(self.hovered_resize_col.as_deref());

        render_log_table_live(
            self.shell.clone(),
            sid,
            session,
            tab,
            session_scroll.tab(tab),
            Some((table_w, vh)),
            shell.header_drag_pointer_x(),
            shell.header_drag_pointer_y(),
            active_resize_col,
            shell.autoscroll_state(),
            shell.theme(),
            callbacks,
        )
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

fn render_stream_tab_bar(
    session: &GuiSession,
    tab: ActiveTab,
    theme: &GpuiTheme,
    on_action: Option<&TableActionCallback>,
) -> Option<AnyElement> {
    // Filtered / Raw stream switching lives in the top Header bar (matching egui).
    // Only show a slim contextual action strip when inspecting the Raw Stream snapshot.
    if tab != ActiveTab::Unfiltered {
        return None;
    }

    let mut bar = div()
        .id("table-stream-tab-bar")
        .w_full()
        .h(px(TABLE_TAB_BAR_HEIGHT))
        .flex_shrink_0()
        .px(px(10.0))
        .bg(theme.surfaces.crust)
        .border_b_1()
        .border_color(theme.borders.border_subtle)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0));

    let left_label = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(ui_rem(12.0))
        .text_color(theme.text.muted)
        .child("Viewing Raw Stream context");

    let mut right_actions = div().flex().items_center().gap(px(4.0));
    let mut refresh_btn = AppButton::new("table-raw-refresh-btn")
        .label("Refresh")
        .icon(IconName::Restart)
        .small()
        .variant(ButtonVariant::Ghost);
    if let Some(cb) = on_action {
        let cb = Rc::clone(cb);
        refresh_btn = refresh_btn.on_click(move |_, window, cx| {
            cb(AppAction::RefreshUnfilteredSnapshot, window, cx);
        });
    }
    right_actions = right_actions.child(refresh_btn.render(theme));

    let mut focus_main_btn = AppButton::new("table-raw-focus-main-btn")
        .label("Clear Filter & Focus")
        .small()
        .variant(ButtonVariant::Default);
    if let Some(cb) = on_action {
        let cb = Rc::clone(cb);
        focus_main_btn = focus_main_btn.on_click(move |_, window, cx| {
            cb(AppAction::FocusInMainAndClearFilter, window, cx);
        });
    }
    right_actions = right_actions.child(focus_main_btn.render(theme));

    if session.view.has_raw_tab() {
        let mut close_raw = IconButton::new("table-tab-close-raw", IconName::Close)
            .size(18.0)
            .variant(ButtonVariant::Ghost);
        if let Some(cb) = on_action {
            let cb = Rc::clone(cb);
            close_raw = close_raw.on_click(move |_, window, cx| {
                cb(AppAction::CloseUnfilteredStream, window, cx);
            });
        }
        right_actions = right_actions.child(close_raw.render(theme));
    }

    bar = bar.child(left_label).child(right_actions);
    Some(bar.into_any_element())
}

fn render_vertical_scrollbar(
    geom: ScrollbarGeometry,
    viewport_height: f32,
    vscrollbar_bounds: &Rc<Cell<Option<Bounds<Pixels>>>>,
    theme: &GpuiTheme,
    on_jump: Option<TableScrollbarJumpCallback>,
) -> Option<AnyElement> {
    if !geom.visible {
        return None;
    }
    let mut track = div()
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
                .rounded(px(4.0))
                .bg(theme.surfaces.surface1.opacity(0.85)),
        );

    if let Some(cb) = on_jump {
        let bounds_cell = Rc::clone(vscrollbar_bounds);
        let fallback_vh = viewport_height.max(1.0);
        track = track.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            let (origin_y, height) = match bounds_cell.get() {
                Some(b) if f32::from(b.size.height) > 1.0 => {
                    (f32::from(b.origin.y), f32::from(b.size.height))
                }
                _ => (0.0, fallback_vh),
            };
            let ratio =
                compute_scrollbar_click_ratio(f32::from(event.position.y), origin_y, height);
            cb(ratio, window, cx);
        });
    }

    Some(track.into_any_element())
}

fn render_horizontal_scrollbar(
    geom: ScrollbarGeometry,
    viewport_width: f32,
    hscrollbar_bounds: &Rc<Cell<Option<Bounds<Pixels>>>>,
    theme: &GpuiTheme,
    on_jump: Option<TableScrollbarJumpCallback>,
) -> Option<AnyElement> {
    if !geom.visible {
        return None;
    }
    let mut track = div()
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
                .rounded(px(4.0))
                .bg(theme.surfaces.surface1.opacity(0.85)),
        );

    if let Some(cb) = on_jump {
        let bounds_cell = Rc::clone(hscrollbar_bounds);
        let fallback_vw = viewport_width.max(1.0);
        track = track.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            let (origin_x, width) = match bounds_cell.get() {
                Some(b) if f32::from(b.size.width) > 1.0 => {
                    (f32::from(b.origin.x), f32::from(b.size.width))
                }
                _ => (0.0, fallback_vw),
            };
            let ratio = compute_scrollbar_click_ratio(f32::from(event.position.x), origin_x, width);
            cb(ratio, window, cx);
        });
    }

    Some(track.into_any_element())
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
    on_row_click: Option<&TableRowClickCallback>,
    on_cell_context_menu: Option<&TableCellContextMenuCallback>,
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
        .hover(move |s| s.bg(hover_bg));

    if let Some(cb) = on_row_click {
        let cb = Rc::clone(cb);
        let ev_clone = event.clone();
        row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cb(ev_clone.clone(), window, cx);
        });
    }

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

        if let Some(ctx_cb) = on_cell_context_menu {
            let ctx_cb = Rc::clone(ctx_cb);
            let (_, raw_val) = extract_cell_content(event, &col.name);
            let col_name = col.name.clone();
            let raw_owned = raw_val.into_owned();
            let event_id = event.id;
            row = row.child(
                div()
                    .id(SharedString::from(format!(
                        "table-cell-{row_index}-{col_idx}"
                    )))
                    .w(px(w))
                    .h(ui_rem(TABLE_ROW_HEIGHT))
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Right, move |mouse_ev, window, cx| {
                        cx.stop_propagation();
                        ctx_cb(
                            OpenCellContextMenu {
                                event_id,
                                col_name: col_name.clone(),
                                raw_cell_val: raw_owned.clone(),
                                is_row_highlighted,
                                is_raw_tab,
                                anchor_x: f32::from(mouse_ev.position.x),
                                anchor_y: f32::from(mouse_ev.position.y),
                            },
                            window,
                            cx,
                        );
                    })
                    .child(rendered_cell),
            );
        } else {
            row = row.child(rendered_cell);
        }
    }

    row.into_any_element()
}

/// Stateless pure GPUI Virtualized Log Table renderer backed by [`gpui::uniform_list`].
///
/// Captures only a bounded O(1) snapshot slice for stateless preview/testing so even 100k+ row
/// sessions materialize in sub-millisecond time without eagerly iterating every row.
pub fn render_log_table(session: &GuiSession, tab: ActiveTab, theme: &GpuiTheme) -> AnyElement {
    let visible_cols: Vec<ColumnItem> = session
        .view
        .shared
        .columns
        .columns
        .iter()
        .filter(|c| c.visible)
        .cloned()
        .collect();

    if visible_cols.is_empty() {
        return div().size_full().bg(theme.surfaces.base).into_any_element();
    }

    let stream = session.view.stream(tab);
    let logs = &stream.cached_logs;
    let row_count = logs.len();
    let sample_ts = logs.first().map(|e| e.timestamp.as_str());
    let visible_cols = resolve_effective_columns(&visible_cols, sample_ts, 1280.0);
    let tab_state = session.view.tab_or_main(tab);
    let h_scroll = tab_state.hscroll_offset.max(0.0);
    let total_w = total_visible_columns_width(&visible_cols);
    let target_id = tab_state.target_id();
    let selected_id = stream.selected_log.as_ref().map(|l| l.id);
    let is_raw_tab = tab == ActiveTab::Unfiltered;

    // Build an O(1) bounded row snapshot (never clone 100k rows eagerly).
    let mut snapshot_rows: HashMap<usize, LogEvent> = HashMap::new();
    if row_count <= STATELESS_SNAPSHOT_HEAD_LIMIT + STATELESS_SNAPSHOT_TAIL_LIMIT {
        for (i, ev) in logs.iter().enumerate() {
            snapshot_rows.insert(i, ev.clone());
        }
    } else {
        let anchor = stream.first_visible_row.unwrap_or(0).min(row_count - 1);
        let head_end = (anchor + STATELESS_SNAPSHOT_HEAD_LIMIT).min(row_count);
        for (i, ev) in logs[anchor..head_end].iter().enumerate() {
            snapshot_rows.insert(anchor + i, ev.clone());
        }
        let tail_start = row_count.saturating_sub(STATELESS_SNAPSHOT_TAIL_LIMIT);
        for (i, ev) in logs[tail_start..].iter().enumerate() {
            snapshot_rows
                .entry(tail_start + i)
                .or_insert_with(|| ev.clone());
        }
    }

    let snapshot_rc = Rc::new(snapshot_rows);
    let cols_rc = Rc::new(visible_cols.clone());
    let terms_rc = Rc::new(session.view.shared.inspector.highlighted_terms.clone());
    let hl_rows_rc = Rc::new(session.view.shared.inspector.highlighted_row_ids.clone());
    let theme_copy = theme.clone();

    let list_id = SharedString::from(format!(
        "log-table-static-{}-{:?}-{}",
        session.session.id, tab, session.view.shared.columns.layout_version
    ));

    let list = uniform_list(list_id, row_count, move |range, _window, _cx| {
        let mut items = Vec::with_capacity(range.len());
        for row_idx in range {
            if let Some(ev) = snapshot_rc.get(&row_idx) {
                let is_selected = target_id.is_some_and(|id| id == ev.id)
                    || selected_id.is_some_and(|id| id == ev.id);
                let is_row_highlighted = hl_rows_rc.contains(&ev.id);
                items.push(render_table_row(
                    row_idx,
                    ev,
                    &cols_rc,
                    h_scroll,
                    total_w,
                    is_selected,
                    is_row_highlighted,
                    is_raw_tab,
                    &terms_rc,
                    &theme_copy,
                    None,
                    None,
                ));
            } else {
                items.push(
                    div()
                        .w(px(total_w))
                        .h(ui_rem(TABLE_ROW_HEIGHT))
                        .bg(theme_copy.surfaces.base)
                        .into_any_element(),
                );
            }
        }
        items
    })
    .size_full();

    let header_el = render_table_header_interactive(
        &visible_cols,
        &session.view.shared.columns,
        h_scroll,
        None,
        None,
        theme,
        TableHeaderCallbacks::default(),
    );

    let mut root = div()
        .id("log-table-container")
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(theme.surfaces.base);

    if let Some(tab_bar) = render_stream_tab_bar(session, tab, theme, None) {
        root = root.child(tab_bar);
    }

    root = root.child(header_el).child(
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(list)
            .child(render_column_dividers(
                &visible_cols,
                h_scroll,
                None,
                theme,
                None,
                None,
            )),
    );

    root.into_any_element()
}

/// Live interactive Pure GPUI Virtualized Log Table backed by [`gpui::uniform_list`] and
/// zero-clone entity lookup in `O(visible)` time for 100k+ log streams.
#[allow(clippy::too_many_arguments)]
pub fn render_log_table_live(
    shell_entity: WeakEntity<GpuiShellRoot>,
    session_id: uuid::Uuid,
    session: &GuiSession,
    tab: ActiveTab,
    scroll_state: &TabScrollState,
    viewport_size: Option<(f32, f32)>,
    drag_pointer_x: Option<f32>,
    drag_pointer_y: Option<f32>,
    active_resize_col: Option<&str>,
    autoscroll: Option<(AutoScrollState, AutoScrollDirection)>,
    theme: &GpuiTheme,
    callbacks: TableCallbacks,
) -> AnyElement {
    let visible_cols: Vec<ColumnItem> = session
        .view
        .shared
        .columns
        .columns
        .iter()
        .filter(|c| c.visible)
        .cloned()
        .collect();

    if visible_cols.is_empty() {
        return div().size_full().bg(theme.surfaces.base).into_any_element();
    }

    let stream = session.view.stream(tab);
    let row_count = stream.cached_logs.len();
    let (fallback_vw, fallback_vh) = viewport_size.unwrap_or((1024.0, 600.0));
    let viewport_w = viewport_size
        .map(|(vw, _)| vw)
        .unwrap_or_else(|| scroll_state.viewport_width_px(fallback_vw));
    let viewport_h = scroll_state.viewport_height_px((fallback_vh - 96.0).max(100.0));
    let sample_ts = stream.cached_logs.first().map(|e| e.timestamp.as_str());
    let visible_cols = resolve_effective_columns(&visible_cols, sample_ts, viewport_w);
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
    let row_click_cb = callbacks.on_row_click.clone();
    let ctx_menu_cb = callbacks.on_cell_context_menu.clone();

    let list_id = SharedString::from(format!(
        "log-table-live-{session_id}-{tab:?}-{}",
        session.view.shared.columns.layout_version
    ));

    let list = uniform_list(list_id, row_count, move |range, _window, cx| {
        visible_range_cell.set(Some((range.start, range.end)));
        pending_scroll_top_cell.set(None);
        let Some(entity) = shell_entity.upgrade() else {
            return Vec::new();
        };
        let shell = entity.read(cx);
        let Some(sess) = shell.sessions().iter().find(|s| s.session.id == session_id) else {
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
                    row_click_cb.as_ref(),
                    ctx_menu_cb.as_ref(),
                ));
            }
        }
        items
    })
    .track_scroll(&scroll_state.list_handle)
    .size_full();

    let divider_resize_start = callbacks.header.on_resize_start.clone();
    let divider_resize_hover = callbacks.header.on_resize_hover.clone();
    let header_el = render_table_header_interactive(
        &visible_cols,
        &session.view.shared.columns,
        h_scroll,
        drag_pointer_x,
        active_resize_col,
        theme,
        callbacks.header,
    );

    let v_sb_opt = render_vertical_scrollbar(
        v_geom,
        viewport_h,
        &scroll_state.vscrollbar_bounds,
        theme,
        callbacks.on_vscrollbar_jump,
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
        .id(SharedString::from(format!(
            "log-table-body-{session_id}-{tab:?}"
        )))
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(list)
        .child(render_column_dividers(
            &visible_cols,
            h_scroll,
            active_resize_col,
            theme,
            divider_resize_start,
            divider_resize_hover,
        ));

    if let Some(scroll_cb) = callbacks.on_scroll_wheel {
        body_wrap = body_wrap.on_scroll(move |ev, window, cx| {
            scroll_cb(ev, window, cx);
        });
    }

    if let Some(middle_cb) = callbacks.on_middle_down {
        body_wrap = body_wrap.on_mouse_down(MouseButton::Middle, move |ev, window, cx| {
            cx.stop_propagation();
            middle_cb(
                f32::from(ev.position.x),
                f32::from(ev.position.y),
                window,
                cx,
            );
        });
    }

    if let Some(v_sb) = v_sb_opt {
        body_wrap = body_wrap.child(v_sb);
    }

    if let Some((auto_state, direction)) = autoscroll {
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
            local_x, local_y, direction, theme,
        ));
    }

    let tab_bar_opt = render_stream_tab_bar(session, tab, theme, callbacks.on_action.as_ref());
    let h_sb_opt = render_horizontal_scrollbar(
        h_geom,
        viewport_w,
        &scroll_state.hscrollbar_bounds,
        theme,
        callbacks.on_hscrollbar_jump,
    );
    let h_sb_idx = h_sb_opt
        .as_ref()
        .map(|_| usize::from(tab_bar_opt.is_some()) + 2);

    let hsb_bounds_cell = Rc::clone(&scroll_state.hscrollbar_bounds);
    let mut root = div()
        .on_children_prepainted(move |children_bounds, _window, _cx| {
            hsb_bounds_cell.set(h_sb_idx.and_then(|idx| children_bounds.get(idx).copied()));
        })
        .id(SharedString::from(format!("log-table-root-{session_id}")))
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(theme.surfaces.base);

    if let Some(tab_bar) = tab_bar_opt {
        root = root.child(tab_bar);
    }

    root = root.child(header_el).child(body_wrap);

    if let Some(h_sb) = h_sb_opt {
        root = root.child(h_sb);
    }

    if let Some(ref drag) = session.view.shared.columns.header_drag {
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
                theme,
            ));
        }
    }

    root.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use std::time::Instant;
    use uwu_core_schema::{LogColor, LogFields};
    use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::theme::presets;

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

    #[test]
    fn stateless_100k_ansi_render_stays_virtualized_and_sub_frame() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: "echo".to_string(),
            file_path: String::new(),
            working_dir: "/tmp".to_string(),
            capacity: 100_000,
            display_limit: 50_000,
        };
        let ws = WorkspaceSession::new("Perf".to_string(), WorkspaceLocation::local("/tmp"), cfg);
        let mut session = GuiSession::new(ws);
        let payload = format!("\x1b[33mWARN\x1b[0m {}", "chunk_".repeat(32));
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=100_000)
            .map(|id| LogEvent {
                id,
                timestamp: "2026-12-11 12:00:00".to_string(),
                timestamp_secs: Some(1_765_454_400.0),
                message: payload.clone(),
                color: LogColor::Yellow,
                fields: LogFields::default(),
            })
            .collect();

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let start = Instant::now();
        let _el = render_log_table(&session, ActiveTab::Filtered, &theme);
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(
            elapsed_ms < 50.0,
            "100k virtualized render_log_table took {elapsed_ms:.2}ms (must stay virtualized O(1))"
        );
    }
}
