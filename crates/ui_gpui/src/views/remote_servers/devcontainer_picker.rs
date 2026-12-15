//! Pure GPUI DevContainer Picker subview with inline error banner (Stage 6 — Holdout H6.2).

use super::helpers::{
    render_inline_error_banner, render_remote_subview_header, RemoteRowClickHandler,
};
use super::types::{DevContainerPickerStage, DevContainerPickerState};
use crate::components::ui::{AppButton, ButtonVariant};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{div, AnyElement, App, FontWeight, IntoElement, ParentElement, Styled, Task, Window};
use std::path::PathBuf;
use std::rc::Rc;
use uwu_core_workspace::DockerConnection;
use uwu_driver_transport::{DockerContainerInfo, DockerTransport};
use uwu_icons::IconName;

/// Non-blocking DevContainer probe state flag.
#[derive(Default)]
pub struct DevContainerConnectSession {
    pub in_flight: bool,
}

/// Successful DevContainer open result returned from background Tokio probe.
#[derive(Debug, Clone)]
pub struct DevContainerOpenResult {
    pub connection: DockerConnection,
    pub workspace_folder: String,
}

/// Owned runtime handle for an in-flight non-blocking DevContainer connection probe.
pub struct ActiveDevContainerSession {
    pub session: DevContainerConnectSession,
    pub local_folder: String,
    pub task: Option<Task<()>>,
    pub abort_handle: Option<tokio::task::AbortHandle>,
}

impl ActiveDevContainerSession {
    pub fn new(
        local_folder: String,
        task: Task<()>,
        abort_handle: tokio::task::AbortHandle,
    ) -> Self {
        Self {
            session: DevContainerConnectSession { in_flight: true },
            local_folder,
            task: Some(task),
            abort_handle: Some(abort_handle),
        }
    }

    pub fn cancel(&mut self) {
        self.session.in_flight = false;
        if let Some(handle) = self.abort_handle.take() {
            handle.abort();
        }
        let _ = self.task.take();
    }
}

impl Drop for ActiveDevContainerSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Builds a [`DockerConnection`] from [`DockerContainerInfo`].
pub fn build_connection_from_info(info: &DockerContainerInfo) -> DockerConnection {
    let mut conn = DockerConnection::new(&info.name)
        .with_container_id(&info.id)
        .with_image(&info.image)
        .with_devcontainer(info.is_devcontainer);
    if let Some(ref folder) = info.local_folder {
        conn = conn.with_local_folder(folder);
    }
    if let Some(ref project) = info.compose_project {
        conn = conn.with_compose_project(project);
    }
    if let Some(ref service) = info.compose_service {
        conn = conn.with_compose_service(service);
    }
    conn
}

/// Spawns a non-blocking Tokio task that probes and opens the project's Dev Container.
pub fn spawn_devcontainer_open(
    rt: &tokio::runtime::Handle,
    local_folder: PathBuf,
) -> tokio::task::JoinHandle<Result<DevContainerOpenResult, String>> {
    rt.spawn(async move {
        let opened = DockerTransport::open_devcontainer_folder(&local_folder)
            .await
            .map_err(|e| format!("{e:#}"))?;
        let mut conn = build_connection_from_info(&opened.info);
        if let Some(ref user) = opened.remote_user {
            conn = conn.with_remote_user(user);
        }
        Ok(DevContainerOpenResult {
            connection: conn,
            workspace_folder: opened.workspace_folder,
        })
    })
}

/// Parameterless callback for DevContainer picker actions (Back / Cancel / Retry).
pub type DevContainerUnitCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_devcontainer_picker_subview_interactive`].
#[derive(Default)]
pub struct DevContainerPickerCallbacks {
    pub on_back: Option<DevContainerUnitCallback>,
    pub on_retry: Option<DevContainerUnitCallback>,
}

/// Renders the DevContainer Picker subview (stateless smoke-render wrapper).
pub fn render_devcontainer_picker_subview(
    dc_state: &DevContainerPickerState,
    theme: &GpuiTheme,
) -> AnyElement {
    render_devcontainer_picker_subview_interactive(
        dc_state,
        false,
        theme,
        DevContainerPickerCallbacks::default(),
    )
}

/// Renders the interactive DevContainer Picker subview with non-blocking connecting spinner
/// and an inline error banner (Holdout H6.2 — never promotes errors to toasts).
pub fn render_devcontainer_picker_subview_interactive(
    dc_state: &DevContainerPickerState,
    can_retry: bool,
    theme: &GpuiTheme,
    callbacks: DevContainerPickerCallbacks,
) -> AnyElement {
    let back_header = callbacks.on_back.as_ref().map(|cb| {
        let cb = Rc::clone(cb);
        Box::new(
            move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                cb(window, cx);
            },
        ) as RemoteRowClickHandler
    });

    let header = render_remote_subview_header(
        "remote-devcontainer-picker",
        Some("Back"),
        IconName::ArrowLeft,
        Some(IconName::Box),
        "Connect Dev Container",
        theme,
        back_header,
    );

    let body = match &dc_state.stage {
        DevContainerPickerStage::Connecting { local_folder } => {
            let folder_path = PathBuf::from(local_folder);
            let folder_name = folder_path
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(local_folder.as_str())
                .to_string();

            let mut cancel_btn = AppButton::new("devcontainer-connecting-cancel-btn")
                .label("Cancel")
                .variant(ButtonVariant::Default);
            if let Some(cb) = callbacks.on_back {
                cancel_btn = cancel_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }

            div()
                .w_full()
                .py(ui_rem(16.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(ui_rem(8.0))
                .child(
                    div()
                        .text_size(ui_rem(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text.primary)
                        .child(format!("Connecting to Dev Container for `{folder_name}`…")),
                )
                .child(
                    div()
                        .text_size(ui_rem(11.0))
                        .text_color(theme.text.muted)
                        .child("Probing Docker daemon and `.devcontainer/devcontainer.json` in background."),
                )
                .child(div().pt(ui_rem(4.0)).child(cancel_btn.render(theme)))
                .into_any_element()
        }
        DevContainerPickerStage::Error(err_msg) => {
            let mut action_row = div()
                .w_full()
                .flex()
                .items_center()
                .justify_end()
                .gap(ui_rem(6.0));

            let mut back_btn = AppButton::new("devcontainer-error-back-btn")
                .label("Back")
                .variant(ButtonVariant::Ghost);
            if let Some(cb) = callbacks.on_back {
                back_btn = back_btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(window, cx);
                });
            }
            action_row = action_row.child(back_btn.render(theme));

            if can_retry {
                let mut retry_btn = AppButton::new("devcontainer-error-retry-btn")
                    .label("Retry")
                    .icon(IconName::Restart)
                    .variant(ButtonVariant::Primary);
                if let Some(cb) = callbacks.on_retry {
                    retry_btn = retry_btn.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(window, cx);
                    });
                }
                action_row = action_row.child(retry_btn.render(theme));
            }

            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(ui_rem(10.0))
                .child(render_inline_error_banner(
                    "devcontainer-inline-error-banner",
                    err_msg,
                    theme,
                ))
                .child(action_row)
                .into_any_element()
        }
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(8.0))
        .child(header)
        .child(body)
        .into_any_element()
}
