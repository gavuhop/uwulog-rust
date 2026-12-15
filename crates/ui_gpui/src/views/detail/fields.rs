//! Pure GPUI Log Detail Inspector fields helpers & context menu (Stage 4).

use crate::components::ui::{ListItem, PopoverContainer};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use crate::views::detail::selection::{
    merge_selection_highlight, normalize_display_newlines, SelectableTextContext,
};
use crate::views::table::cell::build_highlighted_segments;
use gpui::{
    canvas, div, px, AnyElement, App, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, StyledText, Window,
};
use std::collections::HashSet;
use std::rc::Rc;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::state::SearchState;

const FIELD_MENU_WIDTH: f32 = 228.0;
const FIELD_MENU_ITEM_HEIGHT: f32 = 28.0;
const FIELD_MENU_LABEL_MAX_CHARS: usize = 25;

/// Single action item inside a Detail Inspector field context menu.
#[derive(Debug, Clone)]
pub struct FieldMenuItem {
    pub label: String,
    pub action: Option<AppAction>,
    pub copy_value: Option<String>,
}

/// Coordinates & key/value payload for an open Detail Inspector field context menu.
#[derive(Debug, Clone)]
pub struct OpenFieldContextMenu {
    pub key: String,
    pub value: String,
    pub selected_text: Option<String>,
    pub anchor_x: f32,
    pub anchor_y: f32,
}

/// Callback invoked when the user requests opening a field context menu.
pub type FieldContextMenuOpenCallback =
    Rc<dyn Fn(OpenFieldContextMenu, &mut Window, &mut App) + 'static>;
/// Callback invoked when a field context menu dispatches an [`AppAction`].
pub type FieldMenuActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when a field context menu copies a field value to clipboard.
pub type FieldMenuCopyCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user dismisses the field context menu.
pub type FieldMenuDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

fn truncate_menu_label(text: &str, max_chars: usize) -> String {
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

/// Builds Include, Exclude, Highlight, and Copy Value items for a Detail Inspector field,
/// using the exact filter quoting helper from [`SearchState::format_field_term`].
pub fn build_field_context_menu_items(key: &str, val: &str) -> Vec<FieldMenuItem> {
    build_field_context_menu_items_with_selection(key, val, None)
}

/// Builds Detail Inspector field context menu items, prepending `"Copy selection"` when
/// the user currently has a non-empty manual text selection in the inspector.
pub fn build_field_context_menu_items_with_selection(
    key: &str,
    val: &str,
    selected_text: Option<&str>,
) -> Vec<FieldMenuItem> {
    let disp = truncate_menu_label(val, FIELD_MENU_LABEL_MAX_CHARS);
    let term = SearchState::format_field_term(key, val);

    let mut items = Vec::with_capacity(5);
    if let Some(sel) = selected_text.filter(|s| !s.is_empty()) {
        items.push(FieldMenuItem {
            label: "Copy selection".to_string(),
            action: None,
            copy_value: Some(sel.to_string()),
        });
    }
    items.push(FieldMenuItem {
        label: format!("Filter \"{disp}\""),
        action: Some(AppAction::ApplyFilterTerm(term.clone())),
        copy_value: None,
    });
    items.push(FieldMenuItem {
        label: format!("Exclude \"{disp}\""),
        action: Some(AppAction::ExcludeFilterTerm(term)),
        copy_value: None,
    });
    if !val.trim().is_empty() {
        items.push(FieldMenuItem {
            label: format!("Toggle highlight \"{disp}\""),
            action: Some(AppAction::ToggleTermHighlight(val.to_string())),
            copy_value: None,
        });
    }
    items.push(FieldMenuItem {
        label: "Copy value".to_string(),
        action: None,
        copy_value: Some(val.to_string()),
    });
    items
}

/// Renders ANSI + term-highlighted text that supports manual pointer text selection when
/// both `item_id` and `selectable` are provided.
pub(crate) fn render_selectable_highlighted_text(
    item_id: Option<&str>,
    text: &str,
    default_color: Hsla,
    highlighted_terms: &HashSet<String>,
    theme: &GpuiTheme,
    selectable: Option<&SelectableTextContext>,
    full_width: bool,
) -> AnyElement {
    let display_text = normalize_display_newlines(text);
    let segments =
        build_highlighted_segments(&display_text, default_color, highlighted_terms, theme);
    if segments.is_empty() {
        return div().into_any_element();
    }

    let sel_range = match (item_id, selectable) {
        (Some(id), Some(ctx)) => ctx.range_for(id),
        _ => None,
    };
    let (full_text, highlights) =
        merge_selection_highlight(segments, sel_range, theme.selection.bg);
    if full_text.is_empty() {
        return div().into_any_element();
    }

    let styled = StyledText::new(full_text.clone()).with_highlights(highlights);
    let Some((id, sel_ctx)) = item_id.zip(selectable) else {
        return styled.into_any_element();
    };

    let layout = styled.layout().clone();
    let layouts = Rc::clone(&sel_ctx.layouts);
    let id_for_layout = id.to_string();
    let layout_commit_hook = canvas(
        move |_bounds, _window, _cx| {
            layouts
                .borrow_mut()
                .insert(id_for_layout.clone(), layout.clone());
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0();

    let id_for_click = id.to_string();
    let text_for_click = full_text;
    let on_pointer_down = Rc::clone(&sel_ctx.on_pointer_down);

    let mut wrapper = div()
        .relative()
        .max_w_full()
        .cursor(gpui::CursorStyle::IBeam)
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            on_pointer_down(
                id_for_click.clone(),
                text_for_click.clone(),
                event.position,
                event.click_count,
                event.modifiers.shift,
                window,
                cx,
            );
        })
        .child(styled)
        .child(layout_commit_hook);

    if full_width {
        wrapper = wrapper.w_full();
    }

    wrapper.into_any_element()
}

fn value_color_for_kv(value: &str, is_null: bool, theme: &GpuiTheme) -> Hsla {
    if is_null {
        return theme.text.muted;
    }
    let trimmed = value.trim();
    if trimmed == "true" || trimmed == "false" {
        return theme.status.warning;
    }
    if !trimmed.is_empty() && trimmed.parse::<f64>().is_ok() {
        return theme.status.info;
    }
    theme.text.primary
}

/// Renders a single metadata field (e.g. Timestamp, Level) with muted key and styled value.
pub fn render_meta_field(label: &str, value: &str, theme: &GpuiTheme) -> AnyElement {
    let empty_terms = HashSet::new();
    render_meta_field_interactive(
        label,
        value,
        theme.text.primary,
        &empty_terms,
        theme,
        None,
        None,
    )
}

/// Renders an interactive metadata field supporting custom value color, highlights,
/// manual text selection (both key and value), and right-click menu.
pub fn render_meta_field_interactive(
    label: &str,
    value: &str,
    value_color: Hsla,
    highlighted_terms: &HashSet<String>,
    theme: &GpuiTheme,
    on_context_menu: Option<FieldContextMenuOpenCallback>,
    selectable: Option<&SelectableTextContext>,
) -> AnyElement {
    let hover_bg = theme.surfaces.surface0;
    let empty_terms = HashSet::new();
    let key_item_id = format!("detail-meta-key-{label}");
    let val_item_id = format!("detail-meta-val-{label}");

    let key_with_colon = format!("{label}:");

    let mut row = div()
        .id(SharedString::from(format!("detail-meta-{label}")))
        .w_full()
        .min_w_0()
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(3.0))
        .flex()
        .flex_wrap()
        .items_start()
        .gap_x(px(6.0))
        .gap_y(px(2.0))
        .text_size(ui_rem(14.0))
        .hover(move |s| s.bg(hover_bg))
        .child(
            div()
                .flex_shrink_0()
                .max_w_full()
                .text_color(theme.text.muted)
                .child(render_selectable_highlighted_text(
                    Some(key_item_id.as_str()),
                    &key_with_colon,
                    theme.text.muted,
                    &empty_terms,
                    theme,
                    selectable,
                    false,
                )),
        )
        .child(
            div()
                .max_w_full()
                .min_w_0()
                .font_buffer()
                .text_color(value_color)
                .child(render_selectable_highlighted_text(
                    Some(val_item_id.as_str()),
                    value,
                    value_color,
                    highlighted_terms,
                    theme,
                    selectable,
                    false,
                )),
        );

    if let Some(cb) = on_context_menu {
        let key_owned = label.to_string();
        let val_owned = value.to_string();
        row = row.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            cb(
                OpenFieldContextMenu {
                    key: key_owned.clone(),
                    value: val_owned.clone(),
                    selected_text: None,
                    anchor_x: f32::from(event.position.x),
                    anchor_y: f32::from(event.position.y),
                },
                window,
                cx,
            );
        });
    }

    row.into_any_element()
}

/// Renders a parsed key-value field with syntax coloring and muted null badge when `is_null`.
pub fn render_kv_field(key: &str, value: &str, is_null: bool, theme: &GpuiTheme) -> AnyElement {
    let empty_terms = HashSet::new();
    render_kv_field_interactive(key, value, is_null, &empty_terms, theme, None, None)
}

/// Renders an interactive parsed key-value field with value color coding, null badge,
/// manual text selection (both key and value), and context menu.
pub fn render_kv_field_interactive(
    key: &str,
    value: &str,
    is_null: bool,
    highlighted_terms: &HashSet<String>,
    theme: &GpuiTheme,
    on_context_menu: Option<FieldContextMenuOpenCallback>,
    selectable: Option<&SelectableTextContext>,
) -> AnyElement {
    let hover_bg = theme.surfaces.surface0;
    let val_color = value_color_for_kv(value, is_null, theme);
    let empty_terms = HashSet::new();
    let key_item_id = format!("detail-kv-key-{key}");
    let val_item_id = format!("detail-kv-val-{key}");

    let value_el = if is_null {
        div()
            .px(px(5.0))
            .py(px(1.0))
            .rounded(px(3.0))
            .bg(theme.surfaces.surface0)
            .border_1()
            .border_color(theme.borders.border_subtle)
            .text_size(ui_rem(12.0))
            .text_color(theme.text.muted)
            .child(render_selectable_highlighted_text(
                Some(val_item_id.as_str()),
                "null",
                theme.text.muted,
                &empty_terms,
                theme,
                selectable,
                false,
            ))
            .into_any_element()
    } else {
        div()
            .max_w_full()
            .min_w_0()
            .font_buffer()
            .text_color(val_color)
            .child(render_selectable_highlighted_text(
                Some(val_item_id.as_str()),
                value,
                val_color,
                highlighted_terms,
                theme,
                selectable,
                false,
            ))
            .into_any_element()
    };

    let key_with_colon = format!("{key}:");

    let mut row = div()
        .id(SharedString::from(format!("detail-kv-{key}")))
        .w_full()
        .min_w_0()
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(3.0))
        .flex()
        .flex_wrap()
        .items_start()
        .gap_x(px(6.0))
        .gap_y(px(2.0))
        .text_size(ui_rem(14.0))
        .hover(move |s| s.bg(hover_bg))
        .child(
            div()
                .flex_shrink_0()
                .max_w_full()
                .font_buffer()
                .text_color(theme.text.accent)
                .child(render_selectable_highlighted_text(
                    Some(key_item_id.as_str()),
                    &key_with_colon,
                    theme.text.accent,
                    &empty_terms,
                    theme,
                    selectable,
                    false,
                )),
        )
        .child(value_el);

    if let Some(cb) = on_context_menu {
        let key_owned = key.to_string();
        let val_owned = if is_null {
            "null".to_string()
        } else {
            value.to_string()
        };
        row = row.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            cb(
                OpenFieldContextMenu {
                    key: key_owned.clone(),
                    value: val_owned.clone(),
                    selected_text: None,
                    anchor_x: f32::from(event.position.x),
                    anchor_y: f32::from(event.position.y),
                },
                window,
                cx,
            );
        });
    }

    row.into_any_element()
}

/// Renders the floating Detail Inspector field context menu popover.
pub fn render_field_context_menu_interactive(
    menu: &OpenFieldContextMenu,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    on_action: Option<FieldMenuActionCallback>,
    on_copy: Option<FieldMenuCopyCallback>,
    on_dismiss: Option<FieldMenuDismissCallback>,
) -> AnyElement {
    let items = build_field_context_menu_items_with_selection(
        &menu.key,
        &menu.value,
        menu.selected_text.as_deref(),
    );
    if items.is_empty() {
        return div().into_any_element();
    }

    let est_height = (items.len() as f32 * FIELD_MENU_ITEM_HEIGHT + 20.0).min(280.0);
    let mut popover =
        PopoverContainer::new("detail-field-context-menu", menu.anchor_x, menu.anchor_y)
            .width(FIELD_MENU_WIDTH)
            .max_height(est_height);
    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    let mut list = div().flex().flex_col().w_full();
    for (idx, item) in items.iter().enumerate() {
        let mut row = ListItem::new(format!("detail-field-ctx-{idx}")).child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(theme.text.primary)
                .child(item.label.clone()),
        );

        if let Some(action) = item.action.clone() {
            if let Some(ref cb) = on_action {
                let cb = Rc::clone(cb);
                row = row.on_mouse_down(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(action.clone(), window, cx);
                });
            }
        } else if let Some(copy_val) = item.copy_value.clone() {
            if let Some(ref cb) = on_copy {
                let cb = Rc::clone(cb);
                row = row.on_mouse_down(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(copy_val.clone(), window, cx);
                });
            }
        }

        list = list.child(row.render(theme));
    }

    popover.render(theme, list.into_any_element())
}
