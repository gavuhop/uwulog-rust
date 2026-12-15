//! Pure GPUI Remote Server Options subview (Stage 6).

use super::helpers::{
    render_remote_list_row, render_remote_subview_header, RemoteListRowProps, RemoteRowClickHandler,
};
use super::types::{ServerOptionAction, ServerOptionItem, ServerOptionsState};
use crate::components::ui::{
    AppButton, ButtonVariant, TextInput, TextInputEntity, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{div, px, AnyElement, App, IntoElement, ParentElement, Styled, Window};
use std::rc::Rc;
use std::time::Duration;
use uwu_icons::IconName;

/// Callback invoked when the user triggers a [`ServerOptionAction`].
pub type ServerOptionCallback = Rc<dyn Fn(ServerOptionAction, &mut Window, &mut App) + 'static>;
/// Callback invoked for simple parameterless actions (Back, Save Nickname, Cancel Nickname).
pub type ServerOptionUnitCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_server_options_subview_interactive`].
#[derive(Default)]
pub struct ServerOptionsCallbacks {
    pub on_action: Option<ServerOptionCallback>,
    pub on_save_nickname: Option<ServerOptionUnitCallback>,
    pub on_cancel_nickname: Option<ServerOptionUnitCallback>,
    pub on_nickname_paint: Option<TextInputPaintHandler>,
    pub nickname_input_entity: Option<gpui::Entity<TextInputEntity>>,
}

/// Renders the Remote Server Options subview (stateless smoke-render wrapper).
pub fn render_server_options_subview(
    options_state: &ServerOptionsState,
    theme: &GpuiTheme,
) -> AnyElement {
    render_server_options_subview_interactive(
        options_state,
        None,
        theme,
        ServerOptionsCallbacks::default(),
    )
}

/// Renders the interactive Remote Server Options subview with copy flash, inline nickname editing,
/// server removal, and back navigation.
pub fn render_server_options_subview_interactive(
    options_state: &ServerOptionsState,
    editing_nickname_input: Option<&TextInputState>,
    theme: &GpuiTheme,
    callbacks: ServerOptionsCallbacks,
) -> AnyElement {
    let header = render_remote_subview_header(
        "remote-server-options",
        None,
        IconName::ArrowLeft,
        Some(options_state.server.icon()),
        options_state.server.display_name(),
        theme,
        None,
    );

    let mut root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(6.0))
        .child(header);

    if let Some(nickname_input) = editing_nickname_input {
        let mut field = TextInput::new("remote-server-nickname-input")
            .placeholder("Enter server nickname (leave blank to clear)")
            .bordered()
            .height(28.0);
        if let Some(paint_cb) = callbacks.on_nickname_paint {
            field = field.on_paint(paint_cb);
        }

        let mut save_btn = AppButton::new("remote-nickname-save-btn")
            .label("Save")
            .variant(ButtonVariant::Primary);
        if let Some(cb) = callbacks.on_save_nickname {
            save_btn = save_btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(window, cx);
            });
        }

        let mut cancel_btn = AppButton::new("remote-nickname-cancel-btn")
            .label("Cancel")
            .variant(ButtonVariant::Ghost);
        if let Some(cb) = callbacks.on_cancel_nickname {
            cancel_btn = cancel_btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(window, cx);
            });
        }

        root = root
            .child(
                div()
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.muted)
                    .child("Server Nickname"),
            )
            .child(if let Some(entity) = callbacks.nickname_input_entity {
                entity.into_any_element()
            } else {
                field.render(nickname_input, true, theme)
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(ui_rem(6.0))
                    .child(cancel_btn.render(theme))
                    .child(save_btn.render(theme)),
            );

        return root.into_any_element();
    }

    let is_copied_flash = options_state
        .copied_flash_time
        .is_some_and(|t| t.elapsed() < Duration::from_millis(1000));

    let options = ServerOptionItem::list_for_server(&options_state.server);
    let mut list = div().w_full().flex().flex_col().gap(px(2.0));

    for (idx, item) in options.iter().enumerate() {
        let is_copy_item = matches!(item.action, ServerOptionAction::CopyAddress(_));
        let is_success = is_copied_flash && is_copy_item;
        let end_slot_text = if is_success {
            Some("Copied!")
        } else {
            item.end_slot.as_deref()
        };

        let click_handler = callbacks.on_action.as_ref().map(|cb| {
            let cb = Rc::clone(cb);
            let action = item.action.clone();
            Box::new(
                move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    cb(action.clone(), window, cx);
                },
            ) as RemoteRowClickHandler
        });

        list = list.child(render_remote_list_row(
            RemoteListRowProps {
                id: format!("remote-server-option-{idx}"),
                icon: if is_success {
                    IconName::Check
                } else {
                    item.icon
                },
                label: &item.label,
                end_slot: end_slot_text,
                is_muted: false,
                is_destructive: item.is_destructive,
                is_success,
                is_selected: idx == options_state.selected_index,
            },
            theme,
            click_handler,
        ));
    }

    root.child(list).into_any_element()
}
