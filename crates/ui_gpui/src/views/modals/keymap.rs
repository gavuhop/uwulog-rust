//! Pure GPUI Zed-style Keymap editor modal (Stage 5).

use super::key_customizer::{
    apply_customizer_binding, render_key_customizer_popup_interactive, KeyCustomizerCallbacks,
    KeyCustomizerState,
};
use crate::components::ui::{
    AppButton, ButtonVariant, IconButton, ModalContainer, TextInput, TextInputEntity,
    TextInputEvent, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    div, px, AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::collections::HashSet;
use std::rc::Rc;
use uwu_core_keymap::{format_key, Key, KeyAction, KeyContext, KeymapManager, Keystroke};
use uwu_icons::IconName;

/// Mutable modal state for the Zed-style Keyboard Shortcuts editor.
#[derive(Debug, Clone)]
pub struct KeymapModalState {
    pub draft: KeymapManager,
    pub search_query: String,
    pub selected_context: Option<KeyContext>,
    pub search_recording: bool,
    pub customizer: Option<KeyCustomizerState>,
}

impl KeymapModalState {
    pub fn new(current_manager: &KeymapManager) -> Self {
        Self {
            draft: current_manager.clone(),
            search_query: String::new(),
            selected_context: None,
            search_recording: false,
            customizer: None,
        }
    }

    pub fn open_customizer(
        &mut self,
        action: KeyAction,
        context: KeyContext,
        keystroke: Option<Keystroke>,
    ) {
        self.search_recording = false;
        self.customizer = Some(KeyCustomizerState::new(action, context, keystroke));
    }

    pub fn close_customizer(&mut self) {
        self.customizer = None;
    }
}

/// Single row displayed in the Zed-style Keymap bindings table.
#[derive(Debug, Clone)]
pub struct DisplayRow {
    pub action: KeyAction,
    pub arguments: &'static str,
    pub keystroke: Option<Keystroke>,
    pub context: KeyContext,
    pub is_user: bool,
}

/// Callback invoked when the user clicks to edit a binding row.
pub type KeymapEditRowCallback =
    Rc<dyn Fn(KeyAction, KeyContext, Option<Keystroke>, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user resets a single binding to its factory default.
pub type KeymapResetRowCallback =
    Rc<dyn Fn(KeyAction, KeyContext, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user removes/unbinds a binding row.
pub type KeymapRemoveRowCallback =
    Rc<dyn Fn(KeyAction, KeyContext, Option<Keystroke>, &mut Window, &mut App) + 'static>;
/// Callback invoked when selecting a context filter pill (`None` = All).
pub type KeymapContextFilterCallback =
    Rc<dyn Fn(Option<KeyContext>, &mut Window, &mut App) + 'static>;
/// Simple action callback for search clear, record toggle, reset all, save, or cancel.
pub type KeymapModalActionCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_keymap_modal_interactive`].
#[derive(Default)]
pub struct KeymapModalCallbacks {
    pub on_search_paint: Option<TextInputPaintHandler>,
    pub search_input_entity: Option<gpui::Entity<TextInputEntity>>,
    pub on_focus_search: Option<KeymapModalActionCallback>,
    pub on_clear_search: Option<KeymapModalActionCallback>,
    pub on_toggle_record_search: Option<KeymapModalActionCallback>,
    pub on_select_context_filter: Option<KeymapContextFilterCallback>,
    pub on_edit_row: Option<KeymapEditRowCallback>,
    pub on_reset_row: Option<KeymapResetRowCallback>,
    pub on_remove_row: Option<KeymapRemoveRowCallback>,
    pub on_reset_all: Option<KeymapModalActionCallback>,
    pub on_save: Option<KeymapModalActionCallback>,
    pub on_cancel: Option<KeymapModalActionCallback>,
}

/// Returns the natural default [`KeyContext`] for actions that currently have no bindings.
pub fn default_context_for_action(action: &KeyAction) -> KeyContext {
    match action {
        KeyAction::CommitSearch | KeyAction::ClearSearch => KeyContext::SearchInput,
        KeyAction::SelectNext | KeyAction::SelectPrev | KeyAction::ConfirmSelection => {
            KeyContext::Autocomplete
        }
        KeyAction::Back | KeyAction::TabComplete => KeyContext::RemoteServers,
        _ => KeyContext::Global,
    }
}

/// Collects all non-`Unbind` bindings from `draft` plus unbound natural-context actions,
/// sorted by humanized action name then context path, and filtered by `search_query`.
pub fn collect_display_rows(draft: &KeymapManager, search_query: &str) -> Vec<DisplayRow> {
    let default_mgr = KeymapManager::new();
    let mut rows = Vec::new();
    let mut actions_with_bindings: HashSet<(KeyAction, KeyContext)> = HashSet::new();

    // 1. Collect all active non-Unbind bindings from draft
    for b in draft.bindings() {
        if b.action == KeyAction::Unbind {
            continue;
        }
        actions_with_bindings.insert((b.action.clone(), b.context.clone()));

        let default_keys = default_mgr.keystrokes_for_action(&b.action, &b.context);
        let is_user = !default_keys.contains(&b.keystroke);

        rows.push(DisplayRow {
            action: b.action.clone(),
            arguments: "",
            keystroke: Some(b.keystroke),
            context: b.context.clone(),
            is_user,
        });
    }

    // 2. Append any bindable actions lacking a binding in their natural context
    for action in KeyAction::all() {
        if *action == KeyAction::Unbind {
            continue;
        }
        let natural_ctx = default_context_for_action(action);
        if !actions_with_bindings.contains(&(action.clone(), natural_ctx.clone())) {
            rows.push(DisplayRow {
                action: action.clone(),
                arguments: "",
                keystroke: None,
                context: natural_ctx,
                is_user: false,
            });
        }
    }

    // 3. Sort deterministically by humanized action name then context display path
    rows.sort_by(|a, b| {
        let a_str = humanize_action_name(&a.action);
        let b_str = humanize_action_name(&b.action);
        a_str
            .cmp(&b_str)
            .then_with(|| a.context.display_path().cmp(b.context.display_path()))
    });

    // 4. Filter by search_query (action name, display name, description, context, keystroke, source)
    let raw_query = search_query.trim();
    let query = raw_query
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw_query)
        .trim()
        .to_lowercase();

    if !query.is_empty() {
        rows.retain(|r| {
            let action_name = humanize_action_name(&r.action).to_lowercase();
            let display_name = r.action.display_name().to_lowercase();
            let desc = r.action.description().to_lowercase();
            let ctx_str = format_context_path(&r.context).to_lowercase();
            let ks_str = r
                .keystroke
                .as_ref()
                .map(format_keystroke_zed)
                .unwrap_or_default()
                .to_lowercase();
            let source_str = if r.is_user { "user" } else { "default" };

            action_name.contains(&query)
                || display_name.contains(&query)
                || desc.contains(&query)
                || ctx_str.contains(&query)
                || ks_str.contains(&query)
                || source_str.contains(&query)
        });
    }

    rows
}

/// Formats a [`Keystroke`] in Zed style (`Ctrl-Alt-Shift-Cmd-Key`, e.g. `Ctrl-Shift-K`, `PageDown`, `Ctrl-=`).
pub fn format_keystroke_zed(ks: &Keystroke) -> String {
    let mut parts = Vec::new();
    if ks.ctrl {
        parts.push("Ctrl");
    }
    if ks.alt {
        parts.push("Alt");
    }
    if ks.shift {
        parts.push("Shift");
    }
    if ks.mac_cmd {
        parts.push("Cmd");
    }

    let key_str = match ks.key {
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        Key::Enter => "Enter",
        Key::Escape => "Escape",
        Key::Tab => "Tab",
        Key::Space => "Space",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::Equals => "=",
        Key::Plus => "+",
        Key::Minus => "-",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        _ => format_key(ks.key),
    };
    parts.push(key_str);
    parts.join("-")
}

/// Splits a formatted Zed keystroke string (e.g. `"Ctrl-Shift-K"`, `"Ctrl--"`, `"Enter"`)
/// into individual keycap tokens for pill rendering.
fn keycap_parts(ks: &Keystroke) -> Vec<&'static str> {
    let mut parts = Vec::with_capacity(5);
    if ks.ctrl {
        parts.push("Ctrl");
    }
    if ks.alt {
        parts.push("Alt");
    }
    if ks.shift {
        parts.push("Shift");
    }
    if ks.mac_cmd {
        parts.push("Cmd");
    }
    let key_str = match ks.key {
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::Enter => "Enter",
        Key::Escape => "Esc",
        Key::Tab => "Tab",
        Key::Space => "Space",
        Key::Backspace => "⌫",
        Key::Delete => "Del",
        Key::Insert => "Ins",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PgUp",
        Key::PageDown => "PgDn",
        Key::Equals => "=",
        Key::Plus => "+",
        Key::Minus => "-",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        _ => format_key(ks.key),
    };
    parts.push(key_str);
    parts
}

/// Renders Zed-style monospace keycap chips for a keybinding row.
fn render_keycaps(keystroke: Option<&Keystroke>, theme: &GpuiTheme) -> AnyElement {
    let Some(ks) = keystroke else {
        return div()
            .text_ui_sm()
            .text_color(theme.text.muted)
            .child("Unbound")
            .into_any_element();
    };

    let mut strip = div().flex().items_center().gap(px(3.0));
    for part in keycap_parts(ks) {
        strip = strip.child(
            div()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(theme.surfaces.surface0)
                .border_1()
                .border_color(theme.borders.border_subtle)
                .font_buffer()
                .text_ui_sm()
                .ui_label_line_height()
                .text_color(theme.text.primary)
                .child(part),
        );
    }
    strip.into_any_element()
}

/// Converts a [`KeyAction`] to its Zed-style humanized name (e.g. `"window: open keymap modal"`).
pub fn humanize_action_name(action: &KeyAction) -> String {
    action.humanized_name()
}

/// Returns the hierarchical Zed-style display path for a [`KeyContext`].
pub fn format_context_path(context: &KeyContext) -> &str {
    context.display_path()
}

/// Renders the stateless Zed-style Keymap editor modal (used for tests and fallback overlays).
pub fn render_keymap_modal(state: &KeymapModalState, theme: &GpuiTheme) -> AnyElement {
    let search_input = TextInputState::new(state.search_query.clone());
    render_keymap_modal_interactive(
        state,
        &search_input,
        false,
        None,
        theme,
        KeymapModalCallbacks::default(),
    )
}

/// Renders the interactive Zed-style Keymap editor modal with search bar, Record Keystroke
/// filter toggle, context filter pills, scrollable bindings table, and Reset/Cancel/Save footer.
pub fn render_keymap_modal_interactive(
    state: &KeymapModalState,
    search_input: &TextInputState,
    search_focused: bool,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    callbacks: KeymapModalCallbacks,
) -> AnyElement {
    let hint_text = if state.search_recording {
        "Recording keys... (Press any shortcut or Esc to cancel)"
    } else {
        "Type to search keybindings (e.g. 'zoom', 'search', 'Ctrl-F')..."
    };

    let mut search_box = TextInput::new("keymap-modal-search-input")
        .placeholder(hint_text)
        .leading_icon(IconName::MagnifyingGlass)
        .bordered()
        .height(26.0);
    if let Some(ref cb) = callbacks.on_focus_search {
        let cb = Rc::clone(cb);
        search_box = search_box.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }
    if let Some(paint_cb) = callbacks.on_search_paint {
        search_box = search_box.on_paint(paint_cb);
    }

    let search_el = if let Some(entity) = callbacks.search_input_entity {
        entity.into_any_element()
    } else {
        search_box.render(
            search_input,
            search_focused && !state.search_recording && state.customizer.is_none(),
            theme,
        )
    };

    let mut search_row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(search_el);

    if !state.search_query.is_empty() {
        let mut clear_btn =
            IconButton::new("keymap-modal-clear-search", IconName::Close).size(24.0);
        if let Some(ref cb) = callbacks.on_clear_search {
            let cb = Rc::clone(cb);
            clear_btn = clear_btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(window, cx);
            });
        }
        search_row = search_row.child(clear_btn.render(theme));
    }

    let mut record_btn = AppButton::new("keymap-modal-record-search")
        .label(if state.search_recording {
            "Recording..."
        } else {
            "Record Keys"
        })
        .icon(IconName::Terminal)
        .small()
        .variant(if state.search_recording {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Default
        });
    if let Some(ref cb) = callbacks.on_toggle_record_search {
        let cb = Rc::clone(cb);
        record_btn = record_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }
    search_row = search_row.child(record_btn.render(theme));

    // Context filter pills
    let context_options: [(Option<KeyContext>, &str); 7] = [
        (None, "All"),
        (Some(KeyContext::Global), "Global"),
        (Some(KeyContext::Table), "Table"),
        (Some(KeyContext::SearchInput), "Search"),
        (Some(KeyContext::Autocomplete), "Autocomplete"),
        (Some(KeyContext::Modal), "Modal"),
        (Some(KeyContext::RemoteServers), "Remote"),
    ];

    let mut pills_row = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.0));
    for (idx, (ctx_opt, label)) in context_options.iter().enumerate() {
        let is_selected = state.selected_context == *ctx_opt;
        let mut pill = AppButton::new(format!("keymap-ctx-pill-{idx}"))
            .label(*label)
            .small()
            .variant(if is_selected {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Ghost
            });
        if let Some(ref cb) = callbacks.on_select_context_filter {
            let cb = Rc::clone(cb);
            let target = ctx_opt.clone();
            pill = pill.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(target.clone(), window, cx);
            });
        }
        pills_row = pills_row.child(pill.render(theme));
    }

    // Filtered rows
    let mut rows = collect_display_rows(&state.draft, &state.search_query);
    if let Some(ref ctx_filter) = state.selected_context {
        rows.retain(|r| &r.context == ctx_filter);
    }

    // Table header
    let table_header = div()
        .w_full()
        .h(ui_rem(24.0))
        .px(px(8.0))
        .bg(theme.surfaces.surface0)
        .border_b_1()
        .border_color(theme.borders.border_subtle)
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_ui_sm()
        .text_color(theme.text.muted)
        .child(div().w(px(240.0)).flex_shrink_0().child("Action"))
        .child(div().w(px(145.0)).flex_shrink_0().child("Keystrokes"))
        .child(div().flex_1().min_w_0().child("Context"))
        .child(div().w(px(62.0)).flex_shrink_0().child("Source"))
        .child(div().w(px(56.0)).flex_shrink_0().text_right().child("Edit"));

    let table_max_h = viewport_size
        .map(|(_, vh)| (vh - 270.0).clamp(120.0, 360.0))
        .unwrap_or(360.0);

    let hover_bg = theme.log.row_hover;
    let mut table_body = div()
        .id("keymap-modal-table-scroll")
        .w_full()
        .max_h(px(table_max_h))
        .overflow_y_scroll()
        .flex()
        .flex_col();

    if rows.is_empty() {
        table_body = table_body.child(
            div()
                .w_full()
                .py(px(24.0))
                .text_center()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child("No keybindings matching your search."),
        );
    } else {
        for (idx, item) in rows.iter().enumerate() {
            let zebra_bg = if idx % 2 == 1 {
                theme.surfaces.mantle
            } else {
                theme.surfaces.base
            };
            let action_label = humanize_action_name(&item.action);
            let ctx_label = format_context_path(&item.context).to_string();
            let source_badge = if item.is_user {
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .bg(theme.log.row_selected)
                    .text_ui_sm()
                    .text_color(theme.text.accent)
                    .child("User")
                    .into_any_element()
            } else {
                div()
                    .text_ui_sm()
                    .text_color(theme.text.muted)
                    .child("Default")
                    .into_any_element()
            };

            let mut actions_slot = div()
                .id(SharedString::from(format!("keymap-row-actions-{idx}")))
                .w(px(56.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                });

            let mut edit_btn = IconButton::new(format!("keymap-row-edit-{idx}"), IconName::Pencil)
                .size(20.0)
                .variant(ButtonVariant::Ghost);
            if let Some(ref edit_cb) = callbacks.on_edit_row {
                let edit_cb = Rc::clone(edit_cb);
                let act = item.action.clone();
                let ctx = item.context.clone();
                let ks = item.keystroke;
                edit_btn = edit_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    edit_cb(act.clone(), ctx.clone(), ks, window, cx);
                });
            }
            actions_slot = actions_slot.child(edit_btn.render(theme));

            if item.is_user {
                let mut reset_btn =
                    IconButton::new(format!("keymap-row-reset-{idx}"), IconName::Restart)
                        .size(20.0)
                        .variant(ButtonVariant::Ghost);
                if let Some(ref reset_cb) = callbacks.on_reset_row {
                    let reset_cb = Rc::clone(reset_cb);
                    let act = item.action.clone();
                    let ctx = item.context.clone();
                    reset_btn = reset_btn.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        reset_cb(act.clone(), ctx.clone(), window, cx);
                    });
                }
                actions_slot = actions_slot.child(reset_btn.render(theme));
            } else if item.keystroke.is_some() {
                let mut remove_btn =
                    IconButton::new(format!("keymap-row-remove-{idx}"), IconName::Trash)
                        .size(20.0)
                        .variant(ButtonVariant::Ghost);
                if let Some(ref remove_cb) = callbacks.on_remove_row {
                    let remove_cb = Rc::clone(remove_cb);
                    let act = item.action.clone();
                    let ctx = item.context.clone();
                    let ks = item.keystroke;
                    remove_btn = remove_btn.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        remove_cb(act.clone(), ctx.clone(), ks, window, cx);
                    });
                }
                actions_slot = actions_slot.child(remove_btn.render(theme));
            }

            let mut row = div()
                .id(SharedString::from(format!("keymap-modal-row-{idx}")))
                .w_full()
                .h(ui_rem(28.0))
                .px(px(8.0))
                .bg(zebra_bg)
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .child(
                    div()
                        .w(px(240.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_ui()
                        .text_color(theme.text.primary)
                        .child(action_label),
                )
                .child(
                    div()
                        .w(px(145.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .child(render_keycaps(item.keystroke.as_ref(), theme)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_ui_sm()
                        .text_color(theme.text.muted)
                        .child(ctx_label),
                )
                .child(
                    div()
                        .w(px(62.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .child(source_badge),
                )
                .child(actions_slot);

            if let Some(ref edit_cb) = callbacks.on_edit_row {
                let edit_cb = Rc::clone(edit_cb);
                let act = item.action.clone();
                let ctx = item.context.clone();
                let ks = item.keystroke;
                row = row.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    edit_cb(act.clone(), ctx.clone(), ks, window, cx);
                });
            }

            table_body = table_body.child(row);
        }
    }

    let table_box = div()
        .w_full()
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.borders.border_subtle)
        .bg(theme.surfaces.base)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(table_header)
        .child(table_body);

    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(search_row)
        .child(pills_row)
        .child(table_box)
        .into_any_element();

    let mut reset_all_btn = AppButton::new("keymap-modal-reset-all")
        .label("Reset All Defaults")
        .icon(IconName::Restart)
        .variant(ButtonVariant::Default);
    if let Some(ref cb) = callbacks.on_reset_all {
        let cb = Rc::clone(cb);
        reset_all_btn = reset_all_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut cancel_btn = AppButton::new("keymap-modal-cancel")
        .label("Cancel")
        .variant(ButtonVariant::Default);
    if let Some(ref cb) = callbacks.on_cancel {
        let cb = Rc::clone(cb);
        cancel_btn = cancel_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut save_btn = AppButton::new("keymap-modal-save")
        .label("Save & Apply")
        .icon(IconName::Check)
        .variant(ButtonVariant::Success);
    if let Some(ref cb) = callbacks.on_save {
        let cb = Rc::clone(cb);
        save_btn = save_btn.on_click(move |_, window, cx| {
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
        .child(reset_all_btn.render(theme))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(cancel_btn.render(theme))
                .child(save_btn.render(theme)),
        )
        .into_any_element();

    let mut modal = ModalContainer::new("keymap-modal-window", "Keyboard Shortcuts")
        .subtitle("Click any shortcut to customize keystrokes and context")
        .width(820.0)
        .max_height(640.0);
    if let Some((vw, vh)) = viewport_size {
        modal = modal.viewport_size(vw, vh);
    }
    if let Some(cb) = callbacks.on_cancel {
        modal = modal.on_dismiss(move |window, cx| cb(window, cx));
    }

    modal.render(theme, body, Some(footer))
}

/// Events emitted by [`KeymapModal`].
#[derive(Debug, Clone)]
pub enum KeymapModalEvent {
    Save(Box<KeymapManager>),
    Cancel,
}

/// Independent GPUI Entity for the Zed-style Keyboard Shortcuts editor modal.
pub struct KeymapModal {
    state: KeymapModalState,
    search_input: Entity<TextInputEntity>,
    customizer_context_input: Entity<TextInputEntity>,
    customizer_context_focused: bool,
    keymap: KeymapManager,
    theme: GpuiTheme,
    focus_handle: FocusHandle,
}

impl KeymapModal {
    pub fn new(current_manager: &KeymapManager, theme: GpuiTheme, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| {
            TextInputEntity::new("keymap-modal-search-input", theme.clone(), cx)
                .with_placeholder("Type to search keybindings (e.g. 'zoom', 'search', 'Ctrl-F')...")
                .with_leading_icon(IconName::MagnifyingGlass)
                .with_bordered(true)
                .with_height(26.0)
        });
        cx.subscribe(&search_input, |this, _entity, event, cx| match event {
            TextInputEvent::Changed(query) => {
                this.state.search_query = query.clone();
                cx.notify();
            }
            TextInputEvent::Focused => {
                this.state.search_recording = false;
                this.customizer_context_focused = false;
                cx.notify();
            }
        })
        .detach();

        let customizer_context_input = cx.new(|cx| {
            TextInputEntity::new("key-customizer-context-input", theme.clone(), cx)
                .with_placeholder("e.g. Workspace > Table")
                .with_bordered(true)
                .with_height(28.0)
        });
        cx.subscribe(
            &customizer_context_input,
            |this, _entity, event, cx| match event {
                TextInputEvent::Changed(text) => {
                    if let Some(ref mut cust) = this.state.customizer {
                        cust.context_text = text.clone();
                    }
                    cx.notify();
                }
                TextInputEvent::Focused => {
                    if let Some(ref mut cust) = this.state.customizer {
                        cust.is_recording_keystroke = false;
                    }
                    this.customizer_context_focused = true;
                    cx.notify();
                }
            },
        )
        .detach();

        Self {
            state: KeymapModalState::new(current_manager),
            search_input,
            customizer_context_input,
            customizer_context_focused: false,
            keymap: current_manager.clone(),
            theme,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn state(&self) -> &KeymapModalState {
        &self.state
    }

    pub fn set_state(&mut self, state: KeymapModalState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    pub fn active_input_focus_handle(&self, cx: &App) -> FocusHandle {
        if self.state.search_recording {
            self.focus_handle.clone()
        } else if let Some(ref cust) = self.state.customizer {
            if !cust.is_recording_keystroke && self.customizer_context_focused {
                self.customizer_context_input.read(cx).focus_handle(cx)
            } else {
                self.focus_handle.clone()
            }
        } else {
            self.search_input.read(cx).focus_handle(cx)
        }
    }

    pub fn is_focus_handle(&self, handle: &FocusHandle, cx: &App) -> bool {
        self.focus_handle == *handle
            || self.search_input.read(cx).focus_handle(cx) == *handle
            || self.customizer_context_input.read(cx).focus_handle(cx) == *handle
    }

    pub fn update_theme(&mut self, theme: GpuiTheme, cx: &mut Context<Self>) {
        self.theme = theme.clone();
        let t1 = theme.clone();
        self.search_input
            .update(cx, |input, cx| input.set_theme(t1, cx));
        self.customizer_context_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        cx.notify();
    }

    /// Handles `DismissTopLayer` for search recording or the nested customizer popup.
    /// Returns `true` if a sub-layer was dismissed, `false` if the whole modal should close.
    pub fn dismiss_top_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.state.search_recording {
            self.state.search_recording = false;
            cx.notify();
            return true;
        }
        if let Some(ref mut cust) = self.state.customizer {
            if cust.is_recording_keystroke {
                cust.is_recording_keystroke = false;
                cx.notify();
                return true;
            }
            self.state.close_customizer();
            self.customizer_context_focused = false;
            cx.notify();
            return true;
        }
        false
    }

    fn handle_recording_or_customizer_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.state.customizer.is_none() && !self.state.search_recording {
            return false;
        }

        let ks = &event.keystroke;
        let no_mods = !ks.modifiers.control
            && !ks.modifiers.alt
            && !ks.modifiers.shift
            && !ks.modifiers.platform;

        if self.state.search_recording {
            if no_mods && (ks.key == "escape" || ks.key == "enter") {
                self.state.search_recording = false;
                cx.notify();
                cx.stop_propagation();
                return true;
            }
            if let Some(recorded) = Keystroke::from_gpui_keystroke(ks) {
                let formatted = format_keystroke_zed(&recorded);
                self.state.search_query = formatted.clone();
                self.state.search_recording = false;
                self.search_input
                    .update(cx, |input, cx| input.set_text(formatted, cx));
                cx.notify();
            }
            cx.stop_propagation();
            return true;
        }

        let is_recording = self
            .state
            .customizer
            .as_ref()
            .is_some_and(|c| c.is_recording_keystroke);

        if is_recording {
            if no_mods && ks.key == "escape" {
                if let Some(ref mut cust) = self.state.customizer {
                    cust.is_recording_keystroke = false;
                }
                cx.notify();
                cx.stop_propagation();
                return true;
            }
            if let Some(recorded) = Keystroke::from_gpui_keystroke(ks) {
                if let Some(ref mut cust) = self.state.customizer {
                    cust.pending_keystroke = Some(recorded);
                    cust.is_recording_keystroke = false;
                }
                cx.notify();
            }
            cx.stop_propagation();
            return true;
        }

        if no_mods && ks.key == "escape" {
            self.state.close_customizer();
            self.customizer_context_focused = false;
            cx.notify();
            cx.stop_propagation();
            return true;
        }

        if no_mods && ks.key == "enter" {
            if self.customizer_context_focused {
                if let Some(cust) = self.state.customizer.clone() {
                    if apply_customizer_binding(&mut self.state.draft, &cust).is_ok() {
                        self.state.close_customizer();
                        self.customizer_context_focused = false;
                    }
                }
            } else if let Some(ref mut cust) = self.state.customizer {
                cust.is_recording_keystroke = true;
            }
            cx.notify();
            cx.stop_propagation();
            return true;
        }

        if self.customizer_context_focused {
            let has_shortcut_mod =
                ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform;
            if has_shortcut_mod {
                cx.stop_propagation();
            }
            return true;
        }

        cx.stop_propagation();
        true
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handle_recording_or_customizer_key_down(event, cx) {
            return;
        }

        if let Some(action) = self
            .keymap
            .resolve_gpui_keystroke(&event.keystroke, &KeyContext::Modal)
        {
            match action {
                KeyAction::Dismiss => {
                    cx.stop_propagation();
                    cx.emit(KeymapModalEvent::Cancel);
                }
                KeyAction::ConfirmSelection => {
                    cx.stop_propagation();
                    cx.emit(KeymapModalEvent::Save(Box::new(self.state.draft.clone())));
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

impl EventEmitter<KeymapModalEvent> for KeymapModal {}

impl Focusable for KeymapModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for KeymapModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let km_query = self.state.search_query.clone();
        if self.search_input.read(cx).text() != km_query {
            self.search_input
                .update(cx, |input, cx| input.set_text(km_query, cx));
        }
        if let Some(ref cust) = self.state.customizer {
            let ctx_text = cust.context_text.clone();
            if self.customizer_context_input.read(cx).text() != ctx_text {
                self.customizer_context_input
                    .update(cx, |input, cx| input.set_text(ctx_text, cx));
            }
        }

        let vp = window.viewport_size();
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let search_ime_active = !self.state.search_recording && self.state.customizer.is_none();
        let search_fallback = self.search_input.read(cx).state().clone();

        let weak_focus = cx.entity().downgrade();
        let weak_clear = cx.entity().downgrade();
        let weak_rec = cx.entity().downgrade();
        let weak_ctx = cx.entity().downgrade();
        let weak_edit = cx.entity().downgrade();
        let weak_reset_row = cx.entity().downgrade();
        let weak_remove_row = cx.entity().downgrade();
        let weak_reset_all = cx.entity().downgrade();
        let weak_save = cx.entity().downgrade();
        let weak_cancel = cx.entity().downgrade();

        let keymap_modal_el = render_keymap_modal_interactive(
            &self.state,
            &search_fallback,
            search_ime_active,
            viewport_size,
            &self.theme,
            KeymapModalCallbacks {
                on_search_paint: None,
                search_input_entity: search_ime_active.then(|| self.search_input.clone()),
                on_focus_search: Some(Rc::new(move |_window, cx| {
                    let _ = weak_focus.update(cx, |this, cx| {
                        this.state.search_recording = false;
                        this.customizer_context_focused = false;
                        cx.notify();
                    });
                })),
                on_clear_search: Some(Rc::new(move |_window, cx| {
                    let _ = weak_clear.update(cx, |this, cx| {
                        this.search_input.update(cx, |input, cx| input.clear(cx));
                        this.state.search_query.clear();
                        this.state.search_recording = false;
                        cx.notify();
                    });
                })),
                on_toggle_record_search: Some(Rc::new(move |_window, cx| {
                    let _ = weak_rec.update(cx, |this, cx| {
                        this.state.search_recording = !this.state.search_recording;
                        if this.state.search_recording {
                            this.state.search_query.clear();
                            this.search_input.update(cx, |input, cx| input.clear(cx));
                        }
                        this.state.close_customizer();
                        this.customizer_context_focused = false;
                        cx.notify();
                    });
                })),
                on_select_context_filter: Some(Rc::new(move |ctx_opt, _window, cx| {
                    let _ = weak_ctx.update(cx, |this, cx| {
                        this.state.selected_context = ctx_opt.clone();
                        cx.notify();
                    });
                })),
                on_edit_row: Some(Rc::new(move |action, context, ks, _window, cx| {
                    let _ = weak_edit.update(cx, |this, cx| {
                        this.state
                            .open_customizer(action.clone(), context.clone(), ks);
                        this.customizer_context_input.update(cx, |input, cx| {
                            input.set_text(context.display_path().to_string(), cx);
                        });
                        this.customizer_context_focused = false;
                        cx.notify();
                    });
                })),
                on_reset_row: Some(Rc::new(move |action, context, _window, cx| {
                    let _ = weak_reset_row.update(cx, |this, cx| {
                        let def_keys =
                            KeymapManager::new().keystrokes_for_action(&action, &context);
                        this.state.draft.remove_action_binding(&action, &context);
                        for def_ks in def_keys {
                            this.state.draft.bind_keystroke(
                                def_ks,
                                action.clone(),
                                context.clone(),
                            );
                        }
                        cx.notify();
                    });
                })),
                on_remove_row: Some(Rc::new(move |action, context, ks_opt, _window, cx| {
                    let _ = weak_remove_row.update(cx, |this, cx| {
                        if let Some(ks) = ks_opt {
                            this.state.draft.remove_keystroke(&ks, &context);
                        } else {
                            this.state.draft.remove_action_binding(&action, &context);
                        }
                        cx.notify();
                    });
                })),
                on_reset_all: Some(Rc::new(move |_window, cx| {
                    let _ = weak_reset_all.update(cx, |this, cx| {
                        this.state.draft.clear();
                        this.state.draft.register_defaults();
                        cx.notify();
                    });
                })),
                on_save: Some(Rc::new(move |_window, cx| {
                    let _ = weak_save.update(cx, |this, cx| {
                        cx.emit(KeymapModalEvent::Save(Box::new(this.state.draft.clone())));
                    });
                })),
                on_cancel: Some(Rc::new(move |_window, cx| {
                    let _ = weak_cancel.update(cx, |_this, cx| {
                        cx.emit(KeymapModalEvent::Cancel);
                    });
                })),
            },
        );

        let content = if self.state.customizer.is_some() {
            let weak_c_rec = cx.entity().downgrade();
            let weak_c_clear = cx.entity().downgrade();
            let weak_c_focus = cx.entity().downgrade();
            let weak_c_select_ctx = cx.entity().downgrade();
            let weak_c_filter = cx.entity().downgrade();
            let weak_c_save = cx.entity().downgrade();
            let weak_c_cancel = cx.entity().downgrade();
            let ctx_fallback = self.customizer_context_input.read(cx).state().clone();

            let customizer_el = render_key_customizer_popup_interactive(
                &self.state,
                &ctx_fallback,
                self.customizer_context_focused,
                viewport_size,
                &self.theme,
                KeyCustomizerCallbacks {
                    on_toggle_recording: Some(Rc::new(move |_window, cx| {
                        let _ = weak_c_rec.update(cx, |this, cx| {
                            if let Some(ref mut cust) = this.state.customizer {
                                cust.is_recording_keystroke = !cust.is_recording_keystroke;
                                if cust.is_recording_keystroke {
                                    this.customizer_context_focused = false;
                                }
                            }
                            cx.notify();
                        });
                    })),
                    on_clear_keystroke: Some(Rc::new(move |_window, cx| {
                        let _ = weak_c_clear.update(cx, |this, cx| {
                            if let Some(ref mut cust) = this.state.customizer {
                                cust.pending_keystroke = None;
                                cust.is_recording_keystroke = false;
                            }
                            cx.notify();
                        });
                    })),
                    on_focus_context: Some(Rc::new(move |_window, cx| {
                        let _ = weak_c_focus.update(cx, |this, cx| {
                            if let Some(ref mut cust) = this.state.customizer {
                                cust.is_recording_keystroke = false;
                            }
                            this.customizer_context_focused = true;
                            cx.notify();
                        });
                    })),
                    on_context_paint: None,
                    context_input_entity: Some(self.customizer_context_input.clone()),
                    on_select_context: Some(Rc::new(move |path, _window, cx| {
                        let _ = weak_c_select_ctx.update(cx, |this, cx| {
                            if let Some(ref mut cust) = this.state.customizer {
                                cust.context_text = path.clone();
                                cust.is_recording_keystroke = false;
                            }
                            this.customizer_context_input
                                .update(cx, |input, cx| input.set_text(path, cx));
                            cx.notify();
                        });
                    })),
                    on_filter_conflict_shortcut: Some(Rc::new(move |shortcut, _window, cx| {
                        let _ = weak_c_filter.update(cx, |this, cx| {
                            this.state.search_query = shortcut.clone();
                            this.state.close_customizer();
                            this.search_input
                                .update(cx, |input, cx| input.set_text(shortcut, cx));
                            this.customizer_context_focused = false;
                            cx.notify();
                        });
                    })),
                    on_save: Some(Rc::new(move |_window, cx| {
                        let _ = weak_c_save.update(cx, |this, cx| {
                            if let Some(cust) = this.state.customizer.clone() {
                                if apply_customizer_binding(&mut this.state.draft, &cust).is_ok() {
                                    this.state.close_customizer();
                                    this.customizer_context_focused = false;
                                }
                            }
                            cx.notify();
                        });
                    })),
                    on_cancel: Some(Rc::new(move |_window, cx| {
                        let _ = weak_c_cancel.update(cx, |this, cx| {
                            this.state.close_customizer();
                            this.customizer_context_focused = false;
                            cx.notify();
                        });
                    })),
                },
            );

            div()
                .absolute()
                .inset_0()
                .child(keymap_modal_el)
                .child(customizer_el)
                .into_any_element()
        } else {
            keymap_modal_el
        };

        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus_handle)
            .key_context("Modal")
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn collect_rows_and_zed_formatting_match_expected_contracts() {
        let mgr = KeymapManager::new();
        let rows = collect_display_rows(&mgr, "");
        assert!(rows.len() >= 25);
        assert!(rows.iter().all(|r| r.action != KeyAction::Unbind));

        let ctrl_shift_k = Keystroke {
            key: Key::K,
            ctrl: true,
            alt: false,
            shift: true,
            mac_cmd: false,
        };
        assert_eq!(format_keystroke_zed(&ctrl_shift_k), "Ctrl-Shift-K");
        assert_eq!(
            format_keystroke_zed(&Keystroke::ctrl(Key::Equals)),
            "Ctrl-="
        );
        assert_eq!(format_keystroke_zed(&Keystroke::ctrl(Key::Minus)), "Ctrl--");
        assert_eq!(format_keystroke_zed(&Keystroke::new(Key::Slash)), "/");

        let state = KeymapModalState::new(&mgr);
        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let _el = render_keymap_modal(&state, &theme);
    }
}
