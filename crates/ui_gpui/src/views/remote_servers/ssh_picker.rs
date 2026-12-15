//! Pure GPUI SSH Interactive AskPass Picker subview (Stage 6 — Holdout H6.1).

use super::helpers::{
    calculate_adaptive_scroll_height, render_inline_error_banner, render_remote_empty_state,
    render_remote_list_row, render_remote_subview_header, RemoteListRowProps,
    RemoteRowClickHandler,
};
use super::types::{SshPickerStage, SshPickerState};
use super::{RemoteServersModal, RemoteServersModalEvent};
use crate::components::ui::{AppButton, ButtonVariant};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Task,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use tokio::sync::mpsc as tokio_mpsc;
use uwu_core_workspace::SshConnectionOptions;
use uwu_driver_transport::{SshInteractiveEvent, SshTransport};
use uwu_icons::{gpui_svg, IconName};

/// Cancellation handle for an active background SSH AskPass process.
pub struct SshInteractiveSession {
    pub cancel_flag: Arc<AtomicBool>,
}

impl SshInteractiveSession {
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }
}

/// Owned runtime state for a live non-blocking SSH interactive connection.
/// Dropping or cancelling immediately sets `cancel_flag`, unblocks any pending AskPass sender,
/// and drops the GPUI listener task so zero child SSH processes leak.
pub struct ActiveSshSession {
    pub session: SshInteractiveSession,
    pub pending_response: Option<Sender<String>>,
    pub task: Option<Task<()>>,
}

impl ActiveSshSession {
    pub fn new(cancel_flag: Arc<AtomicBool>, task: Task<()>) -> Self {
        Self {
            session: SshInteractiveSession { cancel_flag },
            pending_response: None,
            task: Some(task),
        }
    }

    pub fn send_response(&mut self, answer: String) -> bool {
        if let Some(tx) = self.pending_response.take() {
            tx.send(answer).is_ok()
        } else {
            false
        }
    }

    pub fn cancel(&mut self) {
        self.session.cancel();
        let _ = self.pending_response.take();
        let _ = self.task.take();
    }
}

impl Drop for ActiveSshSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Spawns `SshTransport::connect_interactive` on Tokio blocking threads and bridges events
/// into an async unbounded channel for reactive GPUI consumption (zero polling, zero UI blocking).
pub fn spawn_ssh_interactive_bridge(
    rt: &tokio::runtime::Handle,
    opts: &SshConnectionOptions,
) -> (
    Arc<AtomicBool>,
    tokio_mpsc::UnboundedReceiver<SshInteractiveEvent>,
) {
    let (std_tx, std_rx) = std::sync::mpsc::channel::<SshInteractiveEvent>();
    let (async_tx, async_rx) = tokio_mpsc::unbounded_channel::<SshInteractiveEvent>();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    let host = opts.host.clone();
    let user = opts.username.clone();
    let port = opts.port;
    let args = opts.args.clone();

    rt.spawn_blocking(move || {
        SshTransport::connect_interactive(
            &host,
            user.as_deref(),
            port,
            args.as_deref(),
            worker_cancel,
            std_tx,
        );
    });

    rt.spawn_blocking(move || {
        while let Ok(event) = std_rx.recv() {
            if async_tx.send(event).is_err() {
                break;
            }
        }
    });

    (cancel_flag, async_rx)
}

/// Filters SSH host suggestions and computes whether custom input is active.
pub fn filter_ssh_suggestions(ssh_state: &SshPickerState) -> (String, Vec<String>, bool, usize) {
    let query_trimmed = ssh_state.input_query.trim().to_string();
    let query_lower = query_trimmed.to_lowercase();
    let matched: Vec<String> = ssh_state
        .suggested_hosts
        .iter()
        .filter(|h| query_lower.is_empty() || h.to_lowercase().contains(&query_lower))
        .cloned()
        .collect();
    let has_custom = !query_trimmed.is_empty();
    let total = if has_custom {
        1 + matched.len()
    } else {
        matched.len()
    };
    (query_trimmed, matched, has_custom, total)
}

impl RemoteServersModal {
    /// Renders all 4 interactive stages of [`SshPickerStage`] with inline error banners (Holdout H6.1).
    pub(super) fn render_ssh_picker_subview(
        &self,
        ssh_state: &SshPickerState,
        max_list_height: f32,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target_title = ssh_state.target_title();

        match &ssh_state.stage {
            SshPickerStage::Input => {
                let back_handler: RemoteRowClickHandler =
                    Box::new(cx.listener(|this, _, _, cx| {
                        if !this.step_back(cx) {
                            cx.emit(RemoteServersModalEvent::Close);
                        }
                    }));

                let header = render_remote_subview_header(
                    "remote-ssh-input",
                    Some("Back"),
                    IconName::ArrowLeft,
                    Some(IconName::Server),
                    "Connect SSH Server",
                    theme,
                    Some(back_handler),
                );

                let mut root = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(ui_rem(6.0))
                    .child(header);

                if let Some(ref err) = ssh_state.error_message {
                    root = root.child(render_inline_error_banner(
                        "ssh-input-inline-error",
                        &format!("Connection Failed: {err}"),
                        theme,
                    ));
                }

                let (query_trimmed, matched_hosts, has_custom, total_items) =
                    filter_ssh_suggestions(ssh_state);
                let effective_list_max_h = if ssh_state.error_message.is_some() {
                    (max_list_height - 100.0).max(80.0)
                } else {
                    max_list_height.max(110.0)
                };
                let scroll_h =
                    calculate_adaptive_scroll_height(total_items, 29.0, effective_list_max_h);

                let mut list = div().w_full().flex().flex_col();

                let mut current_ix = 0;
                if has_custom {
                    let connect_label = format!("Connect to \"{query_trimmed}\"");
                    let target = query_trimmed.clone();
                    let click_handler: RemoteRowClickHandler =
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.start_ssh_interactive_connect(target.clone(), cx);
                        }));

                    list = list.child(render_remote_list_row(
                        RemoteListRowProps {
                            id: "ssh-custom-target-row".to_string(),
                            icon: IconName::Return,
                            label: &connect_label,
                            end_slot: Some("Enter"),
                            is_muted: false,
                            is_destructive: false,
                            is_success: false,
                            is_selected: ssh_state.selected_index == current_ix,
                        },
                        theme,
                        Some(click_handler),
                    ));
                    current_ix += 1;
                }

                for (idx, host) in matched_hosts.iter().enumerate() {
                    let target = host.clone();
                    let click_handler: RemoteRowClickHandler =
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.start_ssh_interactive_connect(target.clone(), cx);
                        }));

                    list = list.child(render_remote_list_row(
                        RemoteListRowProps {
                            id: format!("ssh-suggested-host-{idx}"),
                            icon: IconName::Server,
                            label: host,
                            end_slot: None,
                            is_muted: false,
                            is_destructive: false,
                            is_success: false,
                            is_selected: ssh_state.selected_index == current_ix,
                        },
                        theme,
                        Some(click_handler),
                    ));
                    current_ix += 1;
                }

                if total_items == 0 {
                    list = list.child(render_remote_empty_state(
                        "No SSH hosts found.",
                        Some("Type an address (e.g. ssh user@example -p 2222) to connect."),
                        theme,
                    ));
                }

                root.child(self.ssh_host_input.clone())
                    .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
                    .child(
                        div()
                            .id("ssh-picker-hosts-scroll")
                            .w_full()
                            .max_h(px(scroll_h))
                            .overflow_y_scroll()
                            .child(list),
                    )
                    .into_any_element()
            }
            SshPickerStage::HostKeyVerification { prompt_message, .. } => {
                let cancel_handler: RemoteRowClickHandler =
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.handle_ssh_cancel_stage(cx);
                    }));

                let header = render_remote_subview_header(
                    "remote-ssh-hostkey",
                    Some("Back"),
                    IconName::ArrowLeft,
                    Some(IconName::Server),
                    &format!("SSH: {target_title}"),
                    theme,
                    Some(cancel_handler),
                );

                let prompt_max_h = if ssh_state.error_message.is_some() {
                    110.0
                } else {
                    150.0
                };
                let prompt_card = div()
                    .id("ssh-hostkey-prompt-card")
                    .w_full()
                    .max_h(px(prompt_max_h))
                    .overflow_y_scroll()
                    .px(ui_rem(10.0))
                    .py(ui_rem(8.0))
                    .rounded(px(6.0))
                    .bg(theme.surfaces.base)
                    .border_1()
                    .border_color(theme.borders.border)
                    .flex()
                    .flex_col()
                    .gap(ui_rem(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(ui_rem(6.0))
                            .child(
                                gpui_svg(IconName::AlertTriangle)
                                    .size(ui_rem(14.0))
                                    .text_color(theme.status.warning)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_size(ui_rem(12.0))
                                    .text_color(theme.status.warning)
                                    .child("Host Authenticity Verification"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(ui_rem(12.0))
                            .text_color(theme.text.primary)
                            .child(prompt_message.clone()),
                    );

                let confirm_btn = AppButton::new("ssh-hostkey-confirm-btn")
                    .label("Confirm")
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_ssh_submit_hostkey(cx);
                    }));

                let cancel_btn = AppButton::new("ssh-hostkey-cancel-btn")
                    .label("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_ssh_cancel_stage(cx);
                    }));

                let mut root = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(ui_rem(8.0))
                    .child(header)
                    .child(prompt_card);

                if let Some(ref err) = ssh_state.error_message {
                    root = root.child(render_inline_error_banner(
                        "ssh-hostkey-inline-error",
                        err,
                        theme,
                    ));
                }

                root.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(ui_rem(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.ssh_hostkey_input.clone()),
                        )
                        .child(confirm_btn.render(theme))
                        .child(cancel_btn.render(theme)),
                )
                .child(
                    div()
                        .text_size(ui_rem(12.0))
                        .text_color(theme.text.muted)
                        .child("Press Enter to submit response ('yes' to accept, 'no' to abort)."),
                )
                .into_any_element()
            }
            SshPickerStage::PasswordPrompt {
                prompt_message,
                is_masked,
                error_message,
                ..
            } => {
                let cancel_header: RemoteRowClickHandler =
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.handle_ssh_cancel_stage(cx);
                    }));

                let header = render_remote_subview_header(
                    "remote-ssh-password",
                    Some("Back"),
                    IconName::ArrowLeft,
                    Some(IconName::Server),
                    &format!("SSH: {target_title}"),
                    theme,
                    Some(cancel_header),
                );

                let mut root = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(ui_rem(8.0))
                    .child(header);

                if let Some(ref err) = error_message {
                    root = root.child(render_inline_error_banner(
                        "ssh-password-inline-error",
                        err,
                        theme,
                    ));
                }

                let toggle_mask_btn = AppButton::new("ssh-password-toggle-mask-btn")
                    .label(if *is_masked { "Show" } else { "Hide" })
                    .variant(ButtonVariant::Ghost)
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_ssh_toggle_password_mask(cx);
                    }));

                let label_row = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(ui_rem(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(ui_rem(14.0))
                            .text_color(theme.text.primary)
                            .child(prompt_message.clone()),
                    )
                    .child(toggle_mask_btn.render(theme));

                let connect_btn = AppButton::new("ssh-password-connect-btn")
                    .label("Connect")
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_ssh_submit_password(cx);
                    }));

                let cancel_btn = AppButton::new("ssh-password-cancel-btn")
                    .label("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_ssh_cancel_stage(cx);
                    }));

                root.child(label_row)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(ui_rem(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.ssh_password_input.clone()),
                            )
                            .child(connect_btn.render(theme))
                            .child(cancel_btn.render(theme)),
                    )
                    .child(
                        div()
                            .text_size(ui_rem(12.0))
                            .text_color(theme.text.muted)
                            .child("Press Enter to connect, Escape to cancel."),
                    )
                    .into_any_element()
            }
            SshPickerStage::Connecting { status_message } => {
                let cancel_header: RemoteRowClickHandler =
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.handle_ssh_cancel_stage(cx);
                    }));

                let header = render_remote_subview_header(
                    "remote-ssh-connecting",
                    Some("Cancel"),
                    IconName::Close,
                    Some(IconName::Server),
                    &format!("SSH: {target_title}"),
                    theme,
                    Some(cancel_header),
                );

                let cancel_btn = AppButton::new("ssh-connecting-cancel-btn")
                    .label("Cancel Connection")
                    .variant(ButtonVariant::Default)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_ssh_cancel_stage(cx);
                    }));

                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(ui_rem(8.0))
                    .child(header)
                    .child(
                        div()
                            .w_full()
                            .py(ui_rem(18.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(ui_rem(8.0))
                            .child(
                                div()
                                    .text_size(ui_rem(14.0))
                                    .text_color(theme.text.primary)
                                    .child(format!("{status_message}…")),
                            )
                            .child(
                                div()
                                    .text_size(ui_rem(12.0))
                                    .text_color(theme.text.muted)
                                    .child(
                                    "Establishing secure SSH connection and multiplexing channel.",
                                ),
                            )
                            .child(div().pt(ui_rem(6.0)).child(cancel_btn.render(theme))),
                    )
                    .into_any_element()
            }
        }
    }
}
