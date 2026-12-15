//! Pointer drag, column resize/reorder, scrollbar, autoscroll, and context menu state.

use super::*;

impl GpuiShellRoot {
    pub(super) fn clear_context_menus(&mut self) {
        self.cell_context_menu = None;
        self.field_context_menu = None;
    }

    pub fn open_field_context_menu(&self) -> Option<&OpenFieldContextMenu> {
        self.field_context_menu.as_ref()
    }

    pub fn open_field_context_menu_at(
        &mut self,
        menu: OpenFieldContextMenu,
        cx: &mut Context<Self>,
    ) {
        self.cell_context_menu = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        self.field_context_menu = Some(menu);
        cx.notify();
    }

    pub fn close_field_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.field_context_menu.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn begin_detail_resize(&mut self, pointer_x: f32, cx: &mut Context<Self>) {
        let start_w = self
            .active_session()
            .map(|s| {
                (self.last_viewport_width * s.view.shared.inspector.width_ratio)
                    .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH)
            })
            .unwrap_or(380.0);
        self.detail_resize_drag = Some((pointer_x, start_w));
        cx.notify();
    }

    #[inline]
    pub fn table_scroll_state(&self, session_id: uuid::Uuid) -> Option<&TableSessionScrollState> {
        self.table_scrolls.get(&session_id)
    }

    #[inline]
    pub fn is_autoscroll_active(&self) -> bool {
        self.autoscroll.is_some()
    }

    /// Cancels any active middle-mouse autoscroll session and returns `true` if one was active.
    pub fn cancel_autoscroll(&mut self, cx: &mut Context<Self>) -> bool {
        if self.autoscroll.take().is_some() {
            self.autoscroll_pointer = None;
            self.autoscroll_stepped_on_move = false;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Returns `true` when a blocking modal overlay is currently open and must occlude
    /// table scroll-wheel input. Floating popovers (ProjectPicker, Autocomplete, History,
    /// MainMenu, SourceSwitcher, context menus) only occlude scroll inside their own panel
    /// bounds so users can scroll the table while hovering outside the popover.
    pub(super) fn has_blocking_scroll_overlay(&self) -> bool {
        self.is_blocking_modal_open()
    }

    /// Centrally evaluates [`should_trigger_reverse_pagination`] after any scroll or navigation
    /// update and dispatches [`AppAction::LoadOlderLogs`] while guarding against double-fires.
    pub(super) fn maybe_trigger_reverse_pagination(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((sid, tab, row_count, summary)) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                s.stream_summary(tab),
            )
        }) else {
            return false;
        };
        if row_count == 0 {
            return false;
        }
        let first_visible = self
            .table_scrolls
            .get(&sid)
            .and_then(|s| s.tab(tab).first_visible_row(row_count))
            .or_else(|| {
                self.active_session()
                    .and_then(|s| s.view.stream(tab).first_visible_row)
            });
        if should_trigger_reverse_pagination(first_visible, summary) {
            self.dispatch_action(AppAction::LoadOlderLogs(1000), cx)
        } else {
            false
        }
    }

    #[inline]
    pub fn open_cell_context_menu(&self) -> Option<&OpenCellContextMenu> {
        self.cell_context_menu.as_ref()
    }

    pub fn open_cell_context_menu_at(&mut self, menu: OpenCellContextMenu, cx: &mut Context<Self>) {
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        self.cell_context_menu = Some(menu);
        cx.notify();
    }

    pub fn close_cell_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cell_context_menu.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn begin_column_resize(
        &mut self,
        col_name: String,
        start_width: f32,
        pointer_x: f32,
        cx: &mut Context<Self>,
    ) {
        self.cell_context_menu = None;
        self.header_drag_pointer_x = None;
        self.header_drag_pointer_y = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        if let Some(session) = self.active_session_mut() {
            session.view.shared.columns.clear_header_drag();
            session.view.shared.columns.table_animations.reset();
        }
        self.column_resize_drag = Some(ColumnResizeDrag {
            col_name,
            start_pointer_x: pointer_x,
            start_width,
        });
        cx.notify();
    }

    pub fn begin_header_drag(
        &mut self,
        col_name: String,
        width: f32,
        pointer_x: f32,
        cx: &mut Context<Self>,
    ) {
        self.begin_header_drag_at(
            col_name,
            width,
            pointer_x,
            crate::views::TITLEBAR_HEIGHT + crate::views::table::header::TABLE_HEADER_HEIGHT * 0.5,
            cx,
        );
    }

    pub fn begin_header_drag_at(
        &mut self,
        col_name: String,
        width: f32,
        pointer_x: f32,
        pointer_y: f32,
        cx: &mut Context<Self>,
    ) {
        self.cell_context_menu = None;
        self.column_resize_drag = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        if let Some(session) = self.active_session_mut() {
            session.view.shared.columns.header_drag = Some(HeaderDragState {
                name: col_name,
                width,
                offset_x: Some(width * 0.5),
            });
            self.header_drag_pointer_x = Some(pointer_x);
            self.header_drag_pointer_y = Some(pointer_y);
            cx.notify();
        }
    }

    pub fn begin_vscrollbar_drag(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.vscrollbar_dragging = true;
        self.hscrollbar_dragging = false;
        self.jump_vertical_scrollbar(ratio, cx);
    }

    pub fn begin_hscrollbar_drag(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.hscrollbar_dragging = true;
        self.vscrollbar_dragging = false;
        self.jump_horizontal_scrollbar(ratio, cx);
    }

    pub(super) fn step_autoscroll(
        &mut self,
        pointer_x: f32,
        pointer_y: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((mut state, _)) = self.autoscroll else {
            return false;
        };
        let out = state.step(pointer_x, pointer_y);
        let dir = pick_autoscroll_direction(out.delta_x, out.delta_y);
        self.autoscroll = Some((state, dir));

        if let Some((sid, tab, row_count, is_live, total_w)) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                s.view.stream(tab).is_auto_scroll,
                total_visible_columns_width(&visible_cols),
            )
        }) {
            let (updated_h, updated_first_vis, should_unlatch, should_latch) = {
                let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
                let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
                let updated_h = if out.delta_x != 0.0 {
                    scroll_tab.h_scroll_offset =
                        (scroll_tab.h_scroll_offset + out.delta_x).clamp(0.0, max_h);
                    Some(scroll_tab.h_scroll_offset)
                } else {
                    None
                };
                let mut should_unlatch = false;
                let mut should_latch = false;
                let mut updated_first_vis = None;
                if out.delta_y != 0.0 {
                    let base = scroll_tab.list_handle.0.borrow().base_handle.clone();
                    let cur = base.offset();
                    let base_max_y = f32::from(base.max_offset().y);
                    let max_y = if base_max_y.is_finite() && base_max_y > 0.0 {
                        base_max_y
                    } else {
                        (row_count as f32 * TABLE_ROW_HEIGHT - scroll_tab.viewport_height_px(400.0))
                            .max(0.0)
                    };
                    let next_y = (f32::from(cur.y) - out.delta_y).clamp(-max_y, 0.0);
                    base.set_offset(point(cur.x, px(next_y)));
                    scroll_tab.clear_cached_scroll_range();
                    updated_first_vis = scroll_tab.first_visible_row(row_count);
                    if out.delta_y < 0.0 && is_live {
                        should_unlatch = true;
                    } else if out.delta_y > 0.0 && !is_live && scroll_tab.is_at_bottom(row_count) {
                        should_latch = true;
                    }
                }
                (updated_h, updated_first_vis, should_unlatch, should_latch)
            };
            if let Some(h) = updated_h {
                if let Some(session) = self.active_session_mut() {
                    session.view.tab_or_main_mut(tab).hscroll_offset = h;
                    session.view.shared.columns.table_animations.reset();
                }
            }
            if let Some(first_vis) = updated_first_vis {
                if let Some(session) = self.active_session_mut() {
                    session.view.stream_mut(tab).first_visible_row = Some(first_vis);
                }
            }
            if should_unlatch {
                let _ = self.dispatch_action(AppAction::Unlatch, cx);
            } else if should_latch {
                let _ = self.dispatch_action(AppAction::Latch, cx);
            }
            if out.delta_y < 0.0 {
                let _ = self.maybe_trigger_reverse_pagination(cx);
            }
        }
        true
    }

    /// Updates active scrollbar drag, column resize, column header drag-reorder, or middle-mouse autoscroll.
    pub fn update_pointer_drag(&mut self, pointer_x: f32, pointer_y: f32, cx: &mut Context<Self>) {
        if self.overlays.top() == Some(OverlayLayer::ColumnsModal) {
            if let Some(ActiveModal::Columns(ref modal)) = self.active_modal {
                modal.update(cx, |m, cx| {
                    m.handle_pointer_move(pointer_y, cx);
                });
            }
            return;
        }

        if self.vscrollbar_dragging {
            if let Some((sid, tab)) = self
                .active_session()
                .map(|s| (s.session.id, s.view.active_tab))
            {
                let (origin_y, height) = self
                    .table_scrolls
                    .get(&sid)
                    .map(|st| {
                        let t = st.tab(tab);
                        let bounds = t.vscrollbar_bounds.get().or_else(|| t.body_bounds.get());
                        match bounds {
                            Some(b) if f32::from(b.size.height) > 1.0 => {
                                (f32::from(b.origin.y), f32::from(b.size.height))
                            }
                            _ => (0.0, t.viewport_height_px(400.0)),
                        }
                    })
                    .unwrap_or((0.0, 400.0));
                let ratio = compute_scrollbar_click_ratio(pointer_y, origin_y, height);
                self.jump_vertical_scrollbar(ratio, cx);
            }
            return;
        }

        if self.hscrollbar_dragging {
            if let Some((sid, tab)) = self
                .active_session()
                .map(|s| (s.session.id, s.view.active_tab))
            {
                let (origin_x, width) = self
                    .table_scrolls
                    .get(&sid)
                    .map(|st| {
                        let t = st.tab(tab);
                        let bounds = t.hscrollbar_bounds.get().or_else(|| t.body_bounds.get());
                        match bounds {
                            Some(b) if f32::from(b.size.width) > 1.0 => {
                                (f32::from(b.origin.x), f32::from(b.size.width))
                            }
                            _ => (0.0, t.viewport_width_px(1024.0)),
                        }
                    })
                    .unwrap_or((0.0, 1024.0));
                let ratio = compute_scrollbar_click_ratio(pointer_x, origin_x, width);
                self.jump_horizontal_scrollbar(ratio, cx);
            }
            return;
        }

        if let Some((start_px, start_w)) = self.detail_resize_drag {
            let delta = start_px - pointer_x;
            let next_w = (start_w + delta).clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
            let vp_w = self.last_viewport_width.max(DETAIL_MIN_WIDTH);
            if let Some(session) = self.active_session_mut() {
                session.view.shared.inspector.width_ratio = (next_w / vp_w).clamp(0.18, 0.7);
                cx.notify();
            }
            return;
        }

        if let Some(resize) = self.column_resize_drag.clone() {
            let delta = pointer_x - resize.start_pointer_x;
            let clamped = clamp_column_width(&resize.col_name, resize.start_width + delta);
            if let Some(session) = self.active_session_mut() {
                session.view.shared.columns.table_animations.reset();
                session
                    .view
                    .shared
                    .columns
                    .set_column_width(&resize.col_name, clamped);
                cx.notify();
            }
            return;
        }

        if self
            .active_session()
            .is_some_and(|s| s.view.shared.columns.header_drag.is_some())
        {
            self.header_drag_pointer_x = Some(pointer_x);
            self.header_drag_pointer_y = Some(pointer_y);
            cx.notify();
            return;
        }

        if self.autoscroll.is_some() {
            self.autoscroll_pointer = Some((pointer_x, pointer_y));
            self.step_autoscroll(pointer_x, pointer_y, cx);
            self.autoscroll_stepped_on_move = true;
            cx.notify();
        }
    }

    /// Commits any in-flight scrollbar drag, column resize, or drag-reorder and releases active autoscroll hold.
    pub fn end_pointer_drag(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;

        if self.vscrollbar_dragging {
            self.vscrollbar_dragging = false;
            changed = true;
        }
        if self.hscrollbar_dragging {
            self.hscrollbar_dragging = false;
            changed = true;
        }

        if self.detail_resize_drag.take().is_some() {
            changed = true;
        }
        if self.column_resize_drag.take().is_some() {
            if let Some(session) = self.active_session_mut() {
                session.view.shared.columns.schedule_save_after_drag();
            }
            changed = true;
        }

        let drag_px = self.header_drag_pointer_x.take();
        self.header_drag_pointer_y = None;
        if let Some(session) = self.active_session_mut() {
            if let Some(drag) = session.view.shared.columns.header_drag.take() {
                let visible_cols: Vec<_> = session
                    .view
                    .shared
                    .columns
                    .columns
                    .iter()
                    .filter(|c| c.visible)
                    .cloned()
                    .collect();
                let h_scroll = session
                    .view
                    .tab_or_main(session.view.active_tab)
                    .hscroll_offset;
                let spans = compute_column_spans(&visible_cols, h_scroll);
                if let Some(target_idx) = drag_px
                    .and_then(|px_x| find_drop_target_idx(&drag.name, &visible_cols, &spans, px_x))
                {
                    if let Some(target_col) = visible_cols.get(target_idx) {
                        let now = Instant::now();
                        let old_positions: Vec<(String, f32)> = visible_cols
                            .iter()
                            .zip(spans.iter())
                            .map(|(c, (start, _))| (c.name.clone(), *start))
                            .collect();

                        session
                            .view
                            .shared
                            .columns
                            .move_column(&drag.name, &target_col.name);

                        let new_visible: Vec<_> = session
                            .view
                            .shared
                            .columns
                            .columns
                            .iter()
                            .filter(|c| c.visible)
                            .cloned()
                            .collect();
                        let new_spans = compute_column_spans(&new_visible, h_scroll);
                        for (col, (new_x, _)) in new_visible.iter().zip(new_spans.iter()) {
                            if let Some((_, old_x)) =
                                old_positions.iter().find(|(n, _)| n == &col.name)
                            {
                                if (old_x - new_x).abs() > 0.5 {
                                    session.view.shared.columns.table_animations.start(
                                        &col.name,
                                        Point2D::new(*old_x, 0.0),
                                        Point2D::new(*new_x, 0.0),
                                        now,
                                    );
                                }
                            }
                        }
                    }
                }
                session.view.shared.columns.schedule_save_after_drag();
                changed = true;
            }
        }

        if let Some(ActiveModal::Columns(ref modal)) = self.active_modal {
            if modal.update(cx, |m, cx| m.handle_pointer_up(cx)) {
                changed = true;
            }
        }

        if let Some((ref mut st, _)) = self.autoscroll {
            if st.is_holding {
                st.is_holding = false;
                if st.max_displacement > 6.0 {
                    self.autoscroll = None;
                    self.autoscroll_pointer = None;
                    self.autoscroll_stepped_on_move = false;
                }
                changed = true;
            }
        }

        if changed {
            cx.notify();
        }
    }

    pub fn toggle_middle_autoscroll(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        cx: &mut Context<Self>,
    ) {
        if self.has_blocking_scroll_overlay() {
            return;
        }
        if self.autoscroll.is_some() {
            self.autoscroll = None;
            self.autoscroll_pointer = None;
            self.autoscroll_stepped_on_move = false;
        } else {
            self.autoscroll = Some((
                AutoScrollState::begin(origin_x, origin_y),
                AutoScrollDirection::Idle,
            ));
            self.autoscroll_pointer = Some((origin_x, origin_y));
            self.autoscroll_stepped_on_move = false;
        }
        cx.notify();
    }

    /// Processes scroll-wheel input on the active virtualized log table:
    /// horizontal scrolling (Shift+wheel or delta.x), overflow-guarded Unlatch on wheel-up,
    /// bottom Latch on wheel-down, and reverse pagination when scrolling near row 0 while paused.
    pub fn handle_table_scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.has_blocking_scroll_overlay() {
            return;
        }
        if self.cancel_autoscroll(cx) {
            return;
        }

        let Some((sid, tab, row_count, summary, total_w)) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                s.stream_summary(tab),
                total_visible_columns_width(&visible_cols),
            )
        }) else {
            return;
        };

        let delta = event.delta.pixel_delta(px(TABLE_ROW_HEIGHT));
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);

        let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
        let viewport_h = scroll_tab.viewport_height_px(400.0);
        let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
        let content_h = row_count as f32 * TABLE_ROW_HEIGHT;

        // Shift + vertical wheel or horizontal wheel -> horizontal scroll
        if event.modifiers.shift && dy != 0.0 {
            scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset - dy).clamp(0.0, max_h);
            let updated_h = scroll_tab.h_scroll_offset;
            if let Some(session) = self.active_session_mut() {
                session.view.tab_or_main_mut(tab).hscroll_offset = updated_h;
                session.view.shared.columns.table_animations.reset();
            }
            cx.notify();
            return;
        }
        if dx != 0.0 {
            scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset - dx).clamp(0.0, max_h);
            let updated_h = scroll_tab.h_scroll_offset;
            if let Some(session) = self.active_session_mut() {
                session.view.tab_or_main_mut(tab).hscroll_offset = updated_h;
                session.view.shared.columns.table_animations.reset();
            }
            cx.notify();
        }

        let (v_offset, first_visible, at_bottom) = {
            let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
            if dy != 0.0 {
                scroll_tab.clear_cached_scroll_range();
            }
            (
                scroll_tab.vertical_offset_px(),
                scroll_tab.first_visible_row(row_count),
                scroll_tab.is_at_bottom(row_count),
            )
        };

        if let Some(session) = self.active_session_mut() {
            session.view.stream_mut(tab).first_visible_row = first_visible;
        }

        // Scroll up (positive GPUI delta.y) unlatches ONLY when content actually overflows
        let has_vertical_overflow = content_h > viewport_h + 1.0 || v_offset > 0.5;
        if dy > 0.0 && has_vertical_overflow {
            let _ = self.dispatch_action(AppAction::Unlatch, cx);
        } else if dy < 0.0 && at_bottom && !summary.is_live {
            let _ = self.dispatch_action(AppAction::Latch, cx);
        }

        let _ = self.maybe_trigger_reverse_pagination(cx);
        if dy > 0.0 {
            self.pending_reverse_pagination_check = true;
        }
        if dy != 0.0 {
            cx.notify();
        }
    }

    pub fn jump_vertical_scrollbar(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let Some((sid, tab, row_count)) = self
            .active_session()
            .map(|s| (s.session.id, s.view.active_tab, s.active_logs().len()))
        else {
            return;
        };
        if row_count == 0 {
            return;
        }
        let target_row =
            ((ratio.clamp(0.0, 1.0) * (row_count - 1) as f32).round() as usize).min(row_count - 1);
        {
            let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
            scroll_tab.scroll_to_row(target_row, Some(ScrollAlign::Min));
        }
        if let Some(session) = self.active_session_mut() {
            session.view.stream_mut(tab).first_visible_row = Some(target_row);
        }
        if target_row + 1 < row_count {
            let _ = self.dispatch_action(AppAction::Unlatch, cx);
        } else {
            let _ = self.dispatch_action(AppAction::Latch, cx);
        }
        let _ = self.maybe_trigger_reverse_pagination(cx);
        cx.notify();
    }

    pub fn jump_horizontal_scrollbar(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let Some((sid, tab, total_w)) = self.active_session().map(|s| {
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                s.view.active_tab,
                total_visible_columns_width(&visible_cols),
            )
        }) else {
            return;
        };
        let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
        let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
        let next_h = (ratio.clamp(0.0, 1.0) * max_h).clamp(0.0, max_h);
        scroll_tab.h_scroll_offset = next_h;
        if let Some(session) = self.active_session_mut() {
            session.view.tab_or_main_mut(tab).hscroll_offset = next_h;
            session.view.shared.columns.table_animations.reset();
        }
        cx.notify();
    }

    pub(super) fn apply_horizontal_scroll_delta(&mut self, delta: f32) {
        let Some((sid, tab, total_w)) = self.active_session().map(|s| {
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                s.view.active_tab,
                total_visible_columns_width(&visible_cols),
            )
        }) else {
            return;
        };
        let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
        let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
        scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset + delta).clamp(0.0, max_h);
        let updated_h = scroll_tab.h_scroll_offset;
        if let Some(session) = self.active_session_mut() {
            session.view.tab_or_main_mut(tab).hscroll_offset = updated_h;
            session.view.shared.columns.table_animations.reset();
        }
    }

    pub(super) fn sync_active_table_scroll(&mut self, vp: Size<Pixels>, cx: &mut Context<Self>) {
        let Some(session_meta) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                total_visible_columns_width(&visible_cols),
                matches!(
                    s.view.stream(tab).pending_scroll,
                    Some(ScrollCommand::MaintainOffset(_))
                ),
            )
        }) else {
            return;
        };

        let (sid, tab, row_count, total_w, had_maintain_offset) = session_meta;
        let scroll_target = self
            .active_session_mut()
            .and_then(|s| s.consume_scroll_request(tab, row_count));
        let h_delta = self
            .active_session_mut()
            .and_then(|s| s.consume_horizontal_scroll(tab));

        let h_scroll_changed = {
            let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
            let max_h = scroll_tab.max_horizontal_scroll(total_w, f32::from(vp.width));
            let prev_h = scroll_tab.h_scroll_offset;
            if let Some(delta) = h_delta {
                scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset + delta).clamp(0.0, max_h);
            } else {
                scroll_tab.h_scroll_offset = scroll_tab.h_scroll_offset.clamp(0.0, max_h);
            }
            let changed = (scroll_tab.h_scroll_offset - prev_h).abs() > 0.01;
            if let Some((target_row, align)) = scroll_target {
                scroll_tab.scroll_to_row(target_row, align);
            }
            changed
        };

        let (first_vis, synced_h) = {
            let scroll_tab = self.table_scrolls.entry(sid).or_default().tab(tab);
            (
                scroll_tab.first_visible_row(row_count),
                scroll_tab.h_scroll_offset,
            )
        };
        if let Some(session) = self.active_session_mut() {
            session.view.stream_mut(tab).first_visible_row = first_vis;
            session.view.tab_or_main_mut(tab).hscroll_offset = synced_h;
            if h_scroll_changed {
                session.view.shared.columns.table_animations.reset();
            }
        }

        let should_check_reverse_pagination =
            std::mem::take(&mut self.pending_reverse_pagination_check)
                || (scroll_target.is_some() && !had_maintain_offset);
        if should_check_reverse_pagination && !had_maintain_offset {
            let _ = self.maybe_trigger_reverse_pagination(cx);
        }
    }
}
