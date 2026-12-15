//! Pure GPUI Keybinding Customizer popup (Stage 5).

use super::keymap::{
    format_context_path, format_keystroke_zed, humanize_action_name, KeymapModalState,
};
use crate::components::ui::{
    AppButton, ButtonVariant, TextInput, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window,
};
use std::rc::Rc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager, Keystroke};
use uwu_icons::{gpui_svg, IconName};

/// State for the floating Keybinding Customizer popup rendered above `KeymapModal`.
#[derive(Debug, Clone)]
pub struct KeyCustomizerState {
    pub action: KeyAction,
    pub original_context: KeyContext,
    pub pending_keystroke: Option<Keystroke>,
    pub is_recording_keystroke: bool,
    pub context_text: String,
    pub context_autocomplete_open: bool,
    pub context_selected_index: usize,
}

impl KeyCustomizerState {
    pub fn new(action: KeyAction, context: KeyContext, keystroke: Option<Keystroke>) -> Self {
        Self {
            action,
            pending_keystroke: keystroke,
            is_recording_keystroke: false,
            context_text: context.display_path().to_string(),
            original_context: context,
            context_autocomplete_open: false,
            context_selected_index: 0,
        }
    }
}

/// Describes a conflicting binding sharing the same `(context, keystroke)` for a different action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeybindingConflict {
    pub action: KeyAction,
    pub context: KeyContext,
    pub keystroke: Keystroke,
}

/// Callback invoked when selecting a suggested context path.
pub type CustomizerSelectContextCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callback invoked when clicking "Filter by shortcut" on a conflict warning.
pub type CustomizerFilterShortcutCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Simple action callback for recording toggle, clear/unbind, focus context, save, or cancel.
pub type CustomizerActionCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_key_customizer_popup_interactive`].
#[derive(Default)]
pub struct KeyCustomizerCallbacks {
    pub on_toggle_recording: Option<CustomizerActionCallback>,
    pub on_clear_keystroke: Option<CustomizerActionCallback>,
    pub on_focus_context: Option<CustomizerActionCallback>,
    pub on_context_paint: Option<TextInputPaintHandler>,
    pub on_select_context: Option<CustomizerSelectContextCallback>,
    pub on_filter_conflict_shortcut: Option<CustomizerFilterShortcutCallback>,
    pub on_save: Option<CustomizerActionCallback>,
    pub on_cancel: Option<CustomizerActionCallback>,
}

/// Finds all bindings in `draft` that share `context` and `keystroke` for a *different*
/// non-`Unbind` action. Self-bindings for `action` are never reported as conflicts.
pub fn find_keybinding_conflicts(
    draft: &KeymapManager,
    action: &KeyAction,
    context: &KeyContext,
    keystroke: &Keystroke,
) -> Vec<KeybindingConflict> {
    draft
        .bindings()
        .iter()
        .filter(|b| {
            b.action != KeyAction::Unbind
                && b.context == *context
                && b.keystroke == *keystroke
                && b.action != *action
        })
        .map(|b| KeybindingConflict {
            action: b.action.clone(),
            context: b.context.clone(),
            keystroke: b.keystroke,
        })
        .collect()
}

/// Validates and applies `customizer` onto `draft`.
/// Removes the old binding if the context changed or if `pending_keystroke` was cleared.
pub fn apply_customizer_binding(
    draft: &mut KeymapManager,
    customizer: &KeyCustomizerState,
) -> Result<(), String> {
    let trimmed_ctx = customizer.context_text.trim();
    let target_ctx = if trimmed_ctx.is_empty() {
        KeyContext::Global
    } else {
        KeyContext::parse_normalized(trimmed_ctx).map_err(|err| err.to_string())?
    };

    if let Some(ks) = customizer.pending_keystroke {
        if target_ctx != customizer.original_context {
            draft.remove_action_binding(&customizer.action, &customizer.original_context);
        }
        draft.bind_keystroke(ks, customizer.action.clone(), target_ctx);
    } else {
        draft.remove_action_binding(&customizer.action, &customizer.original_context);
        if target_ctx != customizer.original_context {
            draft.remove_action_binding(&customizer.action, &target_ctx);
        }
    }

    Ok(())
}

/// Renders the stateless Keybinding Customizer popup when `state.customizer` is active.
pub fn render_key_customizer_popup(state: &KeymapModalState, theme: &GpuiTheme) -> AnyElement {
    let context_input = state
        .customizer
        .as_ref()
        .map(|c| TextInputState::new(c.context_text.clone()))
        .unwrap_or_default();
    render_key_customizer_popup_interactive(
        state,
        &context_input,
        false,
        None,
        theme,
        KeyCustomizerCallbacks::default(),
    )
}

/// Renders the interactive Keybinding Customizer popup layered ABOVE `KeymapModal`.
pub fn render_key_customizer_popup_interactive(
    state: &KeymapModalState,
    context_input: &TextInputState,
    context_focused: bool,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    callbacks: KeyCustomizerCallbacks,
) -> AnyElement {
    let Some(ref customizer) = state.customizer else {
        return div().into_any_element();
    };

    let is_rec = customizer.is_recording_keystroke;
    let trimmed_ctx = customizer.context_text.trim();
    let (syntax_valid, syntax_err, parsed_ctx) = if trimmed_ctx.is_empty() {
        (true, None, KeyContext::Global)
    } else {
        match KeyContext::parse_normalized(trimmed_ctx) {
            Ok(ctx) => (true, None, ctx),
            Err(err) => (false, Some(err.to_string()), KeyContext::new(trimmed_ctx)),
        }
    };

    let conflicts = customizer
        .pending_keystroke
        .as_ref()
        .filter(|_| syntax_valid)
        .map(|ks| find_keybinding_conflicts(&state.draft, &customizer.action, &parsed_ctx, ks))
        .unwrap_or_default();

    let (capture_text, capture_color) = if is_rec {
        (
            "Recording keystroke... (Press chord or Esc)".to_string(),
            theme.text.accent,
        )
    } else if let Some(ref ks) = customizer.pending_keystroke {
        (format_keystroke_zed(ks), theme.text.primary)
    } else {
        ("<none> (unbound)".to_string(), theme.text.muted)
    };

    let capture_border = if is_rec {
        theme.text.accent
    } else {
        theme.borders.border
    };

    let mut capture_box = div()
        .id("key-customizer-capture-box")
        .w_full()
        .h(ui_rem(38.0))
        .px(px(12.0))
        .rounded(px(5.0))
        .bg(theme.surfaces.surface1)
        .border_1()
        .border_color(capture_border)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(ui_rem(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(capture_color)
        .child(capture_text);

    if let Some(ref cb) = callbacks.on_toggle_recording {
        let cb = Rc::clone(cb);
        capture_box = capture_box.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut record_toggle_btn = AppButton::new("key-customizer-record-btn")
        .label(if is_rec {
            "Stop Recording"
        } else {
            "Record Keystroke"
        })
        .icon(if is_rec {
            IconName::Stop
        } else {
            IconName::Play
        })
        .small()
        .variant(if is_rec {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Default
        });
    if let Some(ref cb) = callbacks.on_toggle_recording {
        let cb = Rc::clone(cb);
        record_toggle_btn = record_toggle_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut clear_btn = AppButton::new("key-customizer-clear-btn")
        .label("Clear / Unbind")
        .icon(IconName::Trash)
        .small()
        .variant(ButtonVariant::Ghost);
    if let Some(ref cb) = callbacks.on_clear_keystroke {
        let cb = Rc::clone(cb);
        clear_btn = clear_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let keystroke_controls = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(record_toggle_btn.render(theme))
        .child(clear_btn.render(theme));

    // Context input + quick built-in context pills
    let mut ctx_input_el = TextInput::new("key-customizer-context-input")
        .placeholder("e.g. Workspace > Table")
        .bordered()
        .height(28.0);
    if let Some(ref cb) = callbacks.on_focus_context {
        let cb = Rc::clone(cb);
        ctx_input_el = ctx_input_el.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }
    if context_focused {
        if let Some(paint_cb) = callbacks.on_context_paint {
            ctx_input_el = ctx_input_el.on_paint(paint_cb);
        }
    }

    let mut ctx_pills = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.0));
    for (idx, ctx) in KeyContext::all().iter().enumerate() {
        let path = ctx.display_path();
        let active = syntax_valid && parsed_ctx == *ctx;
        let mut pill = AppButton::new(format!("key-customizer-ctx-opt-{idx}"))
            .label(ctx.as_str())
            .small()
            .variant(if active {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Ghost
            });
        if let Some(ref cb) = callbacks.on_select_context {
            let cb = Rc::clone(cb);
            let target = path.to_string();
            pill = pill.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(target.clone(), window, cx);
            });
        }
        ctx_pills = ctx_pills.child(pill.render(theme));
    }

    let mut card = div()
        .id("key-customizer-dialog")
        .w(px(viewport_size
            .map(|(vw, _)| 480.0_f32.min((vw - 32.0).max(300.0)))
            .unwrap_or(480.0)))
        .max_w_full()
        .bg(theme.surfaces.surface0)
        .border_1()
        .border_color(theme.borders.border)
        .rounded(px(8.0))
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .text_color(theme.text.primary)
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .occlude()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(ui_rem(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text.primary)
                        .child(humanize_action_name(&customizer.action)),
                )
                .child(
                    div()
                        .text_size(ui_rem(11.5))
                        .text_color(theme.text.muted)
                        .child(customizer.action.description()),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(ui_rem(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text.primary)
                        .child("Edit Keystroke"),
                )
                .child(capture_box)
                .child(keystroke_controls),
        );

    // Inline Conflict Warning Banner when conflicts exist
    if !conflicts.is_empty() {
        let names: Vec<String> = conflicts
            .iter()
            .map(|c| {
                format!(
                    "{} ({})",
                    humanize_action_name(&c.action),
                    format_context_path(&c.context)
                )
            })
            .collect();
        let summary = if conflicts.len() == 1 {
            format!("Conflict with 1 binding: {}", names.join(", "))
        } else {
            format!(
                "Conflict with {} bindings: {}",
                conflicts.len(),
                names.join(", ")
            )
        };

        let mut banner = div()
            .id("key-customizer-conflict-banner")
            .w_full()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(4.0))
            .bg(theme.status.warning_bg)
            .border_1()
            .border_color(theme.status.warning)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        gpui_svg(IconName::AlertTriangle)
                            .size(ui_rem(14.0))
                            .text_color(theme.status.warning)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(ui_rem(11.0))
                            .text_color(theme.status.warning)
                            .child(summary),
                    ),
            );

        if let (Some(ks), Some(ref filter_cb)) = (
            customizer.pending_keystroke,
            callbacks.on_filter_conflict_shortcut,
        ) {
            let filter_cb = Rc::clone(filter_cb);
            let ks_label = format_keystroke_zed(&ks);
            banner = banner.child(
                AppButton::new("key-customizer-view-conflict")
                    .label("View")
                    .small()
                    .variant(ButtonVariant::Ghost)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        filter_cb(ks_label.clone(), window, cx);
                    })
                    .render(theme),
            );
        }

        card = card.child(banner);
    }

    // Context section
    let mut ctx_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(ui_rem(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text.primary)
                .child("Edit Context"),
        )
        .child(div().w_full().flex().child(ctx_input_el.render(
            context_input,
            context_focused && !is_rec,
            theme,
        )))
        .child(ctx_pills);

    if let Some(ref err) = syntax_err {
        ctx_section = ctx_section.child(
            div()
                .text_size(ui_rem(11.0))
                .text_color(theme.status.error)
                .child(format!("Syntax error: {err}")),
        );
    } else if !trimmed_ctx.is_empty() {
        let is_known = parsed_ctx.is_builtin()
            || state
                .draft
                .bindings()
                .iter()
                .any(|b| b.context == parsed_ctx);
        if !is_known {
            ctx_section = ctx_section.child(
                div()
                    .text_size(ui_rem(11.0))
                    .text_color(theme.status.warning)
                    .child("Custom context: won't trigger until a view registers this tag."),
            );
        }
    }

    card = card.child(ctx_section);

    // Footer: Cancel & Save
    let mut cancel_btn = AppButton::new("key-customizer-cancel-btn")
        .label("Cancel")
        .variant(ButtonVariant::Ghost);
    if let Some(ref cb) = callbacks.on_cancel {
        let cb = Rc::clone(cb);
        cancel_btn = cancel_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut save_btn = AppButton::new("key-customizer-save-btn")
        .label("Save")
        .icon(IconName::Check)
        .variant(if syntax_valid {
            ButtonVariant::Success
        } else {
            ButtonVariant::Ghost
        });
    if syntax_valid {
        if let Some(ref cb) = callbacks.on_save {
            let cb = Rc::clone(cb);
            save_btn = save_btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(window, cx);
            });
        }
    }

    card = card.child(
        div()
            .w_full()
            .pt(px(4.0))
            .border_t_1()
            .border_color(theme.borders.border_subtle)
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(cancel_btn.render(theme))
            .child(save_btn.render(theme)),
    );

    let scrim_color = Hsla {
        a: 0.55,
        ..theme.surfaces.crust
    };

    let mut scrim = div()
        .id("key-customizer-scrim")
        .absolute()
        .inset_0()
        .bg(scrim_color)
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .occlude()
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .child(card);

    if let Some(cb) = callbacks.on_cancel {
        scrim = scrim.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    scrim.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_keymap::Key;
    use uwu_ui_core::theme::presets;

    #[test]
    fn conflict_detection_and_apply_binding_handle_rebind_and_unbind() {
        let mut mgr = KeymapManager::new();
        let ctrl_f = Keystroke::ctrl(Key::F);
        let conflicts = find_keybinding_conflicts(
            &mgr,
            &KeyAction::OpenColumnsModal,
            &KeyContext::Global,
            &ctrl_f,
        );
        assert!(conflicts.iter().any(|c| c.action == KeyAction::FocusFilter));
        assert!(find_keybinding_conflicts(
            &mgr,
            &KeyAction::FocusFilter,
            &KeyContext::Global,
            &ctrl_f
        )
        .is_empty());

        let chord = Keystroke {
            key: Key::K,
            ctrl: true,
            alt: false,
            shift: true,
            mac_cmd: false,
        };
        let mut customizer =
            KeyCustomizerState::new(KeyAction::OpenKeymapModal, KeyContext::Global, Some(chord));
        assert!(apply_customizer_binding(&mut mgr, &customizer).is_ok());
        assert!(mgr
            .keystrokes_for_action(&KeyAction::OpenKeymapModal, &KeyContext::Global)
            .contains(&chord));

        // Invalid context fails cleanly
        customizer.context_text = "Workspace > > Invalid".to_string();
        assert!(apply_customizer_binding(&mut mgr, &customizer).is_err());

        // Clear / unbind removes binding
        customizer.context_text = "Global".to_string();
        customizer.pending_keystroke = None;
        assert!(apply_customizer_binding(&mut mgr, &customizer).is_ok());
        assert!(mgr
            .keystrokes_for_action(&KeyAction::OpenKeymapModal, &KeyContext::Global)
            .is_empty());

        let mut modal_state = KeymapModalState::new(&mgr);
        modal_state.open_customizer(KeyAction::OpenKeymapModal, KeyContext::Global, Some(chord));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let _el = render_key_customizer_popup(&modal_state, &theme);
    }
}
