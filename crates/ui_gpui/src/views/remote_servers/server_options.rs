//! Pure GPUI Remote Server Options subview (Stage 6).

use super::helpers::{
    render_remote_list_row, render_remote_subview_header, RemoteListRowProps, RemoteRowClickHandler,
};
use super::types::{ServerOptionAction, ServerOptionItem, ServerOptionsState};
use super::RemoteServersModal;
use crate::components::ui::{AppButton, ButtonVariant};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{div, px, AnyElement, Context, IntoElement, ParentElement, Styled};
use std::time::Duration;
use uwu_icons::IconName;

impl RemoteServersModal {
    /// Renders the interactive Remote Server Options subview with copy flash, inline nickname editing,
    /// server removal, and back navigation.
    pub(super) fn render_server_options_subview(
        &self,
        options_state: &ServerOptionsState,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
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

        if self.nickname_editing {
            let save_btn = AppButton::new("remote-nickname-save-btn")
                .label("Save")
                .variant(ButtonVariant::Primary)
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.handle_save_server_nickname(cx);
                }));

            let cancel_btn = AppButton::new("remote-nickname-cancel-btn")
                .label("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.nickname_editing = false;
                    this.nickname_input.update(cx, |input, cx| input.clear(cx));
                    cx.notify();
                }));

            root = root
                .child(
                    div()
                        .text_size(ui_rem(12.0))
                        .text_color(theme.text.muted)
                        .child("Server Nickname"),
                )
                .child(self.nickname_input.clone())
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

            let action = item.action.clone();
            let click_handler: RemoteRowClickHandler =
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.handle_server_option_action(action.clone(), cx);
                }));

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
                Some(click_handler),
            ));
        }

        root.child(list).into_any_element()
    }
}
