//! Pure GPUI Columns visibility & ordering modal (Stage 5).

use crate::components::ui::card::render_titled_card;
use crate::components::ui::{
    AppButton, ButtonVariant, IconButton, ModalContainer, TextInput, TextInputEntity,
    TextInputEvent, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    canvas, div, px, transparent_black, AnyElement, App, AppContext, Context, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window,
};
use std::cell::RefCell;
use std::rc::Rc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::state::{ColumnItem, ColumnModalDraft, ColumnState};

const MODAL_SWAP_THRESHOLD_PX: f32 = 6.0;

/// Callback invoked when a column's visibility checkbox/row is toggled.
pub type ColumnToggleCallback = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
/// Callback invoked when bulk visibility changes (e.g. Show All / Hide All / Toggle All Filtered).
pub type ColumnBulkVisibilityCallback = Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;
/// Callback invoked when a column is reordered via up/down controls (`(from_idx, to_idx)`).
pub type ColumnReorderCallback = Rc<dyn Fn(usize, usize, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user presses the drag grip handle of column `idx`.
pub type ColumnDragStartCallback = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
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
    pub on_reorder: Option<ColumnReorderCallback>,
    pub on_drag_start: Option<ColumnDragStartCallback>,
    pub row_y_spans: Option<ColumnRowSpansCell>,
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

/// Checks whether the dragged column row has crossed an adjacent row's boundary by more than
/// `6.0px` (matching `crates/ui_gui/src/views/modals/columns.rs:494-530`).
/// If so, swaps `draft.columns` live, updates `draft.dragged_index`, and returns `true`.
pub fn check_and_apply_modal_swap(
    draft: &mut ColumnModalDraft,
    matching_indices: &[usize],
    row_y_spans: &[(usize, f32, f32)],
    pointer_y: Option<f32>,
) -> bool {
    let (Some(drag_idx), Some(py)) = (draft.dragged_index, pointer_y) else {
        return false;
    };

    let Some(from_match_pos) = matching_indices.iter().position(|&i| i == drag_idx) else {
        return false;
    };

    // 1. Dragging downward past the next row's top edge + threshold
    if from_match_pos + 1 < row_y_spans.len() && from_match_pos + 1 < matching_indices.len() {
        let next_min_y = row_y_spans[from_match_pos + 1].1;
        if py > next_min_y + MODAL_SWAP_THRESHOLD_PX {
            let to_idx = matching_indices[from_match_pos + 1];
            if drag_idx < draft.columns.len() && to_idx < draft.columns.len() {
                draft.columns.swap(drag_idx, to_idx);
                draft.dragged_index = Some(to_idx);
                return true;
            }
        }
    }

    // 2. Dragging upward past the previous row's bottom edge - threshold
    if from_match_pos > 0 && from_match_pos - 1 < row_y_spans.len() {
        let prev_max_y = row_y_spans[from_match_pos - 1].2;
        if py < prev_max_y - MODAL_SWAP_THRESHOLD_PX {
            let to_idx = matching_indices[from_match_pos - 1];
            if drag_idx < draft.columns.len() && to_idx < draft.columns.len() {
                draft.columns.swap(drag_idx, to_idx);
                draft.dragged_index = Some(to_idx);
                return true;
            }
        }
    }

    false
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
    if let Some(ref spans) = callbacks.row_y_spans {
        spans.borrow_mut().clear();
    }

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

    // 2. Quick Show All / Hide All controls + Master Toggle header row
    let mut show_all_btn = AppButton::new("columns-modal-show-all")
        .label("Show All")
        .small();
    if let Some(ref cb) = callbacks.on_set_filtered_visibility {
        let cb = Rc::clone(cb);
        show_all_btn = show_all_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(true, window, cx);
        });
    }

    let mut hide_all_btn = AppButton::new("columns-modal-hide-all")
        .label("Hide All")
        .small();
    if let Some(ref cb) = callbacks.on_set_filtered_visibility {
        let cb = Rc::clone(cb);
        hide_all_btn = hide_all_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(false, window, cx);
        });
    }

    let bulk_bar = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(show_all_btn.render(theme))
                .child(hide_all_btn.render(theme)),
        )
        .child(
            div()
                .text_ui_sm()
                .text_color(theme.status.info)
                .child(if has_filter {
                    format!("{visible_matching}/{matching_count} filtered ({total_visible} total)")
                } else {
                    format!("{total_visible}/{total_cols} visible")
                }),
        );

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

    let hover_bg = theme.log.row_hover;
    let mut master_row = div()
        .id("columns-modal-master-toggle")
        .w_full()
        .h(ui_rem(30.0))
        .px(px(8.0))
        .rounded(px(4.0))
        .bg(theme.surfaces.surface0)
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(div().w(px(18.0)).flex_shrink_0())
        .child(master_checkbox)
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
        );

    if let Some(ref cb) = callbacks.on_set_filtered_visibility {
        let cb = Rc::clone(cb);
        let next_visible = !all_matching_visible;
        master_row = master_row.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(next_visible, window, cx);
        });
    }

    let list_max_h = viewport_size
        .map(|(_, vh)| (vh - 290.0).clamp(110.0, 310.0))
        .unwrap_or(310.0);

    // 3. Scrollable list of column rows
    let mut list_col = div()
        .id("columns-modal-list-scroll")
        .w_full()
        .max_h(px(list_max_h))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(ui_rem(3.0));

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
            let is_dragged = draft.dragged_index == Some(col_idx);
            let row_bg = if is_dragged {
                theme.log.row_selected
            } else {
                transparent_black()
            };
            let row_border = if is_dragged {
                theme.text.accent
            } else {
                transparent_black()
            };

            // Drag grip handle: handles mouse down for live pointer drag-reorder WITHOUT hijacking row clicks
            let mut grip = div()
                .id(SharedString::from(format!("col-row-grip-{col_idx}")))
                .w(px(18.0))
                .h(px(22.0))
                .rounded(px(3.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .cursor_grab()
                .child(
                    gpui_svg(IconName::GripVertical)
                        .size(ui_rem(12.0))
                        .text_color(if is_dragged {
                            theme.text.accent
                        } else {
                            theme.text.muted
                        }),
                );
            if let Some(ref drag_cb) = callbacks.on_drag_start {
                let drag_cb = Rc::clone(drag_cb);
                grip = grip.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    drag_cb(col_idx, window, cx);
                });
            }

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
                .text_ui_sm()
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

            // Reorder up/down trailing container (stops left mouse down propagation so row click is never hijacked)
            let mut trailing = div()
                .id(SharedString::from(format!("col-row-controls-{col_idx}")))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(4.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(status_badge);

            if match_pos > 0 {
                let prev_idx = matching_indices[match_pos - 1];
                let mut up_btn = IconButton::new(format!("col-row-up-{col_idx}"), "↑")
                    .size(20.0)
                    .variant(ButtonVariant::Ghost);
                if let Some(ref reorder_cb) = callbacks.on_reorder {
                    let reorder_cb = Rc::clone(reorder_cb);
                    up_btn = up_btn.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        reorder_cb(col_idx, prev_idx, window, cx);
                    });
                }
                trailing = trailing.child(up_btn.render(theme));
            }

            if match_pos + 1 < matching_indices.len() {
                let next_idx = matching_indices[match_pos + 1];
                let mut down_btn = IconButton::new(format!("col-row-down-{col_idx}"), "↓")
                    .size(20.0)
                    .variant(ButtonVariant::Ghost);
                if let Some(ref reorder_cb) = callbacks.on_reorder {
                    let reorder_cb = Rc::clone(reorder_cb);
                    down_btn = down_btn.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        reorder_cb(col_idx, next_idx, window, cx);
                    });
                }
                trailing = trailing.child(down_btn.render(theme));
            }

            let mut row = div()
                .id(SharedString::from(format!("col-modal-row-{col_idx}")))
                .relative()
                .w_full()
                .h(ui_rem(32.0))
                .px(px(8.0))
                .rounded(px(4.0))
                .bg(row_bg)
                .border_1()
                .border_color(row_border)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(grip)
                        .child(checkbox)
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
                        ),
                )
                .child(trailing);

            if let Some(ref spans_cell) = callbacks.row_y_spans {
                let spans_cell = Rc::clone(spans_cell);
                row = row.child(
                    canvas(
                        move |bounds, _window, _cx| {
                            let min_y = f32::from(bounds.top());
                            let max_y = f32::from(bounds.bottom());
                            spans_cell.borrow_mut().push((col_idx, min_y, max_y));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            }

            if let Some(ref toggle_cb) = callbacks.on_toggle_column {
                let toggle_cb = Rc::clone(toggle_cb);
                row = row.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    toggle_cb(col_idx, window, cx);
                });
            }

            list_col = list_col.child(row);
        }
    }

    let columns_card = render_titled_card(
        theme,
        "Columns List (Drag handle or arrows to reorder)",
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .pt(px(2.0))
            .child(bulk_bar)
            .child(master_row)
            .child(list_col)
            .into_any_element(),
    );

    let body = div()
        .w_full()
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
        .subtitle("Drag grip handles or click arrows to reorder. Click a row to show/hide.")
        .width(560.0)
        .max_height(580.0);
    if let Some((vw, vh)) = viewport_size {
        modal = modal.viewport_size(vw, vh);
    }
    if let Some(cb) = callbacks.on_cancel {
        modal = modal.on_dismiss(move |window, cx| cb(window, cx));
    }

    modal.render(theme, body, Some(footer))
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
                cx.notify();
            }
        })
        .detach();

        Self {
            draft,
            reset_columns,
            filter_input,
            row_spans: Rc::new(RefCell::new(Vec::new())),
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
        if self.draft.dragged_index.is_none() {
            return false;
        }
        let spans = self.row_spans.borrow().clone();
        let matching = filter_column_draft_indices(&self.draft);
        let swapped =
            check_and_apply_modal_swap(&mut self.draft, &matching, &spans, Some(pointer_y));
        if swapped {
            cx.notify();
        }
        swapped
    }

    pub fn handle_pointer_up(&mut self, cx: &mut Context<Self>) -> bool {
        if self.draft.dragged_index.take().is_some() {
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

        let vp = window.viewport_size();
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let filter_fallback = self.filter_input.read(cx).state().clone();

        let weak_clear = cx.entity().downgrade();
        let weak_toggle = cx.entity().downgrade();
        let weak_bulk = cx.entity().downgrade();
        let weak_reorder = cx.entity().downgrade();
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
                on_reorder: Some(Rc::new(move |from_idx, to_idx, _window, cx| {
                    let _ = weak_reorder.update(cx, |this, cx| {
                        if from_idx < this.draft.columns.len() && to_idx < this.draft.columns.len()
                        {
                            this.draft.columns.swap(from_idx, to_idx);
                            cx.notify();
                        }
                    });
                })),
                on_drag_start: Some(Rc::new(move |idx, _window, cx| {
                    let _ = weak_drag.update(cx, |this, cx| {
                        this.draft.dragged_index = Some(idx);
                        cx.notify();
                    });
                })),
                row_y_spans: Some(Rc::clone(&self.row_spans)),
                on_reset_defaults: Some(Rc::new(move |_window, cx| {
                    let _ = weak_reset.update(cx, |this, cx| {
                        this.draft.columns = this.reset_columns.clone();
                        this.draft.did_reset = true;
                        this.draft.dragged_index = None;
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

        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus_handle)
            .key_context("Modal")
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.handle_pointer_move(f32::from(event.position.y), cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.handle_pointer_up(cx);
                }),
            )
            .child(modal)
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
        // Below threshold (32.0 + 6.0 = 38.0) must not swap
        assert!(!check_and_apply_modal_swap(
            &mut draft,
            &all,
            &spans,
            Some(37.0)
        ));
        assert_eq!(draft.columns[0].name, "timestamp");

        // Above threshold swaps cleanly
        assert!(check_and_apply_modal_swap(
            &mut draft,
            &all,
            &spans,
            Some(40.0)
        ));
        assert_eq!(draft.columns[0].name, "level");
        assert_eq!(draft.dragged_index, Some(1));

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let keymap = KeymapManager::new();
        let _el = render_columns_modal(&ColumnState::default(), &keymap, &theme);
    }
}
