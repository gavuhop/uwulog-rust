//! Pure GPUI SSH Interactive AskPass Picker subview (Stage 6 — Holdout H6.1).

use super::helpers::{
    calculate_adaptive_scroll_height, render_inline_error_banner, render_remote_empty_state,
    render_remote_list_row, render_remote_subview_header, RemoteListRowProps,
    RemoteRowClickHandler,
};
use super::types::{SshPickerStage, SshPickerState};
use crate::components::ui::{
    AppButton, ButtonVariant, TextInput, TextInputEntity, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Task, Window,
};
use std::rc::Rc;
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

/// Callback invoked when the user chooses an SSH destination in the `Input` stage.
pub type SshTargetCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Parameterless callback for SSH picker actions (Back, Confirm, Toggle Mask, Cancel).
pub type SshUnitCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_ssh_picker_subview_interactive`].
#[derive(Default)]
pub struct SshPickerCallbacks {
    pub on_back: Option<SshUnitCallback>,
    pub on_select_target: Option<SshTargetCallback>,
    pub on_submit_hostkey: Option<SshUnitCallback>,
    pub on_cancel_stage: Option<SshUnitCallback>,
    pub on_submit_password: Option<SshUnitCallback>,
    pub on_toggle_password_mask: Option<SshUnitCallback>,
    pub on_input_paint: Option<TextInputPaintHandler>,
    pub input_entity: Option<gpui::Entity<TextInputEntity>>,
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

/// Renders the SSH Interactive AskPass Picker subview (stateless smoke-render wrapper).
pub fn render_ssh_picker_subview(ssh_state: &SshPickerState, theme: &GpuiTheme) -> AnyElement {
    let host_input = TextInputState::new(&ssh_state.input_query);
    let hostkey_input = match &ssh_state.stage {
        SshPickerStage::HostKeyVerification { user_input, .. } => TextInputState::new(user_input),
        _ => TextInputState::default(),
    };
    let password_input = match &ssh_state.stage {
        SshPickerStage::PasswordPrompt { password_input, .. } => {
            TextInputState::new(password_input)
        }
        _ => TextInputState::default(),
    };

    render_ssh_picker_subview_interactive(
        ssh_state,
        &host_input,
        &hostkey_input,
        &password_input,
        320.0,
        theme,
        SshPickerCallbacks::default(),
    )
}

/// Renders all 4 interactive stages of [`SshPickerStage`] with inline error banners (Holdout H6.1).
#[allow(clippy::too_many_arguments)]
pub fn render_ssh_picker_subview_interactive(
    ssh_state: &SshPickerState,
    host_input: &TextInputState,
    hostkey_input: &TextInputState,
    password_input: &TextInputState,
    max_list_height: f32,
    theme: &GpuiTheme,
    callbacks: SshPickerCallbacks,
) -> AnyElement {
    let target_title = ssh_state.target_title();

    match &ssh_state.stage {
        SshPickerStage::Input => {
            let back_handler = callbacks.on_back.map(|cb| {
                Box::new(
                    move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        cb(window, cx);
                    },
                ) as RemoteRowClickHandler
            });

            let header = render_remote_subview_header(
                "remote-ssh-input",
                Some("Back"),
                IconName::ArrowLeft,
                Some(IconName::Server),
                "Connect SSH Server",
                theme,
                back_handler,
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

            let mut field = TextInput::new("ssh-picker-host-input")
                .placeholder("ssh user@example -p 2222")
                .height(28.0);
            if let Some(paint_cb) = callbacks.on_input_paint {
                field = field.on_paint(paint_cb);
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
                let click_handler = callbacks.on_select_target.as_ref().map(|cb| {
                    let cb = Rc::clone(cb);
                    let target = query_trimmed.clone();
                    Box::new(
                        move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                            cb(target.clone(), window, cx);
                        },
                    ) as RemoteRowClickHandler
                });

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
                    click_handler,
                ));
                current_ix += 1;
            }

            for (idx, host) in matched_hosts.iter().enumerate() {
                let click_handler = callbacks.on_select_target.as_ref().map(|cb| {
                    let cb = Rc::clone(cb);
                    let target = host.clone();
                    Box::new(
                        move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                            cb(target.clone(), window, cx);
                        },
                    ) as RemoteRowClickHandler
                });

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
                    click_handler,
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

            let host_el = if let Some(entity) = callbacks.input_entity {
                entity.into_any_element()
            } else {
                field.render(host_input, true, theme)
            };

            root.child(host_el)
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
            let cancel_handler = callbacks.on_cancel_stage.as_ref().map(|cb| {
                let cb = Rc::clone(cb);
                Box::new(
                    move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        cb(window, cx);
                    },
                ) as RemoteRowClickHandler
            });

            let header = render_remote_subview_header(
                "remote-ssh-hostkey",
                Some("Back"),
                IconName::ArrowLeft,
                Some(IconName::Server),
                &format!("SSH: {target_title}"),
                theme,
                cancel_handler,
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

            let mut field = TextInput::new("ssh-hostkey-yes-no-input")
                .placeholder("Type 'yes' or 'no'")
                .bordered()
                .height(28.0);
            if let Some(paint_cb) = callbacks.on_input_paint {
                field = field.on_paint(paint_cb);
            }

            let mut confirm_btn = AppButton::new("ssh-hostkey-confirm-btn")
                .label("Confirm")
                .variant(ButtonVariant::Primary);
            if let Some(cb) = callbacks.on_submit_hostkey {
                confirm_btn = confirm_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

            let mut cancel_btn = AppButton::new("ssh-hostkey-cancel-btn")
                .label("Cancel")
                .variant(ButtonVariant::Ghost);
            if let Some(cb) = callbacks.on_cancel_stage {
                cancel_btn = cancel_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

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
                    .child(div().flex_1().min_w_0().child(
                        if let Some(entity) = callbacks.input_entity {
                            entity.into_any_element()
                        } else {
                            field.render(hostkey_input, true, theme)
                        },
                    ))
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
            let cancel_header = callbacks.on_cancel_stage.as_ref().map(|cb| {
                let cb = Rc::clone(cb);
                Box::new(
                    move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        cb(window, cx);
                    },
                ) as RemoteRowClickHandler
            });

            let header = render_remote_subview_header(
                "remote-ssh-password",
                Some("Back"),
                IconName::ArrowLeft,
                Some(IconName::Server),
                &format!("SSH: {target_title}"),
                theme,
                cancel_header,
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

            let mut toggle_mask_btn = AppButton::new("ssh-password-toggle-mask-btn")
                .label(if *is_masked { "Show" } else { "Hide" })
                .variant(ButtonVariant::Ghost)
                .small();
            if let Some(cb) = callbacks.on_toggle_password_mask {
                toggle_mask_btn = toggle_mask_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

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

            let mut field = TextInput::new("ssh-password-input")
                .placeholder("Enter password")
                .password(*is_masked)
                .bordered()
                .height(28.0);
            if let Some(paint_cb) = callbacks.on_input_paint {
                field = field.on_paint(paint_cb);
            }

            let mut connect_btn = AppButton::new("ssh-password-connect-btn")
                .label("Connect")
                .variant(ButtonVariant::Primary);
            if let Some(cb) = callbacks.on_submit_password {
                connect_btn = connect_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

            let mut cancel_btn = AppButton::new("ssh-password-cancel-btn")
                .label("Cancel")
                .variant(ButtonVariant::Ghost);
            if let Some(cb) = callbacks.on_cancel_stage {
                cancel_btn = cancel_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

            root.child(label_row)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(ui_rem(6.0))
                        .child(div().flex_1().min_w_0().child(
                            if let Some(entity) = callbacks.input_entity {
                                entity.into_any_element()
                            } else {
                                field.render(password_input, true, theme)
                            },
                        ))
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
            let cancel_header = callbacks.on_cancel_stage.as_ref().map(|cb| {
                let cb = Rc::clone(cb);
                Box::new(
                    move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        cb(window, cx);
                    },
                ) as RemoteRowClickHandler
            });

            let header = render_remote_subview_header(
                "remote-ssh-connecting",
                Some("Cancel"),
                IconName::Close,
                Some(IconName::Server),
                &format!("SSH: {target_title}"),
                theme,
                cancel_header,
            );

            let mut cancel_btn = AppButton::new("ssh-connecting-cancel-btn")
                .label("Cancel Connection")
                .variant(ButtonVariant::Default);
            if let Some(cb) = callbacks.on_cancel_stage {
                cancel_btn = cancel_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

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
