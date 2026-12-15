//! Pure GPUI Bottom-Right Toast notification stack.
//!
//! Anchored bottom-right (`16px` from right/bottom edges), newest toast at the bottom
//! pushing older visible toasts upward (`8px` gap), capped at [`MAX_VISIBLE_TOASTS`].

use crate::components::ui::{AppButton, ButtonVariant, IconButton};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window,
};
use std::rc::Rc;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::session::GuiSession;

pub const TOAST_ANCHOR_OFFSET_X: f32 = 16.0;
pub const TOAST_ANCHOR_OFFSET_Y: f32 = 16.0;
pub const TOAST_MAX_WIDTH: f32 = 420.0;
pub const MAX_VISIBLE_TOASTS: usize = 4;

/// Deterministic non-zero ID for session-derived JSON field collision warning toasts.
pub const FIELD_COLLISION_TOAST_ID: u64 = u64::MAX - 1;
/// Deterministic non-zero ID for session-derived RAM buffer overflow warning toasts.
pub const BUFFER_OVERFLOW_TOAST_ID: u64 = u64::MAX - 2;

/// Callback invoked when a toast's action button is clicked.
pub type ToastActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;

/// Callback invoked when a toast's dismiss button is clicked.
pub type ToastDismissCallback = Rc<dyn Fn(u64, ToastDismiss, &mut Window, &mut App) + 'static>;

/// Visual tone controlling icon and border token selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Neutral,
    Success,
    Warning,
    Error,
}

/// Optional action button attached to a toast item.
#[derive(Debug, Clone)]
pub struct ToastAction {
    pub label: String,
    pub variant: ButtonVariant,
    pub action: AppAction,
}

/// Dismissal payload emitted when the user closes a toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastDismiss {
    Action(String),
    BufferOverflow,
    DevContainerSuggest(String),
    Custom(u64),
}

/// Data model for a single notification toast in the bottom-right stack.
#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub icon: IconName,
    pub tone: ToastTone,
    pub title: String,
    pub subtitle: String,
    pub action: Option<ToastAction>,
    pub dismiss: ToastDismiss,
}

/// Manages bottom-right toast stacking (newest at bottom pushing older visible toasts upward).
#[derive(Debug, Default, Clone)]
pub struct ToastStackState {
    items: Vec<ToastItem>,
    next_id: u64,
}

impl ToastStackState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a new toast at the bottom of the stack and returns its unique non-zero ID.
    pub fn push(
        &mut self,
        icon: IconName,
        tone: ToastTone,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        action: Option<ToastAction>,
        dismiss: ToastDismiss,
    ) -> u64 {
        self.next_id = self.next_id.saturating_add(1).max(1);
        let id = self.next_id;
        self.items.push(ToastItem {
            id,
            icon,
            tone,
            title: title.into(),
            subtitle: subtitle.into(),
            action,
            dismiss,
        });
        id
    }

    /// Dismisses the exact toast matching `id` without affecting ordering of remaining toasts.
    pub fn dismiss_by_id(&mut self, id: u64) -> Option<ToastItem> {
        let pos = self.items.iter().position(|t| t.id == id)?;
        Some(self.items.remove(pos))
    }

    /// Returns up to [`MAX_VISIBLE_TOASTS`] visible toasts ordered top-to-bottom
    /// (oldest visible at top, newest at bottom).
    pub fn visible_top_to_bottom(&self) -> &[ToastItem] {
        if self.items.len() > MAX_VISIBLE_TOASTS {
            &self.items[self.items.len() - MAX_VISIBLE_TOASTS..]
        } else {
            &self.items
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Formats a compact collision summary matching the egui oracle.
pub fn format_collision_summary(visible: &[(&str, u64)]) -> String {
    let total_logs: u64 = visible.iter().map(|(_, c)| *c).sum();
    match visible {
        [] => String::new(),
        [(key, count)] => format!(
            "Key '{key}' conflicts with nested path ({count} log{}) — showing latest value",
            if *count == 1 { "" } else { "s" }
        ),
        [(first_key, _), rest @ ..] => format!(
            "Key '{first_key}' (+{} more) conflicts with nested path ({total_logs} logs) — showing latest value",
            rest.len()
        ),
    }
}

/// Builds a JSON key path collision warning toast when the session has active undismissed warnings.
pub fn build_field_collision_toast(session: &GuiSession) -> Option<ToastItem> {
    let visible = session.view.warnings.visible_collisions();
    if visible.is_empty() {
        return None;
    }

    Some(ToastItem {
        id: FIELD_COLLISION_TOAST_ID,
        icon: IconName::AlertTriangle,
        tone: ToastTone::Warning,
        title: "JSON key path collision".to_string(),
        subtitle: format_collision_summary(&visible),
        action: None,
        dismiss: ToastDismiss::Action("DismissFieldWarnings".to_string()),
    })
}

/// Builds a RAM buffer overflow toast when the Arrow engine has spilled batches to disk.
pub fn build_buffer_overflow_toast(session: &GuiSession) -> Option<ToastItem> {
    let spilled = session.session.engine.total_spilled();
    if spilled == 0 || session.view.buffer_overflow_dismissed {
        return None;
    }

    let max_cap = session.session.engine.max_capacity();
    Some(ToastItem {
        id: BUFFER_OVERFLOW_TOAST_ID,
        icon: IconName::AlertTriangle,
        tone: ToastTone::Warning,
        title: "Buffer limit exceeded".to_string(),
        subtitle: format!(
            "Buffer exceeded {} logs — spilling older logs to disk ({} spilled)",
            uwu_ui_core::theme::format_number(max_cap),
            uwu_ui_core::theme::format_number(spilled as usize),
        ),
        action: None,
        dismiss: ToastDismiss::BufferOverflow,
    })
}

/// Renders the bottom-right toast stack (oldest visible at top, newest at bottom, `8px` spacing).
pub fn render_toast_stack(items: &[ToastItem], theme: &GpuiTheme) -> AnyElement {
    render_toast_stack_interactive(items, theme, None, None)
}

/// Renders the interactive bottom-right toast stack with wired action/dismiss click handlers
/// and horizontal `max_w` clamping to prevent overflow on narrow windows.
pub fn render_toast_stack_interactive(
    items: &[ToastItem],
    theme: &GpuiTheme,
    on_action: Option<ToastActionCallback>,
    on_dismiss: Option<ToastDismissCallback>,
) -> AnyElement {
    if items.is_empty() {
        return div().into_any_element();
    }

    let mut stack = div()
        .id("uwu-toast-stack")
        .absolute()
        .right(px(TOAST_ANCHOR_OFFSET_X))
        .bottom(px(TOAST_ANCHOR_OFFSET_Y))
        .max_w(px(TOAST_MAX_WIDTH))
        .flex()
        .flex_col()
        .items_end()
        .gap(px(8.0));

    for item in items {
        let (icon_color, border_color) = match item.tone {
            ToastTone::Neutral => (theme.text.muted, theme.borders.border),
            ToastTone::Success => (theme.status.success, theme.borders.border),
            ToastTone::Warning => (theme.status.warning, theme.status.warning),
            ToastTone::Error => (theme.status.error, theme.status.error),
        };

        let mut card = div()
            .id(SharedString::from(format!("toast-item-{}", item.id)))
            .max_w(px(TOAST_MAX_WIDTH))
            .overflow_hidden()
            .bg(theme.surfaces.mantle)
            .border_1()
            .border_color(border_color)
            .rounded(px(8.0))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                gpui_svg(item.icon)
                    .size(px(15.0))
                    .flex_shrink_0()
                    .text_color(icon_color),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(ui_rem(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text.primary)
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(ui_rem(11.0))
                            .text_color(theme.text.muted)
                            .child(item.subtitle.clone()),
                    ),
            );

        if let Some(ref action) = item.action {
            let mut action_btn = AppButton::new(format!("toast-action-{}", item.id))
                .label(action.label.clone())
                .small()
                .variant(action.variant);
            if let Some(ref cb) = on_action {
                let action_cb = Rc::clone(cb);
                let app_action = action.action.clone();
                action_btn = action_btn.on_click(move |_, window, cx| {
                    action_cb(app_action.clone(), window, cx);
                });
            }
            card = card.child(div().flex_shrink_0().child(action_btn.render(theme)));
        }

        let mut dismiss_btn =
            IconButton::new(format!("toast-dismiss-{}", item.id), IconName::Close).size(22.0);
        if let Some(ref cb) = on_dismiss {
            let dismiss_cb = Rc::clone(cb);
            let item_id = item.id;
            let dismiss_payload = item.dismiss.clone();
            dismiss_btn = dismiss_btn.on_click(move |_, window, cx| {
                dismiss_cb(item_id, dismiss_payload.clone(), window, cx);
            });
        }
        card = card.child(div().flex_shrink_0().child(dismiss_btn.render(theme)));

        stack = stack.child(card);
    }

    stack.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_summary_handles_empty_singular_and_plural() {
        assert_eq!(format_collision_summary(&[]), "");
        let singular = format_collision_summary(&[("ts", 1)]);
        assert!(singular.contains("1 log)"));
        assert!(!singular.contains("1 logs"));

        let plural = format_collision_summary(&[("ts", 2)]);
        assert!(plural.contains("2 logs)"));
    }

    #[test]
    fn toast_stack_clear_and_missing_id_dismiss() {
        let mut stack = ToastStackState::new();
        assert!(stack.is_empty());
        assert!(stack.dismiss_by_id(42).is_none());

        let id = stack.push(
            IconName::Check,
            ToastTone::Neutral,
            "Notice",
            "Ready",
            None,
            ToastDismiss::Custom(1),
        );
        assert_eq!(id, 1);
        assert_eq!(stack.len(), 1);
        stack.clear();
        assert!(stack.is_empty());
    }
}
