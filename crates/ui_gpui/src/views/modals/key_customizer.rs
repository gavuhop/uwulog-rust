//! Pure GPUI Keybinding Customizer popup (Stage 5).

use super::keymap::{format_context_path, format_keystroke_zed, humanize_action_name, KeymapModal};
use crate::components::ui::{AppButton, ButtonVariant};
use crate::theme::{ui_rem, ActiveTheme};
use gpui::{
    div, px, AnyElement, Context, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled,
};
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

impl KeymapModal {
    /// Renders the interactive Keybinding Customizer popup layered ABOVE `KeymapModal`.
    pub(super) fn render_key_customizer_popup(
        &self,
        viewport_size: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ref customizer) = self.state.customizer else {
            return div().into_any_element();
        };

        let theme = cx.theme().clone();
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
            .map(|ks| {
                find_keybinding_conflicts(&self.state.draft, &customizer.action, &parsed_ctx, ks)
            })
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

        let capture_box = div()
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
            .text_size(ui_rem(14.0))
            .text_color(capture_color)
            .child(capture_text)
            .on_click(cx.listener(|this, _, _window, cx| {
                cx.stop_propagation();
                if let Some(ref mut cust) = this.state.customizer {
                    cust.is_recording_keystroke = !cust.is_recording_keystroke;
                    if cust.is_recording_keystroke {
                        this.customizer_context_focused = false;
                    }
                }
                cx.notify();
            }));

        let record_toggle_btn = AppButton::new("key-customizer-record-btn")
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
            })
            .on_click(cx.listener(|this, _, _window, cx| {
                cx.stop_propagation();
                if let Some(ref mut cust) = this.state.customizer {
                    cust.is_recording_keystroke = !cust.is_recording_keystroke;
                    if cust.is_recording_keystroke {
                        this.customizer_context_focused = false;
                    }
                }
                cx.notify();
            }));

        let clear_btn = AppButton::new("key-customizer-clear-btn")
            .label("Clear / Unbind")
            .icon(IconName::Trash)
            .small()
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, _window, cx| {
                cx.stop_propagation();
                if let Some(ref mut cust) = this.state.customizer {
                    cust.pending_keystroke = None;
                    cust.is_recording_keystroke = false;
                }
                cx.notify();
            }));

        let keystroke_controls = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(record_toggle_btn.render(&theme))
            .child(clear_btn.render(&theme));

        // Quick built-in context pills
        let mut ctx_pills = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0));
        for (idx, ctx) in KeyContext::all().iter().enumerate() {
            let target = ctx.display_path().to_string();
            let active = syntax_valid && parsed_ctx == *ctx;
            let pill = AppButton::new(format!("key-customizer-ctx-opt-{idx}"))
                .label(ctx.as_str())
                .small()
                .variant(if active {
                    ButtonVariant::Selected
                } else {
                    ButtonVariant::Ghost
                })
                .on_click(cx.listener(move |this, _, _window, cx| {
                    cx.stop_propagation();
                    if let Some(ref mut cust) = this.state.customizer {
                        cust.context_text = target.clone();
                        cust.is_recording_keystroke = false;
                    }
                    let path = target.clone();
                    this.customizer_context_input
                        .update(cx, |input, cx| input.set_text(path, cx));
                    cx.notify();
                }));
            ctx_pills = ctx_pills.child(pill.render(&theme));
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
                            .text_color(theme.text.primary)
                            .child(humanize_action_name(&customizer.action)),
                    )
                    .child(
                        div()
                            .text_size(ui_rem(12.0))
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
                            .text_size(ui_rem(14.0))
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
                                .text_size(ui_rem(12.0))
                                .text_color(theme.status.warning)
                                .child(summary),
                        ),
                );

            if let Some(ks) = customizer.pending_keystroke {
                let ks_label = format_keystroke_zed(&ks);
                banner = banner.child(
                    AppButton::new("key-customizer-view-conflict")
                        .label("View")
                        .small()
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.state.search_query = ks_label.clone();
                            this.state.close_customizer();
                            let query = ks_label.clone();
                            this.search_input
                                .update(cx, |input, cx| input.set_text(query, cx));
                            this.customizer_context_focused = false;
                            cx.notify();
                        }))
                        .render(&theme),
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
                    .text_size(ui_rem(14.0))
                    .text_color(theme.text.primary)
                    .child("Edit Context"),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .child(self.customizer_context_input.clone()),
            )
            .child(ctx_pills);

        if let Some(ref err) = syntax_err {
            ctx_section = ctx_section.child(
                div()
                    .text_size(ui_rem(12.0))
                    .text_color(theme.status.error)
                    .child(format!("Syntax error: {err}")),
            );
        } else if !trimmed_ctx.is_empty() {
            let is_known = parsed_ctx.is_builtin()
                || self
                    .state
                    .draft
                    .bindings()
                    .iter()
                    .any(|b| b.context == parsed_ctx);
            if !is_known {
                ctx_section = ctx_section.child(
                    div()
                        .text_size(ui_rem(12.0))
                        .text_color(theme.status.warning)
                        .child("Custom context: won't trigger until a view registers this tag."),
                );
            }
        }

        card = card.child(ctx_section);

        // Footer: Cancel & Save
        let cancel_btn = AppButton::new("key-customizer-cancel-btn")
            .label("Cancel")
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|this, _, _window, cx| {
                cx.stop_propagation();
                this.state.close_customizer();
                this.customizer_context_focused = false;
                cx.notify();
            }));

        let mut save_btn = AppButton::new("key-customizer-save-btn")
            .label("Save")
            .icon(IconName::Check)
            .variant(if syntax_valid {
                ButtonVariant::Success
            } else {
                ButtonVariant::Ghost
            });
        if syntax_valid {
            save_btn = save_btn.on_click(cx.listener(|this, _, _window, cx| {
                cx.stop_propagation();
                if let Some(cust) = this.state.customizer.clone() {
                    if apply_customizer_binding(&mut this.state.draft, &cust).is_ok() {
                        this.state.close_customizer();
                        this.customizer_context_focused = false;
                    }
                }
                cx.notify();
            }));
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
                .child(cancel_btn.render(&theme))
                .child(save_btn.render(&theme)),
        );

        let scrim_color = Hsla {
            a: 0.55,
            ..theme.surfaces.crust
        };

        div()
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _window, cx| {
                    cx.stop_propagation();
                    this.state.close_customizer();
                    this.customizer_context_focused = false;
                    cx.notify();
                }),
            )
            .child(card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::modals::keymap::KeymapModalState;
    use uwu_core_keymap::Key;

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
        assert!(modal_state.customizer.is_some());
    }
}
