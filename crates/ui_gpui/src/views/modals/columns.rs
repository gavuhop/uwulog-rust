//! Pure GPUI Columns visibility & ordering modal (Stage 5).

use crate::components::ui::card::Card;
use crate::components::ui::{
    AppButton, ButtonVariant, IconButton, ListItem, ModalContainer, ScrollableList, TextInput,
    TextInputEntity, TextInputEvent, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    canvas, div, px, transparent_black, AnyElement, App, AppContext, Context, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, Styled, Window,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::animation::{Point2D, Rect2D};
use uwu_ui_core::state::{ColumnItem, ColumnModalDraft, ColumnState};

const MODAL_DRAG_START_THRESHOLD_PX: f32 = 4.0;
const MODAL_ROW_HEIGHT_PX: f32 = 32.0;

/// Callback invoked when a column's visibility checkbox/row is toggled.
pub type ColumnToggleCallback = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
/// Callback invoked when bulk visibility changes (e.g. Master Toggle).
pub type ColumnBulkVisibilityCallback = Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user presses down on a column row (`(col_idx, pointer_y)`).
pub type ColumnDragStartCallback = Rc<dyn Fn(usize, f32, &mut Window, &mut App) + 'static>;
/// Simple action callback for Clear Filter, Reset Defaults, Apply, or Cancel.
pub type ColumnModalActionCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Shared cell storing painted `(col_idx, min_y, max_y)` row spans for live pointer drag-reorder.
pub type ColumnRowSpansCell = Rc<RefCell<Vec<(usize, f32, f32)>>>;

/// Callbacks wired into [`render_columns_modal_interactive`].
#[derive(Default)]
pub struct ColumnsModalCallbacks {
    pub on_filter_paint: Option<TextInputPaintHandler>,
    pub filter_input_entity: Option<gpui::Entity<TextInputEntity>>,
    pub on_clear_filter: Option<ColumnModalActionCallback>,
    pub on_toggle_column: Option<ColumnToggleCallback>,
    pub on_set_filtered_visibility: Option<ColumnBulkVisibilityCallback>,
    pub on_drag_start: Option<ColumnDragStartCallback>,
    pub row_y_spans: Option<ColumnRowSpansCell>,
    pub now: Option<Instant>,
    pub rem_scale: Option<f32>,
    pub on_reset_defaults: Option<ColumnModalActionCallback>,
    pub on_apply: Option<ColumnModalActionCallback>,
    pub on_cancel: Option<ColumnModalActionCallback>,
}

/// Returns indices of columns in `draft` matching `draft.filter_query` (case-insensitive substring).
pub fn filter_column_draft_indices(draft: &ColumnModalDraft) -> Vec<usize> {
    let filter_lower = draft.filter_query.trim().to_lowercase();
    draft
        .columns
        .iter()
        .enumerate()
        .filter(|(_, col)| {
            filter_lower.is_empty() || col.name.to_lowercase().contains(&filter_lower)
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// Computes the active vertical reorder animation offset for `col_name` at `now`.
/// Returns `0.0` once the animation finishes or is reset so rows never freeze at stale positions.
pub fn compute_modal_row_anim_offset_y(
    draft: &ColumnModalDraft,
    col_name: &str,
    logical_min_y: f32,
    now: Instant,
) -> f32 {
    if !draft.animations.is_animating(col_name, now) {
        return 0.0;
    }
    let logical_rect =
        Rect2D::from_min_size(Point2D::new(0.0, logical_min_y), 0.0, MODAL_ROW_HEIGHT_PX);
    let visual_rect = draft.animations.visual_rect_2d(col_name, logical_rect, now);
    let offset = visual_rect.min.y - logical_rect.min.y;
    if offset.is_finite() {
        offset
    } else {
        0.0
    }
}

/// Checks whether the dragged column row's pointer has crossed into an adjacent row's span.
/// If so, swaps `draft.columns` live, starts slide animations for both swapped rows,
/// updates `draft.dragged_index`, and returns `true`.
pub fn check_and_apply_modal_swap(
    draft: &mut ColumnModalDraft,
    matching_indices: &[usize],
    row_y_spans: &[(usize, f32, f32)],
    pointer_y: Option<f32>,
) -> bool {
    check_and_apply_modal_swap_at(
        draft,
        matching_indices,
        row_y_spans,
        pointer_y,
        Instant::now(),
    )
}

fn check_and_apply_modal_swap_at(
    draft: &mut ColumnModalDraft,
    matching_indices: &[usize],
    row_y_spans: &[(usize, f32, f32)],
    pointer_y: Option<f32>,
    now: Instant,
) -> bool {
    let (Some(drag_idx), Some(py)) = (draft.dragged_index, pointer_y) else {
        return false;
    };

    let Some(from_match_pos) = matching_indices.iter().position(|&i| i == drag_idx) else {
        return false;
    };

    let target_match_pos =
        if from_match_pos + 1 < row_y_spans.len() && from_match_pos + 1 < matching_indices.len() {
            let next_min_y = row_y_spans[from_match_pos + 1].1;
            if py > next_min_y {
                Some(from_match_pos + 1)
            } else {
                None
            }
        } else {
            None
        }
        .or_else(|| {
            if from_match_pos > 0 && from_match_pos - 1 < row_y_spans.len() {
                let prev_max_y = row_y_spans[from_match_pos - 1].2;
                if py < prev_max_y {
                    Some(from_match_pos - 1)
                } else {
                    None
                }
            } else {
                None
            }
        });

    let Some(to_match_pos) = target_match_pos else {
        return false;
    };

    let to_idx = matching_indices[to_match_pos];
    if drag_idx >= draft.columns.len() || to_idx >= draft.columns.len() {
        return false;
    }

    let dragged_name = draft.columns[drag_idx].name.clone();
    let displaced_name = draft.columns[to_idx].name.clone();
    let drag_from_y = row_y_spans[from_match_pos].1;
    let displaced_from_y = row_y_spans[to_match_pos].1;
    let start_pos_for = |name: &str, logical_y: f32| {
        if draft.animations.is_animating(name, now) {
            draft
                .animations
                .visual_rect_2d(
                    name,
                    Rect2D::from_min_size(Point2D::new(0.0, logical_y), 0.0, MODAL_ROW_HEIGHT_PX),
                    now,
                )
                .min
        } else {
            Point2D::new(0.0, logical_y)
        }
    };
    let dragged_start = start_pos_for(&dragged_name, drag_from_y);
    let displaced_start = start_pos_for(&displaced_name, displaced_from_y);

    draft.columns.swap(drag_idx, to_idx);
    draft.dragged_index = Some(to_idx);
    draft.animations.start(
        &dragged_name,
        dragged_start,
        Point2D::new(0.0, displaced_from_y),
        now,
    );
    draft.animations.start(
        &displaced_name,
        displaced_start,
        Point2D::new(0.0, drag_from_y),
        now,
    );
    true
}

/// Renders the stateless Columns modal (used for tests and fallback overlays).
pub fn render_columns_modal(
    columns: &ColumnState,
    keymap: &KeymapManager,
    theme: &GpuiTheme,
) -> AnyElement {
    let fallback_draft = ColumnModalDraft {
        columns: columns.columns.clone(),
        ..Default::default()
    };
    let draft = columns.draft.as_ref().unwrap_or(&fallback_draft);
    let filter_input = TextInputState::new(draft.filter_query.clone());
    render_columns_modal_interactive(
        draft,
        &filter_input,
        keymap,
        None,
        theme,
        ColumnsModalCallbacks::default(),
    )
}

/// Renders the interactive pure GPUI Columns visibility & ordering modal with filter input,
/// Show All / Hide All / Master Toggle, draggable & reorderable column rows, Reset Defaults,
/// Cancel, and Apply buttons.
pub fn render_columns_modal_interactive(
    draft: &ColumnModalDraft,
    filter_input: &TextInputState,
    keymap: &KeymapManager,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    callbacks: ColumnsModalCallbacks,
) -> AnyElement {
    let prev_spans = callbacks
        .row_y_spans
        .as_ref()
        .map(|spans| {
            let mut guard = spans.borrow_mut();
            let cloned = guard.clone();
            guard.clear();
            cloned
        })
        .unwrap_or_default();
    let now = callbacks.now.unwrap_or_else(Instant::now);

    let matching_indices = filter_column_draft_indices(draft);
    let matching_count = matching_indices.len();
    let total_cols = draft.columns.len();
    let visible_matching = matching_indices
        .iter()
        .filter(|&&i| draft.columns.get(i).is_some_and(|c| c.visible))
        .count();
    let total_visible = draft.columns.iter().filter(|c| c.visible).count();
    let all_matching_visible = matching_count > 0 && visible_matching == matching_count;
    let is_partial = !all_matching_visible && visible_matching > 0;
    let has_filter = !draft.filter_query.trim().is_empty();

    // 1. Search filter bar
    let mut filter_box = TextInput::new("columns-modal-filter-input")
        .placeholder("Filter column keys...")
        .leading_icon(IconName::MagnifyingGlass)
        .bordered()
        .height(26.0);
    if let Some(paint_cb) = callbacks.on_filter_paint {
        filter_box = filter_box.on_paint(paint_cb);
    }

    let filter_el = if let Some(entity) = callbacks.filter_input_entity {
        entity.into_any_element()
    } else {
        filter_box.render(filter_input, true, theme)
    };

    let mut search_row = div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(filter_el);

    if !draft.filter_query.is_empty() {
        let mut clear_btn =
            IconButton::new("columns-modal-clear-filter", IconName::Close).size(24.0);
        if let Some(ref cb) = callbacks.on_clear_filter {
            let cb = Rc::clone(cb);
            clear_btn = clear_btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(window, cx);
            });
        }
        search_row = search_row.child(clear_btn.render(theme));
    }

    // 2. Master Toggle header row with visible count badge
    let visible_count_badge = div()
        .text_ui()
        .text_color(theme.status.info)
        .flex_shrink_0()
        .child(if has_filter {
            format!("{visible_matching}/{matching_count} filtered ({total_visible} total)")
        } else {
            format!("{total_visible}/{total_cols} visible")
        });

    let master_label = if has_filter {
        if all_matching_visible {
            "Untick all filtered"
        } else {
            "Tick all filtered"
        }
    } else if all_matching_visible {
        "Untick all columns"
    } else {
        "Tick all columns"
    };

    let master_checkbox = div()
        .w(ui_rem(16.0))
        .h(ui_rem(16.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(if all_matching_visible || is_partial {
            theme.text.accent
        } else {
            theme.text.muted
        })
        .bg(if all_matching_visible || is_partial {
            theme.text.accent
        } else {
            transparent_black()
        })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .when(all_matching_visible, |el| {
            el.child(
                gpui_svg(IconName::Check)
                    .size(ui_rem(11.0))
                    .text_color(theme.surfaces.base),
            )
        })
        .when(is_partial, |el| {
            el.child(
                gpui_svg(IconName::Dash)
                    .size(ui_rem(11.0))
                    .text_color(theme.surfaces.base),
            )
        });

    let mut master_row = ListItem::new("columns-modal-master-toggle")
        .debug_selector("columns-modal-master-toggle")
        .height(ui_rem(30.0))
        .px(px(8.0))
        .gap(px(8.0))
        .bg(theme.surfaces.surface0)
        .start_slot(master_checkbox)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_ui()
                .text_color(if all_matching_visible || is_partial {
                    theme.text.primary
                } else {
                    theme.text.muted
                })
                .child(master_label),
        )
        .end_slot(visible_count_badge);

    if let Some(ref cb) = callbacks.on_set_filtered_visibility {
        let cb = Rc::clone(cb);
        let next_visible = !all_matching_visible;
        master_row = master_row.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(next_visible, window, cx);
        });
    }

    let rem_scale = callbacks
        .rem_scale
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(1.0);
    let modal_max_h = 580.0 * rem_scale;
    let list_max_h = viewport_size
        .map(|(_, vh)| (vh - 290.0 * rem_scale).clamp(110.0, 310.0 * rem_scale))
        .unwrap_or(310.0 * rem_scale);

    // 3. Scrollable list of column rows
    let mut list_col = ScrollableList::new("columns-modal-list-scroll", px(list_max_h));

    if matching_indices.is_empty() {
        list_col = list_col.child(
            div()
                .w_full()
                .py(px(18.0))
                .text_center()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child("No columns matching filter."),
        );
    } else {
        for (match_pos, &col_idx) in matching_indices.iter().enumerate() {
            let Some(col) = draft.columns.get(col_idx) else {
                continue;
            };
            let mut row = build_column_row_item(col_idx, col, theme);

            if let Some(ref drag_cb) = callbacks.on_drag_start {
                let drag_cb = Rc::clone(drag_cb);
                row = row.on_mouse_down(move |ev, window, cx| {
                    cx.stop_propagation();
                    drag_cb(col_idx, f32::from(ev.position.y), window, cx);
                });
            } else if let Some(ref toggle_cb) = callbacks.on_toggle_column {
                let toggle_cb = Rc::clone(toggle_cb);
                row = row.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    toggle_cb(col_idx, window, cx);
                });
            }

            let anim_offset_y = prev_spans
                .get(match_pos)
                .map(|&(_, logical_min_y, _)| {
                    compute_modal_row_anim_offset_y(draft, &col.name, logical_min_y, now)
                })
                .unwrap_or(0.0);

            let mut slot = div()
                .relative()
                .w_full()
                .h(ui_rem(MODAL_ROW_HEIGHT_PX))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .when(anim_offset_y.abs() > 0.01, |el| el.top(px(anim_offset_y)))
                        .child(row.render(theme)),
                );

            if let Some(ref spans_cell) = callbacks.row_y_spans {
                let spans_cell = Rc::clone(spans_cell);
                slot = slot.child(
                    canvas(
                        move |bounds, _window, _cx| {
                            let min_y = f32::from(bounds.top());
                            let max_y = f32::from(bounds.bottom());
                            spans_cell.borrow_mut().push((col_idx, min_y, max_y));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                );
            }

            list_col = list_col.child(slot);
        }
    }

    let columns_card = Card::new(
        div()
            .w_full()
            .flex_shrink(1.0)
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .pt(px(2.0))
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .child(master_row.render(theme)),
            )
            .child(list_col.render()),
    )
    .title("Columns List (Drag rows to reorder)")
    .flex_fill()
    .render(theme);

    let body = div()
        .w_full()
        .flex_shrink(1.0)
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(search_row)
        .child(columns_card)
        .into_any_element();

    let mut reset_btn = AppButton::new("columns-modal-reset-btn")
        .label("Reset Defaults")
        .icon(IconName::Restart)
        .variant(ButtonVariant::Default);
    if let Some(ref cb) = callbacks.on_reset_defaults {
        let cb = Rc::clone(cb);
        reset_btn = reset_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut cancel_btn = AppButton::new("columns-modal-cancel-btn")
        .label("Cancel")
        .variant(ButtonVariant::Default);
    if let Some(ref cb) = callbacks.on_cancel {
        let cb = Rc::clone(cb);
        cancel_btn = cancel_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let confirm_hint = keymap
        .get_label_str(&KeyAction::ConfirmSelection, KeyContext::Modal)
        .unwrap_or("Enter");
    let mut apply_btn = AppButton::new("columns-modal-apply-btn")
        .label(format!("Apply & Done ({confirm_hint})"))
        .icon(IconName::Check)
        .variant(ButtonVariant::Success);
    if let Some(ref cb) = callbacks.on_apply {
        let cb = Rc::clone(cb);
        apply_btn = apply_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let footer = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(reset_btn.render(theme))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(cancel_btn.render(theme))
                .child(apply_btn.render(theme)),
        )
        .into_any_element();

    let mut modal = ModalContainer::new("columns-modal-window", "Table Columns & Ordering")
        .subtitle("Drag any row to reorder. Click to show/hide.")
        .width(560.0)
        .max_height(modal_max_h);
    if let Some((vw, vh)) = viewport_size {
        modal = modal.viewport_size(vw, vh);
    }
    if let Some(cb) = callbacks.on_cancel {
        modal = modal.on_dismiss(move |window, cx| cb(window, cx));
    }

    modal.render(theme, body, Some(footer))
}

fn build_column_row_item(col_idx: usize, col: &ColumnItem, theme: &GpuiTheme) -> ListItem {
    let checkbox = div()
        .w(ui_rem(16.0))
        .h(ui_rem(16.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(if col.visible {
            theme.text.accent
        } else {
            theme.text.muted
        })
        .bg(if col.visible {
            theme.text.accent
        } else {
            transparent_black()
        })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .when(col.visible, |el| {
            el.child(
                gpui_svg(IconName::Check)
                    .size(ui_rem(11.0))
                    .text_color(theme.surfaces.base),
            )
        });

    let status_badge = div()
        .text_ui()
        .text_color(if col.visible {
            theme.status.info
        } else {
            theme.text.muted
        })
        .flex_shrink_0()
        .child(if col.visible {
            format!("Pos #{}", col_idx + 1)
        } else {
            "Hidden".to_string()
        });

    let row_id = format!("col-modal-row-{col_idx}");
    ListItem::new(row_id.clone())
        .debug_selector(row_id)
        .relative()
        .height(ui_rem(MODAL_ROW_HEIGHT_PX))
        .px(px(8.0))
        .gap(px(8.0))
        .bg(transparent_black())
        .border_color(transparent_black())
        .start_slot(checkbox)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_ui()
                .font_buffer()
                .text_color(if col.visible {
                    theme.text.primary
                } else {
                    theme.text.muted
                })
                .child(col.name.clone()),
        )
        .end_slot(status_badge)
}

/// Events emitted by [`ColumnsModal`].
#[derive(Debug, Clone)]
pub enum ColumnsModalEvent {
    Apply(Vec<ColumnItem>),
    Cancel,
}

/// Independent GPUI Entity for the Table Columns & Ordering modal.
pub struct ColumnsModal {
    draft: ColumnModalDraft,
    reset_columns: Vec<ColumnItem>,
    filter_input: Entity<TextInputEntity>,
    row_spans: ColumnRowSpansCell,
    /// `(col_idx, start_y)` recorded on row mouse-down; promotes to active drag once pointer
    /// moves `>= MODAL_DRAG_START_THRESHOLD_PX`, or toggles visibility if released without dragging.
    pending_press: Option<(usize, f32)>,
    keymap: KeymapManager,
    theme: GpuiTheme,
    focus_handle: FocusHandle,
}

impl ColumnsModal {
    pub fn new(
        draft: ColumnModalDraft,
        reset_columns: Vec<ColumnItem>,
        keymap: KeymapManager,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_query = draft.filter_query.clone();
        let filter_input = cx.new(|cx| {
            let mut e = TextInputEntity::new("columns-modal-filter-input", theme.clone(), cx)
                .with_placeholder("Filter column keys...")
                .with_leading_icon(IconName::MagnifyingGlass)
                .with_bordered(true)
                .with_height(26.0);
            if !initial_query.is_empty() {
                e.set_text(initial_query, cx);
            }
            e
        });
        cx.subscribe(&filter_input, |this, _entity, event, cx| {
            if let TextInputEvent::Changed(query) = event {
                this.draft.filter_query = query.clone();
                this.draft.animations.reset();
                cx.notify();
            }
        })
        .detach();

        Self {
            draft,
            reset_columns,
            filter_input,
            row_spans: Rc::new(RefCell::new(Vec::new())),
            pending_press: None,
            keymap,
            theme,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn draft(&self) -> &ColumnModalDraft {
        &self.draft
    }

    pub fn is_dragging(&self) -> bool {
        self.draft.dragged_index.is_some()
    }

    fn has_active_pointer(&self) -> bool {
        self.draft.dragged_index.is_some() || self.pending_press.is_some()
    }

    pub fn filter_focus_handle(&self, cx: &App) -> FocusHandle {
        self.filter_input.read(cx).focus_handle(cx)
    }

    pub fn is_focus_handle(&self, handle: &FocusHandle, cx: &App) -> bool {
        self.focus_handle == *handle || self.filter_input.read(cx).focus_handle(cx) == *handle
    }

    pub fn update_theme(&mut self, theme: GpuiTheme, cx: &mut Context<Self>) {
        self.theme = theme.clone();
        self.filter_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        cx.notify();
    }

    pub fn update_keymap(&mut self, keymap: KeymapManager, cx: &mut Context<Self>) {
        self.keymap = keymap;
        cx.notify();
    }

    pub fn handle_pointer_move(&mut self, pointer_y: f32, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let spans = self.row_spans.borrow().clone();
        if self.draft.dragged_index.is_none() {
            if let Some((idx, start_y)) = self.pending_press {
                let left_own_slot = spans
                    .iter()
                    .find(|&&(col_idx, _, _)| col_idx == idx)
                    .is_some_and(|&(_, min_y, max_y)| pointer_y < min_y || pointer_y > max_y);
                if left_own_slot || (pointer_y - start_y).abs() >= MODAL_DRAG_START_THRESHOLD_PX {
                    self.pending_press = None;
                    self.draft.dragged_index = Some(idx);
                    changed = true;
                } else {
                    return false;
                }
            } else {
                return false;
            }
        }
        let now = Instant::now();
        let matching = filter_column_draft_indices(&self.draft);
        for _ in 0..matching.len() {
            if check_and_apply_modal_swap_at(
                &mut self.draft,
                &matching,
                &spans,
                Some(pointer_y),
                now,
            ) {
                changed = true;
            } else {
                break;
            }
        }
        if changed {
            cx.notify();
        }
        changed
    }

    pub fn handle_pointer_up(&mut self, cx: &mut Context<Self>) -> bool {
        if self.draft.dragged_index.take().is_some() {
            self.pending_press = None;
            cx.notify();
            true
        } else if let Some((idx, _)) = self.pending_press.take() {
            if let Some(col) = self.draft.columns.get_mut(idx) {
                col.visible = !col.visible;
            }
            cx.notify();
            true
        } else {
            false
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = self
            .keymap
            .resolve_gpui_keystroke(&event.keystroke, &KeyContext::Modal)
        {
            match action {
                KeyAction::Dismiss => {
                    cx.stop_propagation();
                    cx.emit(ColumnsModalEvent::Cancel);
                }
                KeyAction::ConfirmSelection => {
                    cx.stop_propagation();
                    cx.emit(ColumnsModalEvent::Apply(self.draft.columns.clone()));
                }
                KeyAction::Quit
                | KeyAction::ZoomIn
                | KeyAction::ZoomOut
                | KeyAction::ResetZoom
                | KeyAction::OpenKeymapModal
                | KeyAction::ToggleProjectPicker
                | KeyAction::PreviousSession
                | KeyAction::NextSession
                | KeyAction::ToggleRemoteServers
                | KeyAction::OpenLaunchModal
                | KeyAction::OpenColumnsModal
                | KeyAction::RestartSource
                | KeyAction::ToggleLatch
                | KeyAction::ToggleStreamView
                | KeyAction::SelectMainView
                | KeyAction::SelectRawView
                | KeyAction::ViewRawContext
                | KeyAction::FocusFilter
                | KeyAction::ToggleSearchHistory
                | KeyAction::CommitSearch
                | KeyAction::ClearSearch
                | KeyAction::SelectNext
                | KeyAction::SelectPrev
                | KeyAction::Back
                | KeyAction::TabComplete
                | KeyAction::ScrollLeft
                | KeyAction::ScrollRight
                | KeyAction::ScrollToLeft
                | KeyAction::PageUp
                | KeyAction::PageDown
                | KeyAction::ScrollToTop
                | KeyAction::ScrollToBottom
                | KeyAction::CopySelection
                | KeyAction::Unbind => {}
            }
        }
    }
}

impl EventEmitter<ColumnsModalEvent> for ColumnsModal {}

impl Focusable for ColumnsModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ColumnsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft_query = self.draft.filter_query.clone();
        if self.filter_input.read(cx).text() != draft_query {
            self.filter_input
                .update(cx, |input, cx| input.set_text(draft_query, cx));
        }

        let now = Instant::now();
        self.draft.animations.update_step(now);
        if self.draft.animations.has_active_animations(now) {
            window.request_animation_frame();
        }

        let vp = window.viewport_size();
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let rem_scale = (f32::from(window.rem_size()) / 16.0).clamp(0.5, 3.0);
        let filter_fallback = self.filter_input.read(cx).state().clone();

        let weak_clear = cx.entity().downgrade();
        let weak_toggle = cx.entity().downgrade();
        let weak_bulk = cx.entity().downgrade();
        let weak_drag = cx.entity().downgrade();
        let weak_reset = cx.entity().downgrade();
        let weak_apply = cx.entity().downgrade();
        let weak_cancel = cx.entity().downgrade();

        let modal = render_columns_modal_interactive(
            &self.draft,
            &filter_fallback,
            &self.keymap,
            viewport_size,
            &self.theme,
            ColumnsModalCallbacks {
                on_filter_paint: None,
                filter_input_entity: Some(self.filter_input.clone()),
                on_clear_filter: Some(Rc::new(move |_window, cx| {
                    let _ = weak_clear.update(cx, |this, cx| {
                        this.filter_input.update(cx, |input, cx| input.clear(cx));
                        this.draft.filter_query.clear();
                        this.draft.animations.reset();
                        cx.notify();
                    });
                })),
                on_toggle_column: Some(Rc::new(move |idx, _window, cx| {
                    let _ = weak_toggle.update(cx, |this, cx| {
                        if let Some(col) = this.draft.columns.get_mut(idx) {
                            col.visible = !col.visible;
                            cx.notify();
                        }
                    });
                })),
                on_set_filtered_visibility: Some(Rc::new(move |visible, _window, cx| {
                    let _ = weak_bulk.update(cx, |this, cx| {
                        let matching = filter_column_draft_indices(&this.draft);
                        for idx in matching {
                            if let Some(col) = this.draft.columns.get_mut(idx) {
                                col.visible = visible;
                            }
                        }
                        cx.notify();
                    });
                })),
                on_drag_start: Some(Rc::new(move |idx, pointer_y, _window, cx| {
                    let _ = weak_drag.update(cx, |this, cx| {
                        this.pending_press = Some((idx, pointer_y));
                        this.draft.dragged_index = None;
                        cx.notify();
                    });
                })),
                row_y_spans: Some(Rc::clone(&self.row_spans)),
                now: Some(now),
                rem_scale: Some(rem_scale),
                on_reset_defaults: Some(Rc::new(move |_window, cx| {
                    let _ = weak_reset.update(cx, |this, cx| {
                        this.draft.columns = this.reset_columns.clone();
                        this.draft.did_reset = true;
                        this.draft.dragged_index = None;
                        this.draft.animations.reset();
                        this.pending_press = None;
                        cx.notify();
                    });
                })),
                on_apply: Some(Rc::new(move |_window, cx| {
                    let _ = weak_apply.update(cx, |this, cx| {
                        cx.emit(ColumnsModalEvent::Apply(this.draft.columns.clone()));
                    });
                })),
                on_cancel: Some(Rc::new(move |_window, cx| {
                    let _ = weak_cancel.update(cx, |_this, cx| {
                        cx.emit(ColumnsModalEvent::Cancel);
                    });
                })),
            },
        );

        let mut root = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("Modal")
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(modal);

        if self.has_active_pointer() {
            let is_dragging = self.is_dragging();
            root = root.child(
                div()
                    .id("columns-modal-drag-capture")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .when(is_dragging, |el| el.cursor_grabbing())
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                        cx.stop_propagation();
                        this.handle_pointer_move(f32::from(event.position.y), cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                            cx.stop_propagation();
                            this.handle_pointer_up(cx);
                        }),
                    ),
            );
        }

        root
    }
}

trait FluentWhen: Sized {
    fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond {
            f(self)
        } else {
            self
        }
    }
}

impl<T> FluentWhen for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::state::ColumnItem;
    use uwu_ui_core::theme::presets;

    #[test]
    fn columns_filter_and_threshold_swap_behaves_deterministically() {
        let mut draft = ColumnModalDraft {
            columns: vec![
                ColumnItem {
                    name: "timestamp".to_string(),
                    visible: true,
                    width: 150.0,
                },
                ColumnItem {
                    name: "level".to_string(),
                    visible: true,
                    width: 60.0,
                },
                ColumnItem {
                    name: "message".to_string(),
                    visible: true,
                    width: 350.0,
                },
            ],
            filter_query: "LEV".to_string(),
            dragged_index: Some(0),
            animations: Default::default(),
            did_reset: false,
        };

        assert_eq!(filter_column_draft_indices(&draft), vec![1]);
        draft.filter_query.clear();
        let all = filter_column_draft_indices(&draft);
        assert_eq!(all, vec![0, 1, 2]);

        let spans = vec![(0, 0.0, 32.0), (1, 32.0, 64.0), (2, 64.0, 96.0)];
        // Inside current row (<= 32.0) must not swap
        assert!(!check_and_apply_modal_swap(
            &mut draft,
            &all,
            &spans,
            Some(32.0)
        ));
        assert_eq!(draft.columns[0].name, "timestamp");

        // Crossing the boundary (> 32.0) into the next row swaps immediately
        assert!(check_and_apply_modal_swap(
            &mut draft,
            &all,
            &spans,
            Some(32.5)
        ));
        assert_eq!(draft.columns[0].name, "level");
        assert_eq!(draft.dragged_index, Some(1));

        // Crossing back upward (< 32.0) swaps back immediately
        assert!(check_and_apply_modal_swap(
            &mut draft,
            &all,
            &spans,
            Some(31.5)
        ));
        assert_eq!(draft.columns[0].name, "timestamp");
        assert_eq!(draft.dragged_index, Some(0));

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let keymap = KeymapManager::new();
        let _el = render_columns_modal(&ColumnState::default(), &keymap, &theme);
    }

    #[test]
    fn modal_row_anim_offset_decays_to_zero_after_completion_and_reset() {
        use std::time::Duration;

        let mut draft = ColumnModalDraft {
            columns: vec![
                ColumnItem {
                    name: "timestamp".to_string(),
                    visible: true,
                    width: 150.0,
                },
                ColumnItem {
                    name: "level".to_string(),
                    visible: true,
                    width: 60.0,
                },
                ColumnItem {
                    name: "message".to_string(),
                    visible: true,
                    width: 350.0,
                },
            ],
            filter_query: String::new(),
            dragged_index: Some(0),
            animations: Default::default(),
            did_reset: false,
        };

        let all = filter_column_draft_indices(&draft);
        let spans = vec![(0, 100.0, 132.0), (1, 132.0, 164.0), (2, 164.0, 196.0)];
        let t0 = Instant::now();

        assert!(check_and_apply_modal_swap_at(
            &mut draft,
            &all,
            &spans,
            Some(140.0),
            t0,
        ));
        assert_eq!(draft.columns[0].name, "level");
        assert_eq!(draft.columns[1].name, "timestamp");

        // Displaced row ("level") moved from y=132.0 to y=100.0 (+32.0),
        // and dragged row ("timestamp") moved from y=100.0 to y=132.0 (-32.0).
        let offset_start = compute_modal_row_anim_offset_y(&draft, "level", 100.0, t0);
        assert!(
            (offset_start - 32.0).abs() < 0.01,
            "expected +32.0 offset at start, got {offset_start}"
        );
        let dragged_offset_start = compute_modal_row_anim_offset_y(&draft, "timestamp", 132.0, t0);
        assert!(
            (dragged_offset_start + 32.0).abs() < 0.01,
            "expected -32.0 offset at start for dragged row, got {dragged_offset_start}"
        );

        // Mid-animation (~90ms), offset must decay smoothly toward 0.0.
        let offset_mid =
            compute_modal_row_anim_offset_y(&draft, "level", 100.0, t0 + Duration::from_millis(90));
        assert!(
            offset_mid > 0.0 && offset_mid < offset_start,
            "expected offset between 0 and 32 at midpoint, got {offset_mid}"
        );

        // After duration (180ms), offset must be exactly 0.0.
        let offset_done = compute_modal_row_anim_offset_y(
            &draft,
            "level",
            100.0,
            t0 + Duration::from_millis(200),
        );
        assert_eq!(offset_done, 0.0);

        // Reset clears active animations immediately.
        draft.animations.start(
            "timestamp",
            Point2D::new(0.0, 145.0),
            Point2D::new(0.0, 132.0),
            t0,
        );
        assert!(compute_modal_row_anim_offset_y(&draft, "timestamp", 132.0, t0) > 0.0);
        draft.animations.reset();
        assert_eq!(
            compute_modal_row_anim_offset_y(&draft, "timestamp", 132.0, t0),
            0.0
        );
    }
}
