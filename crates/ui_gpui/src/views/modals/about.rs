//! Pure GPUI About modal (Stage 5).

use crate::components::ui::{AppButton, ButtonVariant, CountBadge, ModalContainer};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, Styled, Window,
};
use std::rc::Rc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager};
use uwu_icons::{gpui_svg, IconName};

/// Events emitted by [`AboutModal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AboutModalEvent {
    Close,
}

/// Independent GPUI Entity for the About modal.
pub struct AboutModal {
    keymap: KeymapManager,
    theme: GpuiTheme,
    focus_handle: FocusHandle,
}

impl AboutModal {
    pub fn new(keymap: KeymapManager, theme: GpuiTheme, cx: &mut Context<Self>) -> Self {
        Self {
            keymap,
            theme,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn update_theme(&mut self, theme: GpuiTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    pub fn update_keymap(&mut self, keymap: KeymapManager, cx: &mut Context<Self>) {
        self.keymap = keymap;
        cx.notify();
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
            if matches!(action, KeyAction::Dismiss | KeyAction::ConfirmSelection) {
                cx.stop_propagation();
                cx.emit(AboutModalEvent::Close);
            }
        }
    }
}

impl EventEmitter<AboutModalEvent> for AboutModal {}

impl Focusable for AboutModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AboutModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let entity = cx.entity().downgrade();
        let modal = render_about_modal_interactive(
            &self.keymap,
            viewport_size,
            &self.theme,
            Some(Rc::new(move |_window, cx| {
                let _ = entity.update(cx, |_this, cx| {
                    cx.emit(AboutModalEvent::Close);
                });
            })),
        );

        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus_handle)
            .key_context("Modal")
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(modal)
    }
}

/// Callback invoked when the About modal requests dismissal.
pub type AboutCloseCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Application metadata displayed in the About modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutInfo {
    pub app_name: &'static str,
    pub version: &'static str,
    pub description: &'static str,
}

/// Returns canonical application metadata for the About dialog.
pub fn about_info() -> AboutInfo {
    AboutInfo {
        app_name: "Uwu Log",
        version: env!("CARGO_PKG_VERSION"),
        description:
            "High-performance Realtime Log Viewer & Workspace Monitor built with Rust and Apache Arrow.",
    }
}

/// Renders the stateless pure GPUI About modal (used for tests and fallback overlays).
pub fn render_about_modal(keymap: &KeymapManager, theme: &GpuiTheme) -> AnyElement {
    render_about_modal_interactive(keymap, None, theme, None)
}

/// Renders the interactive pure GPUI About modal with logo/icon, version badge,
/// description, shortcut hint, and wired Close button.
pub fn render_about_modal_interactive(
    keymap: &KeymapManager,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    on_close: Option<AboutCloseCallback>,
) -> AnyElement {
    let info = about_info();
    let dismiss_hint = keymap
        .get_label_str(&KeyAction::Dismiss, KeyContext::Modal)
        .unwrap_or("Esc");
    let confirm_hint = keymap
        .get_label_str(&KeyAction::ConfirmSelection, KeyContext::Modal)
        .unwrap_or("Enter");

    let body = div()
        .w_full()
        .py(ui_rem(8.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(ui_rem(10.0))
        .child(
            div()
                .w(ui_rem(44.0))
                .h(ui_rem(44.0))
                .rounded(ui_rem(10.0))
                .bg(theme.surfaces.surface0)
                .border_1()
                .border_color(theme.borders.border)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui_svg(IconName::Rocket)
                        .size(ui_rem(22.0))
                        .text_color(theme.text.accent),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(ui_rem(4.0))
                .child(
                    div()
                        .text_size(ui_rem(18.0))
                        .text_color(theme.text.accent)
                        .child(info.app_name),
                )
                .child(
                    CountBadge::new(format!("Version {}", info.version))
                        .text_color(theme.text.muted)
                        .bg_color(theme.surfaces.surface0)
                        .render(theme),
                ),
        )
        .child(
            div()
                .w_full()
                .text_center()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.primary)
                .child(info.description),
        )
        .child(
            div()
                .text_size(ui_rem(11.0))
                .text_color(theme.text.muted)
                .child(format!("Press {confirm_hint} or {dismiss_hint} to close")),
        )
        .into_any_element();

    let mut close_btn = AppButton::new("about-modal-close-btn")
        .label("Close")
        .variant(ButtonVariant::Primary);
    if let Some(ref cb) = on_close {
        let cb = Rc::clone(cb);
        close_btn = close_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let footer = div()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(close_btn.render(theme))
        .into_any_element();

    let mut modal = ModalContainer::new("about-uwulog-modal", "About Uwu Log").width(380.0);
    if let Some((vw, vh)) = viewport_size {
        modal = modal.viewport_size(vw, vh);
    }
    if let Some(cb) = on_close {
        modal = modal.on_dismiss(move |window, cx| cb(window, cx));
    }

    modal.render(theme, body, Some(footer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn about_info_exposes_name_version_and_description() {
        let info = about_info();
        assert_eq!(info.app_name, "Uwu Log");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert!(!info.description.trim().is_empty());
    }

    #[test]
    fn render_about_modal_succeeds_across_themes() {
        let keymap = KeymapManager::new();
        for core_t in [presets::nord_dimmed(), presets::light()] {
            let theme = core_theme_to_gpui(&core_t);
            let _el = render_about_modal(&keymap, &theme);
            assert_ne!(theme.surfaces.mantle, theme.text.accent);
        }
    }
}
