//! Pure GPUI Table Cell right-click Context Menu (Stage 3).

use crate::components::ui::PopoverContainer;
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Styled, Window,
};
use std::rc::Rc;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::state::{ActiveTab, SearchState};

const MENU_WIDTH: f32 = 232.0;
const MENU_ITEM_HEIGHT: f32 = 26.0;
const MENU_LABEL_MAX_CHARS: usize = 25;

/// Callback invoked when the user clicks a cell context menu action.
pub type CellMenuActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user dismisses the cell context menu by clicking outside.
pub type CellMenuDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Context data used to populate table cell right-click context menu items.
#[derive(Debug, Clone)]
pub struct CellMenuContext<'a> {
    pub col_name: &'a str,
    pub raw_cell_val: &'a str,
    pub selected_text: Option<&'a str>,
    pub is_row_highlighted: bool,
    pub event_id: u64,
    pub is_raw_tab: bool,
}

/// Single action entry rendered inside a cell context menu.
#[derive(Debug, Clone)]
pub struct CellMenuItem {
    pub label: String,
    pub action: AppAction,
    pub is_danger: bool,
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let single_line = if text.contains(['\r', '\n']) {
        text.replace("\r\n", " ").replace(['\r', '\n'], " ")
    } else {
        text.to_string()
    };
    if single_line.chars().count() > max_chars {
        format!(
            "{}...",
            single_line.chars().take(max_chars).collect::<String>()
        )
    } else {
        single_line
    }
}

/// Builds the full list of context menu actions for a table cell, matching `ui_gui` semantics.
pub fn build_cell_menu_items(ctx: &CellMenuContext<'_>) -> Vec<CellMenuItem> {
    let mut items = Vec::with_capacity(9);

    // 1. Selected text subgroup (if user highlighted a sub-span inside the cell)
    if let Some(sel) = ctx.selected_text.map(str::trim).filter(|s| !s.is_empty()) {
        let disp = truncate_label(sel, MENU_LABEL_MAX_CHARS);
        let term = SearchState::format_field_term(ctx.col_name, sel);
        items.push(CellMenuItem {
            label: format!("Filter \"{disp}\""),
            action: AppAction::ApplyFilterTerm(term.clone()),
            is_danger: false,
        });
        items.push(CellMenuItem {
            label: format!("Exclude \"{disp}\""),
            action: AppAction::ExcludeFilterTerm(term),
            is_danger: false,
        });
        items.push(CellMenuItem {
            label: format!("Toggle highlight \"{disp}\""),
            action: AppAction::ToggleTermHighlight(sel.to_string()),
            is_danger: false,
        });
    }

    // 2. Full cell value include / exclude / term highlight
    let val_disp = truncate_label(ctx.raw_cell_val, MENU_LABEL_MAX_CHARS);
    let cell_term = SearchState::format_field_term(ctx.col_name, ctx.raw_cell_val);
    items.push(CellMenuItem {
        label: format!("Filter \"{val_disp}\""),
        action: AppAction::ApplyFilterTerm(cell_term.clone()),
        is_danger: false,
    });
    items.push(CellMenuItem {
        label: format!("Exclude \"{val_disp}\""),
        action: AppAction::ExcludeFilterTerm(cell_term),
        is_danger: false,
    });
    items.push(CellMenuItem {
        label: format!("Toggle highlight \"{val_disp}\""),
        action: AppAction::ToggleTermHighlight(ctx.raw_cell_val.to_string()),
        is_danger: false,
    });

    // 3. Copy value / selected log
    items.push(CellMenuItem {
        label: "Copy value".to_string(),
        action: AppAction::CopySelectedLog,
        is_danger: false,
    });

    // 4. Row highlight toggle
    items.push(CellMenuItem {
        label: if ctx.is_row_highlighted {
            "Unhighlight row".to_string()
        } else {
            "Highlight row".to_string()
        },
        action: AppAction::ToggleRowHighlight(ctx.event_id),
        is_danger: false,
    });

    // 5. Filtered <-> Raw stream navigation
    if ctx.is_raw_tab {
        items.push(CellMenuItem {
            label: "Focus in main & clear filter".to_string(),
            action: AppAction::FocusInMainAndClearFilter,
            is_danger: false,
        });
        items.push(CellMenuItem {
            label: "Switch back to filtered view".to_string(),
            action: AppAction::SwitchTab(ActiveTab::Filtered),
            is_danger: false,
        });
    } else {
        items.push(CellMenuItem {
            label: "View in raw stream".to_string(),
            action: AppAction::OpenUnfilteredStream(Some(ctx.event_id)),
            is_danger: false,
        });
    }

    items
}

/// Renders a floating table cell context menu anchored at `(anchor_x, anchor_y)`.
pub fn render_cell_context_menu(
    items: &[CellMenuItem],
    anchor_x: f32,
    anchor_y: f32,
    theme: &GpuiTheme,
) -> AnyElement {
    render_cell_context_menu_interactive(items, anchor_x, anchor_y, None, theme, None, None)
}

/// Renders an interactive viewport-clamped floating cell context menu with click & dismiss handlers.
pub fn render_cell_context_menu_interactive(
    items: &[CellMenuItem],
    anchor_x: f32,
    anchor_y: f32,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    on_select: Option<CellMenuActionCallback>,
    on_dismiss: Option<CellMenuDismissCallback>,
) -> AnyElement {
    if items.is_empty() {
        return div().into_any_element();
    }

    let est_height = (items.len() as f32 * MENU_ITEM_HEIGHT + 20.0).min(360.0);
    let mut popover = PopoverContainer::new("table-cell-context-menu", anchor_x, anchor_y)
        .width(MENU_WIDTH)
        .max_height(est_height);

    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    let mut list = div().flex().flex_col().gap(px(2.0)).w_full();
    for (idx, item) in items.iter().enumerate() {
        let fg = if item.is_danger {
            theme.status.error
        } else {
            theme.text.primary
        };
        let hover_bg = theme.surfaces.surface0;
        let mut row = div()
            .id(SharedString::from(format!("cell-ctx-item-{idx}")))
            .w_full()
            .h(px(MENU_ITEM_HEIGHT))
            .px(px(8.0))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .cursor_pointer()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(ui_rem(12.0))
            .text_color(fg)
            .hover(move |s| s.bg(hover_bg))
            .child(item.label.clone());

        if let Some(ref cb) = on_select {
            let cb = Rc::clone(cb);
            let action = item.action.clone();
            row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                cb(action.clone(), window, cx);
            });
        }
        list = list.child(row);
    }

    popover.render(theme, list.into_any_element())
}
