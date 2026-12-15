//! Pure GPUI Remote Servers Ecosystem module (Stage 6).

pub mod devcontainer_picker;
pub mod folder_picker;
pub mod helpers;
pub mod server_list;
pub mod server_options;
pub mod ssh_picker;
pub mod types;
pub mod wsl_picker;

pub use devcontainer_picker::{
    build_connection_from_info, render_devcontainer_picker_subview,
    render_devcontainer_picker_subview_interactive, spawn_devcontainer_open,
    ActiveDevContainerSession, DevContainerConnectSession, DevContainerOpenResult,
    DevContainerPickerCallbacks,
};
pub use folder_picker::{
    filter_folder_entries, folder_picker_view_items, render_folder_picker_subview,
    render_folder_picker_subview_interactive, FolderPickerCallbacks,
};
pub use helpers::*;
pub use server_list::{
    collect_server_list_items, render_remote_list_subview, render_remote_list_subview_interactive,
    RemoteListCallbacks, ServerListAction, ServerListItem,
};
pub use server_options::{
    render_server_options_subview, render_server_options_subview_interactive,
    ServerOptionsCallbacks,
};
pub use ssh_picker::{
    filter_ssh_suggestions, render_ssh_picker_subview, render_ssh_picker_subview_interactive,
    spawn_ssh_interactive_bridge, ActiveSshSession, SshInteractiveSession, SshPickerCallbacks,
};
pub use types::*;
pub use wsl_picker::{
    render_wsl_picker_subview, render_wsl_picker_subview_interactive, WslDiscoveryState,
    WslPickerCallbacks,
};

use crate::components::ui::{
    TextInputEntity, TextInputEvent, TextInputPaintHandler, TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, AppContext, ClipboardItem, Context, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Render, Styled, Task, Window,
};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc as tokio_mpsc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager};
use uwu_core_workspace::{
    RemoteConnectionOptions, ServerConnection, SshConnectionOptions, Workspace, WorkspaceLocation,
    WorkspaceStore,
};
use uwu_driver_transport::{
    load_system_and_user_ssh_hosts, SshInteractiveEvent, SshInteractivePromptType, WslTransport,
};
use uwu_icons::IconName;
use uwu_ui_core::overlay::RemoteModalPlacement;

const REMOTE_MODAL_DEFAULT_WIDTH: f32 = 520.0;
const REMOTE_MODAL_DEFAULT_MAX_HEIGHT: f32 = 480.0;

/// Parameterless callback invoked by the Remote Servers modal (backdrop dismiss or Back button).
pub type RemoteModalDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Read-only view inputs supplied to [`render_remote_servers_modal_interactive`].
pub struct RemoteModalViewProps<'a> {
    pub state: &'a RemoteModalState,
    pub placement: RemoteModalPlacement,
    pub store: &'a WorkspaceStore,
    pub list_search_input: &'a TextInputState,
    pub ssh_host_input: &'a TextInputState,
    pub ssh_hostkey_input: &'a TextInputState,
    pub ssh_password_input: &'a TextInputState,
    pub folder_path_input: &'a TextInputState,
    pub nickname_input: Option<&'a TextInputState>,
    pub wsl_discovery: &'a WslDiscoveryState,
    pub wsl_selected_index: usize,
    pub folder_loading: bool,
    pub can_retry_devcontainer: bool,
    pub viewport_size: Option<(f32, f32)>,
}

/// Interactive callbacks wired into [`render_remote_servers_modal_interactive`].
#[derive(Default)]
pub struct RemoteModalCallbacks {
    pub on_dismiss: Option<RemoteModalDismissCallback>,
    pub on_back: Option<RemoteModalDismissCallback>,
    pub on_list_select: Option<server_list::ServerListSelectCallback>,
    pub on_wsl_select: Option<wsl_picker::WslSelectCallback>,
    pub on_ssh_select_target: Option<ssh_picker::SshTargetCallback>,
    pub on_ssh_submit_hostkey: Option<ssh_picker::SshUnitCallback>,
    pub on_ssh_cancel_stage: Option<ssh_picker::SshUnitCallback>,
    pub on_ssh_submit_password: Option<ssh_picker::SshUnitCallback>,
    pub on_ssh_toggle_mask: Option<ssh_picker::SshUnitCallback>,
    pub on_devcontainer_retry: Option<devcontainer_picker::DevContainerUnitCallback>,
    pub on_folder_open_dir: Option<folder_picker::FolderOpenCallback>,
    pub on_server_option: Option<server_options::ServerOptionCallback>,
    pub on_save_nickname: Option<server_options::ServerOptionUnitCallback>,
    pub on_cancel_nickname: Option<server_options::ServerOptionUnitCallback>,
    pub on_active_input_paint: Option<TextInputPaintHandler>,
    pub active_input_entity: Option<gpui::Entity<TextInputEntity>>,
}

/// Renders the Remote Servers modal (stateless smoke-render wrapper).
pub fn render_remote_servers_modal(
    state: &RemoteModalState,
    placement: RemoteModalPlacement,
    store: &WorkspaceStore,
    theme: &GpuiTheme,
) -> AnyElement {
    let list_input = TextInputState::new(&state.search_query);
    let empty_input = TextInputState::default();
    let wsl_discovery = WslDiscoveryState::default();
    render_remote_servers_modal_interactive(
        RemoteModalViewProps {
            state,
            placement,
            store,
            list_search_input: &list_input,
            ssh_host_input: &empty_input,
            ssh_hostkey_input: &empty_input,
            ssh_password_input: &empty_input,
            folder_path_input: &empty_input,
            nickname_input: None,
            wsl_discovery: &wsl_discovery,
            wsl_selected_index: 0,
            folder_loading: false,
            can_retry_devcontainer: false,
            viewport_size: None,
        },
        theme,
        RemoteModalCallbacks::default(),
    )
}

/// Renders the interactive Remote Servers modal positioned via [`compute_remote_picker_origin`]
/// with viewport width/height clamping, backdrop click dismissal, and wheel occlusion.
pub fn render_remote_servers_modal_interactive(
    props: RemoteModalViewProps<'_>,
    theme: &GpuiTheme,
    mut callbacks: RemoteModalCallbacks,
) -> AnyElement {
    let (vw, vh) = props.viewport_size.unwrap_or((1280.0, 720.0));
    let modal_width = REMOTE_MODAL_DEFAULT_WIDTH.min((vw - 32.0).max(280.0));
    let (origin_x, origin_y) = compute_remote_picker_origin(props.placement, vw, modal_width);
    let max_allowed_h = (vh - origin_y - 16.0).max(180.0);
    let modal_max_height = REMOTE_MODAL_DEFAULT_MAX_HEIGHT.min(max_allowed_h);
    let list_max_height = (modal_max_height - 110.0).max(110.0);

    let active_paint = callbacks.on_active_input_paint.take();
    let active_entity = callbacks.active_input_entity.take();

    let content = match &props.state.subview {
        RemoteSubView::List => render_remote_list_subview_interactive(
            props.list_search_input,
            props.state.selected_index,
            props.store,
            list_max_height,
            theme,
            RemoteListCallbacks {
                on_select: callbacks.on_list_select,
                on_search_paint: active_paint,
                search_input_entity: active_entity,
            },
        ),
        RemoteSubView::WslPicker => render_wsl_picker_subview_interactive(
            props.wsl_discovery.distros(),
            props.wsl_discovery.in_flight,
            props.wsl_discovery.error.as_deref(),
            props.wsl_selected_index,
            props.store,
            list_max_height,
            theme,
            WslPickerCallbacks {
                on_select_distro: callbacks.on_wsl_select,
                on_back: callbacks.on_back,
            },
        ),
        RemoteSubView::SshPicker(ssh_state) => render_ssh_picker_subview_interactive(
            ssh_state,
            props.ssh_host_input,
            props.ssh_hostkey_input,
            props.ssh_password_input,
            list_max_height,
            theme,
            SshPickerCallbacks {
                on_back: callbacks.on_back,
                on_select_target: callbacks.on_ssh_select_target,
                on_submit_hostkey: callbacks.on_ssh_submit_hostkey,
                on_cancel_stage: callbacks.on_ssh_cancel_stage,
                on_submit_password: callbacks.on_ssh_submit_password,
                on_toggle_password_mask: callbacks.on_ssh_toggle_mask,
                on_input_paint: active_paint,
                input_entity: active_entity,
            },
        ),
        RemoteSubView::DevContainerPicker(dc_state) => {
            render_devcontainer_picker_subview_interactive(
                dc_state,
                props.can_retry_devcontainer,
                theme,
                DevContainerPickerCallbacks {
                    on_back: callbacks.on_back,
                    on_retry: callbacks.on_devcontainer_retry,
                },
            )
        }
        RemoteSubView::FolderPicker(folder_state) => render_folder_picker_subview_interactive(
            folder_state,
            props.folder_path_input,
            props.folder_loading,
            list_max_height,
            theme,
            FolderPickerCallbacks {
                on_open_dir: callbacks.on_folder_open_dir,
                on_back: callbacks.on_back,
                on_path_paint: active_paint,
                path_input_entity: active_entity,
            },
        ),
        RemoteSubView::ServerOptions(options_state) => render_server_options_subview_interactive(
            options_state,
            props.nickname_input,
            theme,
            ServerOptionsCallbacks {
                on_action: callbacks.on_server_option,
                on_save_nickname: callbacks.on_save_nickname,
                on_cancel_nickname: callbacks.on_cancel_nickname,
                on_nickname_paint: active_paint,
                nickname_input_entity: active_entity,
            },
        ),
    };

    let footer_hint = if props.state.subview == RemoteSubView::List {
        "↑↓ Navigate  ·  Enter Select  ·  Esc Close"
    } else {
        "↑↓ Navigate  ·  Enter Confirm  ·  Esc Back"
    };

    let panel = div()
        .id("remote-servers-modal-panel")
        .debug_selector(|| "remote-servers-modal-panel".to_string())
        .absolute()
        .left(px(origin_x))
        .top(px(origin_y))
        .w(px(modal_width))
        .max_h(px(modal_max_height))
        .flex()
        .flex_col()
        .gap(ui_rem(8.0))
        .overflow_hidden()
        .bg(theme.surfaces.mantle)
        .border_1()
        .border_color(theme.borders.border)
        .rounded(px(8.0))
        .shadow_lg()
        .p(ui_rem(14.0))
        .text_color(theme.text.primary)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .child(content)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child(footer_hint),
        );

    let mut backdrop = div()
        .id("remote-servers-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(if props.placement == RemoteModalPlacement::TopCenter {
            theme.surfaces.crust.opacity(0.45)
        } else {
            gpui::transparent_black()
        })
        .occlude()
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .child(panel);

    if let Some(dismiss_cb) = callbacks.on_dismiss {
        backdrop = backdrop.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            dismiss_cb(window, cx);
        });
    }

    backdrop.into_any_element()
}

/// Events emitted by [`RemoteServersModal`].
#[derive(Debug, Clone)]
pub enum RemoteServersModalEvent {
    OpenWorkspace(Box<Workspace>),
    StoreChanged(Box<WorkspaceStore>),
    Close,
}

/// Independent GPUI Entity for the Remote Servers Ecosystem modal.
pub struct RemoteServersModal {
    state: RemoteModalState,
    placement: RemoteModalPlacement,
    store: WorkspaceStore,
    active_location: Option<WorkspaceLocation>,
    list_search_input: Entity<TextInputEntity>,
    ssh_host_input: Entity<TextInputEntity>,
    ssh_hostkey_input: Entity<TextInputEntity>,
    ssh_password_input: Entity<TextInputEntity>,
    folder_path_input: Entity<TextInputEntity>,
    nickname_editing: bool,
    nickname_input: Entity<TextInputEntity>,
    wsl_state: WslDiscoveryState,
    wsl_selected_index: usize,
    wsl_task: Option<Task<()>>,
    ssh_session: Option<ActiveSshSession>,
    ssh_password_attempts: usize,
    devcontainer_session: Option<ActiveDevContainerSession>,
    last_devcontainer_folder: Option<String>,
    folder_loading: bool,
    folder_task: Option<Task<()>>,
    copied_flash_task: Option<Task<()>>,
    keymap: KeymapManager,
    theme: GpuiTheme,
    focus_handle: FocusHandle,
}

impl Drop for RemoteServersModal {
    fn drop(&mut self) {
        self.cancel_background_tasks();
    }
}

impl RemoteServersModal {
    pub fn new(
        placement: RemoteModalPlacement,
        store: WorkspaceStore,
        active_location: Option<WorkspaceLocation>,
        keymap: KeymapManager,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Self {
        let list_search_input = cx.new(|cx| {
            TextInputEntity::new("remote-servers-search-input", theme.clone(), cx)
                .with_placeholder("Search connections or actions...")
                .with_leading_icon(IconName::MagnifyingGlass)
                .with_bordered(true)
                .with_height(28.0)
        });
        cx.subscribe(&list_search_input, |this, _entity, event, cx| {
            if let TextInputEvent::Changed(query) = event {
                this.state.search_query = query.clone();
                this.state.selected_index = 0;
                cx.notify();
            }
        })
        .detach();

        let ssh_host_input = cx.new(|cx| {
            TextInputEntity::new("remote-ssh-host-input", theme.clone(), cx)
                .with_placeholder("e.g. user@hostname -p 2222")
                .with_bordered(true)
                .with_height(28.0)
        });
        cx.subscribe(&ssh_host_input, |this, _entity, event, cx| {
            if let TextInputEvent::Changed(text) = event {
                if let RemoteSubView::SshPicker(ref mut ssh_state) = this.state.subview {
                    ssh_state.input_query = text.clone();
                    ssh_state.selected_index = 0;
                    ssh_state.error_message = None;
                }
                cx.notify();
            }
        })
        .detach();

        let ssh_hostkey_input = cx.new(|cx| {
            TextInputEntity::new("remote-ssh-hostkey-input", theme.clone(), cx)
                .with_placeholder("yes / no")
                .with_bordered(true)
                .with_height(28.0)
        });
        cx.subscribe(&ssh_hostkey_input, |this, _entity, event, cx| {
            if let TextInputEvent::Changed(text) = event {
                if let RemoteSubView::SshPicker(ref mut ssh_state) = this.state.subview {
                    ssh_state.error_message = None;
                    if let SshPickerStage::HostKeyVerification {
                        ref mut user_input, ..
                    } = ssh_state.stage
                    {
                        *user_input = text.clone();
                    }
                }
                cx.notify();
            }
        })
        .detach();

        let ssh_password_input = cx.new(|cx| {
            TextInputEntity::new("remote-ssh-password-input", theme.clone(), cx)
                .with_placeholder("Enter password / passphrase...")
                .with_bordered(true)
                .with_password(true)
                .with_height(28.0)
        });
        cx.subscribe(&ssh_password_input, |this, _entity, event, cx| {
            if let TextInputEvent::Changed(text) = event {
                if let RemoteSubView::SshPicker(ref mut ssh_state) = this.state.subview {
                    if let SshPickerStage::PasswordPrompt {
                        ref mut password_input,
                        ..
                    } = ssh_state.stage
                    {
                        *password_input = text.clone();
                    }
                }
                cx.notify();
            }
        })
        .detach();

        let folder_path_input = cx.new(|cx| {
            TextInputEntity::new("remote-folder-picker-path-input", theme.clone(), cx)
                .with_placeholder("e.g. /home/username/project")
                .with_height(28.0)
        });
        cx.subscribe(&folder_path_input, |this, _entity, event, cx| {
            if let TextInputEvent::Changed(query) = event {
                let mut load_request: Option<(ServerConnection, String)> = None;
                if let RemoteSubView::FolderPicker(ref mut fp) = this.state.subview {
                    fp.path_query = query.clone();
                    fp.selected_index = 0;
                    let (dir, _) = get_dir_and_suffix(query);
                    if dir != fp.current_dir {
                        fp.current_dir = dir.clone();
                        fp.entries.clear();
                        load_request = Some((fp.server.clone(), dir));
                    }
                }
                if let Some((server, dir)) = load_request {
                    this.trigger_folder_dir_load(server, dir, cx);
                }
                cx.notify();
            }
        })
        .detach();

        let nickname_input = cx.new(|cx| {
            TextInputEntity::new("remote-server-nickname-input", theme.clone(), cx)
                .with_placeholder("Enter server nickname (leave blank to clear)")
                .with_bordered(true)
                .with_height(28.0)
        });

        Self {
            state: RemoteModalState::default(),
            placement,
            store,
            active_location,
            list_search_input,
            ssh_host_input,
            ssh_hostkey_input,
            ssh_password_input,
            folder_path_input,
            nickname_editing: false,
            nickname_input,
            wsl_state: WslDiscoveryState::default(),
            wsl_selected_index: 0,
            wsl_task: None,
            ssh_session: None,
            ssh_password_attempts: 0,
            devcontainer_session: None,
            last_devcontainer_folder: None,
            folder_loading: false,
            folder_task: None,
            copied_flash_task: None,
            keymap,
            theme,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn state(&self) -> &RemoteModalState {
        &self.state
    }

    #[cfg(test)]
    pub(crate) fn state_mut(&mut self) -> &mut RemoteModalState {
        &mut self.state
    }

    #[cfg(test)]
    pub(crate) fn navigate_subview_for_test(
        &mut self,
        next: RemoteSubView,
        cx: &mut Context<Self>,
    ) {
        self.navigate_subview(next, cx);
    }

    #[cfg(test)]
    pub(crate) fn handle_list_action_for_test(
        &mut self,
        action: ServerListAction,
        cx: &mut Context<Self>,
    ) {
        self.handle_list_action(action, cx);
    }

    #[cfg(test)]
    pub(crate) fn handle_ssh_interactive_event_for_test(
        &mut self,
        event: SshInteractiveEvent,
        opts: &SshConnectionOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        self.handle_ssh_interactive_event(event, opts, cx)
    }

    #[cfg(test)]
    pub(crate) fn attach_ssh_event_stream_for_test(
        &mut self,
        opts: SshConnectionOptions,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
        async_rx: tokio_mpsc::UnboundedReceiver<SshInteractiveEvent>,
        cx: &mut Context<Self>,
    ) {
        self.attach_ssh_event_stream(opts, cancel_flag, async_rx, cx);
    }

    #[cfg(test)]
    pub(crate) fn set_ssh_session_for_test(&mut self, sess: Option<ActiveSshSession>) {
        self.ssh_session = sess;
    }

    #[cfg(test)]
    pub(crate) fn has_ssh_session(&self) -> bool {
        self.ssh_session.is_some()
    }

    #[cfg(test)]
    pub(crate) fn set_last_devcontainer_folder_for_test(&mut self, folder: Option<String>) {
        self.last_devcontainer_folder = folder;
    }

    #[cfg(test)]
    pub(crate) fn is_nickname_editing(&self) -> bool {
        self.nickname_editing
    }

    #[cfg(test)]
    pub(crate) fn store_mut(&mut self) -> &mut WorkspaceStore {
        &mut self.store
    }

    pub fn set_state(&mut self, state: RemoteModalState, cx: &mut Context<Self>) {
        self.state = state;
        self.sync_inputs_from_state(cx);
        cx.notify();
    }

    pub fn placement(&self) -> RemoteModalPlacement {
        self.placement
    }

    pub fn active_input_focus_handle(&self, cx: &App) -> FocusHandle {
        self.active_input_entity()
            .map(|e| e.read(cx).focus_handle(cx))
            .unwrap_or_else(|| self.focus_handle.clone())
    }

    fn active_input_entity(&self) -> Option<&Entity<TextInputEntity>> {
        match &self.state.subview {
            RemoteSubView::List => Some(&self.list_search_input),
            RemoteSubView::SshPicker(ssh_state) => match ssh_state.stage {
                SshPickerStage::Input => Some(&self.ssh_host_input),
                SshPickerStage::HostKeyVerification { .. } => Some(&self.ssh_hostkey_input),
                SshPickerStage::PasswordPrompt { .. } => Some(&self.ssh_password_input),
                SshPickerStage::Connecting { .. } => None,
            },
            RemoteSubView::FolderPicker(_) => Some(&self.folder_path_input),
            RemoteSubView::ServerOptions(_) => {
                if self.nickname_editing {
                    Some(&self.nickname_input)
                } else {
                    None
                }
            }
            RemoteSubView::WslPicker | RemoteSubView::DevContainerPicker(_) => None,
        }
    }

    pub fn is_focus_handle(&self, handle: &FocusHandle, cx: &App) -> bool {
        self.focus_handle == *handle
            || [
                &self.list_search_input,
                &self.ssh_host_input,
                &self.ssh_hostkey_input,
                &self.ssh_password_input,
                &self.folder_path_input,
                &self.nickname_input,
            ]
            .into_iter()
            .any(|e| e.read(cx).focus_handle(cx) == *handle)
    }

    pub fn update_theme(&mut self, theme: GpuiTheme, cx: &mut Context<Self>) {
        self.theme = theme.clone();
        for entity in [
            &self.list_search_input,
            &self.ssh_host_input,
            &self.ssh_hostkey_input,
            &self.ssh_password_input,
            &self.folder_path_input,
            &self.nickname_input,
        ] {
            let t = theme.clone();
            entity.update(cx, |input, cx| input.set_theme(t, cx));
        }
        cx.notify();
    }

    pub fn update_keymap(&mut self, keymap: KeymapManager, cx: &mut Context<Self>) {
        self.keymap = keymap;
        cx.notify();
    }

    pub fn cancel_background_tasks(&mut self) {
        if let Some(mut sess) = self.ssh_session.take() {
            sess.cancel();
        }
        if let Some(mut dc) = self.devcontainer_session.take() {
            dc.cancel();
        }
        self.wsl_task = None;
        self.folder_task = None;
        self.copied_flash_task = None;
        self.folder_loading = false;
        self.wsl_state.in_flight = false;
        self.ssh_password_attempts = 0;
    }

    /// Handles `DismissTopLayer` for nickname editing, active SSH prompts, or subview back-stack.
    /// Returns `true` if a sub-layer was dismissed, `false` if the whole modal should close.
    pub fn dismiss_top_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.nickname_editing {
            self.nickname_editing = false;
            self.nickname_input.update(cx, |input, cx| input.clear(cx));
            cx.notify();
            return true;
        }
        if matches!(
            self.state.subview,
            RemoteSubView::SshPicker(ref ssh_state)
                if !matches!(ssh_state.stage, SshPickerStage::Input)
        ) {
            self.handle_ssh_cancel_stage(cx);
            return true;
        }
        self.step_back(cx)
    }

    fn sync_inputs_from_state(&mut self, cx: &mut Context<Self>) {
        match &self.state.subview {
            RemoteSubView::List => {
                let target = self.state.search_query.clone();
                if self.list_search_input.read(cx).text() != target {
                    self.list_search_input
                        .update(cx, |input, cx| input.set_text(target, cx));
                }
            }
            RemoteSubView::SshPicker(ssh_state) => {
                let host_target = ssh_state.input_query.clone();
                if self.ssh_host_input.read(cx).text() != host_target {
                    self.ssh_host_input
                        .update(cx, |input, cx| input.set_text(host_target, cx));
                }
                match &ssh_state.stage {
                    SshPickerStage::HostKeyVerification { user_input, .. } => {
                        let hk = user_input.clone();
                        if self.ssh_hostkey_input.read(cx).text() != hk {
                            self.ssh_hostkey_input
                                .update(cx, |input, cx| input.set_text(hk, cx));
                        }
                    }
                    SshPickerStage::PasswordPrompt { password_input, .. } => {
                        let pw = password_input.clone();
                        if self.ssh_password_input.read(cx).text() != pw {
                            self.ssh_password_input
                                .update(cx, |input, cx| input.set_text(pw, cx));
                        }
                    }
                    SshPickerStage::Input | SshPickerStage::Connecting { .. } => {}
                }
            }
            RemoteSubView::FolderPicker(folder_state) => {
                let fp_query = folder_state.path_query.clone();
                if self.folder_path_input.read(cx).text() != fp_query {
                    self.folder_path_input
                        .update(cx, |input, cx| input.set_text(fp_query, cx));
                }
            }
            RemoteSubView::WslPicker
            | RemoteSubView::DevContainerPicker(_)
            | RemoteSubView::ServerOptions(_) => {}
        }
    }

    fn navigate_subview(&mut self, next: RemoteSubView, cx: &mut Context<Self>) {
        self.cancel_background_tasks();
        self.nickname_editing = false;
        self.nickname_input.update(cx, |input, cx| input.clear(cx));

        let pending_wsl = matches!(next, RemoteSubView::WslPicker);
        let pending_dc_folder = match &next {
            RemoteSubView::DevContainerPicker(DevContainerPickerState {
                stage: DevContainerPickerStage::Connecting { local_folder },
            }) if !local_folder.trim().is_empty() => Some(local_folder.clone()),
            _ => None,
        };

        self.state.navigate(next);
        self.sync_inputs_from_state(cx);

        if pending_wsl {
            self.trigger_wsl_discovery(cx);
        }
        if let Some(local_folder) = pending_dc_folder {
            self.trigger_devcontainer_connect(local_folder, cx);
        }
        cx.notify();
    }

    fn step_back(&mut self, cx: &mut Context<Self>) -> bool {
        self.cancel_background_tasks();
        self.nickname_editing = false;
        self.nickname_input.update(cx, |input, cx| input.clear(cx));
        if self.state.back() {
            self.sync_inputs_from_state(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    fn trigger_wsl_discovery(&mut self, cx: &mut Context<Self>) {
        self.wsl_state.in_flight = true;
        self.wsl_state.error = None;
        self.wsl_selected_index = 0;

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            self.wsl_state.in_flight = false;
            self.wsl_state.loaded = Some(Vec::new());
            return;
        };

        let handle = rt.spawn_blocking(WslTransport::detect_distros);
        self.wsl_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |modal, cx| {
                if !matches!(modal.state.subview, RemoteSubView::WslPicker) {
                    return;
                }
                modal.wsl_state.in_flight = false;
                match result {
                    Ok(distros) => {
                        modal.wsl_state.loaded = Some(distros);
                        modal.wsl_state.error = None;
                    }
                    Err(err) => {
                        modal.wsl_state.loaded = Some(Vec::new());
                        modal.wsl_state.error = Some(format!("WSL discovery task failed: {err}"));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn trigger_folder_dir_load(
        &mut self,
        server: ServerConnection,
        dir: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(cached) = get_cached_directories(&server, &dir) {
            if let RemoteSubView::FolderPicker(ref mut fp) = self.state.subview {
                fp.entries = cached;
            }
            self.folder_loading = false;
            self.folder_task = None;
            return;
        }

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            self.folder_loading = false;
            return;
        };

        self.folder_loading = true;
        let handle = spawn_read_directories_async(&rt, server, dir);
        self.folder_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |modal, cx| {
                modal.folder_loading = false;
                if let Ok((loaded_dir, entries)) = result {
                    if let RemoteSubView::FolderPicker(ref mut fp) = modal.state.subview {
                        let (active_dir, _) = get_dir_and_suffix(&fp.path_query);
                        if active_dir == loaded_dir || fp.current_dir == loaded_dir {
                            fp.entries = entries;
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_folder_for_server(&mut self, server: ServerConnection, cx: &mut Context<Self>) {
        let initial_entries = get_cached_directories(&server, "/").unwrap_or_default();
        self.navigate_subview(
            RemoteSubView::FolderPicker(FolderPickerState::new(
                server.clone(),
                "/",
                initial_entries,
            )),
            cx,
        );

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };

        self.folder_loading = true;
        let handle = rt.spawn_blocking(move || {
            let home = server.resolve_home_dir();
            let entries = get_cached_or_read_directories(&server, &home);
            (home, entries)
        });

        self.folder_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |modal, cx| {
                modal.folder_loading = false;
                if let Ok((home, entries)) = result {
                    if let RemoteSubView::FolderPicker(ref mut fp) = modal.state.subview {
                        if fp.path_query == "/" {
                            let query = if home.ends_with('/') {
                                home.clone()
                            } else {
                                format!("{home}/")
                            };
                            let (clean_dir, _) = get_dir_and_suffix(&query);
                            fp.current_dir = clean_dir;
                            fp.path_query = query.clone();
                            fp.entries = entries;
                            fp.selected_index = 0;
                            modal
                                .folder_path_input
                                .update(cx, |input, cx| input.set_text(query, cx));
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn trigger_devcontainer_connect(&mut self, local_folder: String, cx: &mut Context<Self>) {
        self.last_devcontainer_folder = Some(local_folder.clone());
        if let Some(mut prev) = self.devcontainer_session.take() {
            prev.cancel();
        }

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            if let RemoteSubView::DevContainerPicker(ref mut dc) = self.state.subview {
                dc.stage = DevContainerPickerStage::Error(
                    "Background async runtime is unavailable.".to_string(),
                );
            }
            cx.notify();
            return;
        };

        let folder_path = std::path::PathBuf::from(&local_folder);
        let handle = spawn_devcontainer_open(&rt, folder_path);
        let abort_handle = handle.abort_handle();
        let task = cx.spawn(async move |this, cx| {
            let res = match handle.await {
                Ok(inner) => inner,
                Err(join_err) => Err(format!("Dev Container probe task failed: {join_err}")),
            };
            let _ = this.update(cx, |modal, cx| {
                modal.devcontainer_session = None;
                if !matches!(modal.state.subview, RemoteSubView::DevContainerPicker(_)) {
                    return;
                }
                match res {
                    Ok(opened) => {
                        modal
                            .store
                            .upsert_docker_connection(opened.connection.clone());
                        let server = ServerConnection::Docker(opened.connection);
                        let ws = create_server_workspace(&server, &opened.workspace_folder);
                        modal
                            .store
                            .add_remote_project(&server, &opened.workspace_folder);
                        modal.store.add_or_update(ws.clone());
                        cx.emit(RemoteServersModalEvent::StoreChanged(Box::new(
                            modal.store.clone(),
                        )));
                        cx.emit(RemoteServersModalEvent::OpenWorkspace(Box::new(ws)));
                    }
                    Err(err) => {
                        if let RemoteSubView::DevContainerPicker(ref mut dc) = modal.state.subview {
                            dc.stage = DevContainerPickerStage::Error(err);
                        }
                        cx.notify();
                    }
                }
            });
        });

        self.devcontainer_session = Some(ActiveDevContainerSession::new(
            local_folder,
            task,
            abort_handle,
        ));
    }

    fn handle_devcontainer_retry(&mut self, cx: &mut Context<Self>) {
        if let Some(local_folder) = self.last_devcontainer_folder.clone() {
            if let RemoteSubView::DevContainerPicker(ref mut dc) = self.state.subview {
                dc.stage = DevContainerPickerStage::Connecting {
                    local_folder: local_folder.clone(),
                };
            }
            self.trigger_devcontainer_connect(local_folder, cx);
            cx.notify();
        }
    }

    fn start_ssh_interactive_connect(&mut self, target: String, cx: &mut Context<Self>) {
        let parsed = match SshConnectionOptions::parse_command_line(&target, "") {
            Ok(opts) => opts,
            Err(e) => {
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                    ssh_state.error_message = Some(format!("Could not parse SSH address: {e}"));
                }
                cx.notify();
                return;
            }
        };

        if let Some(mut prev) = self.ssh_session.take() {
            prev.cancel();
        }
        self.ssh_password_attempts = 0;

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                ssh_state.error_message =
                    Some("Background async runtime is unavailable.".to_string());
            }
            cx.notify();
            return;
        };

        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
            ssh_state.error_message = None;
            ssh_state.parsed_options = Some(parsed.clone());
            ssh_state.stage = SshPickerStage::Connecting {
                status_message: format!("Connecting to {}...", parsed.target_string()),
            };
        }

        let (cancel_flag, async_rx) = spawn_ssh_interactive_bridge(&rt, &parsed);
        self.attach_ssh_event_stream(parsed, cancel_flag, async_rx, cx);
        cx.notify();
    }

    fn attach_ssh_event_stream(
        &mut self,
        opts: SshConnectionOptions,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
        mut async_rx: tokio_mpsc::UnboundedReceiver<SshInteractiveEvent>,
        cx: &mut Context<Self>,
    ) {
        let task_cancel_flag = Arc::clone(&cancel_flag);
        let task = cx.spawn(async move |this, cx| {
            let mut terminated_cleanly = false;
            while let Some(event) = async_rx.recv().await {
                let keep_running = this
                    .update(cx, |modal, cx| {
                        modal.handle_ssh_interactive_event(event, &opts, cx)
                    })
                    .unwrap_or(false);
                if !keep_running {
                    terminated_cleanly = true;
                    break;
                }
            }
            if !terminated_cleanly && !task_cancel_flag.load(Ordering::SeqCst) {
                let _ = this.update(cx, |modal, cx| {
                    modal.ssh_session = None;
                    let _ = modal.handle_ssh_interactive_event(
                        SshInteractiveEvent::Failed(
                            "SSH connection worker thread terminated unexpectedly".to_string(),
                        ),
                        &opts,
                        cx,
                    );
                });
            }
        });

        self.ssh_session = Some(ActiveSshSession::new(cancel_flag, task));
    }

    fn handle_ssh_interactive_event(
        &mut self,
        event: SshInteractiveEvent,
        opts: &SshConnectionOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.state.subview, RemoteSubView::SshPicker(_)) {
            return false;
        }

        match event {
            SshInteractiveEvent::Status(msg) => {
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                    ssh_state.stage = SshPickerStage::Connecting {
                        status_message: msg,
                    };
                }
                cx.notify();
                true
            }
            SshInteractiveEvent::Prompt {
                prompt_message,
                prompt_type,
                response_sender,
            } => {
                if let Some(ref mut active) = self.ssh_session {
                    active.pending_response = Some(response_sender);
                }
                match prompt_type {
                    SshInteractivePromptType::HostKeyConfirmation => {
                        self.ssh_hostkey_input
                            .update(cx, |input, cx| input.clear(cx));
                        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                            ssh_state.error_message = None;
                            ssh_state.focus_input = true;
                            ssh_state.stage = SshPickerStage::HostKeyVerification {
                                prompt_message,
                                user_input: String::new(),
                            };
                        }
                    }
                    SshInteractivePromptType::Password => {
                        self.ssh_password_input
                            .update(cx, |input, cx| input.clear(cx));
                        let retry_err = if self.ssh_password_attempts > 0 {
                            Some("Permission denied, please try again.".to_string())
                        } else {
                            None
                        };
                        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                            ssh_state.focus_input = true;
                            ssh_state.stage = SshPickerStage::PasswordPrompt {
                                prompt_message,
                                password_input: String::new(),
                                is_masked: true,
                                error_message: retry_err,
                            };
                        }
                    }
                }
                cx.notify();
                true
            }
            SshInteractiveEvent::Connected(success) => {
                self.ssh_session = None;
                let conn = self.store.ensure_ssh_connection(&opts.host);
                if let Some(ref u) = opts.username {
                    conn.username = Some(u.clone());
                }
                if let Some(p) = opts.port {
                    conn.port = Some(p);
                }
                if let Some(ref args) = opts.args {
                    conn.args = Some(args.clone());
                }
                let _ = self.store.save();
                cx.emit(RemoteServersModalEvent::StoreChanged(Box::new(
                    self.store.clone(),
                )));

                let server = ServerConnection::ssh_from_options(opts);
                cache_directories(&server, &success.initial_dir, success.entries.clone());
                let folder_state =
                    FolderPickerState::new(server, success.initial_dir, success.entries);
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                    ssh_state.stage = SshPickerStage::Input;
                    ssh_state.error_message = None;
                    ssh_state.focus_input = true;
                }
                self.navigate_subview(RemoteSubView::FolderPicker(folder_state), cx);
                false
            }
            SshInteractiveEvent::Failed(err) => {
                self.ssh_session = None;
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                    ssh_state.error_message = Some(err);
                    ssh_state.focus_input = true;
                    ssh_state.stage = SshPickerStage::Input;
                }
                cx.notify();
                false
            }
        }
    }

    fn handle_ssh_cancel_stage(&mut self, cx: &mut Context<Self>) {
        if let Some(mut sess) = self.ssh_session.take() {
            sess.cancel();
        }
        self.ssh_password_attempts = 0;
        self.ssh_hostkey_input
            .update(cx, |input, cx| input.clear(cx));
        self.ssh_password_input
            .update(cx, |input, cx| input.clear(cx));
        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
            ssh_state.stage = SshPickerStage::Input;
            ssh_state.error_message = None;
            ssh_state.focus_input = true;
        }
        cx.notify();
    }

    fn handle_ssh_submit_hostkey(&mut self, cx: &mut Context<Self>) {
        let answer = self.ssh_hostkey_input.read(cx).text().trim().to_lowercase();
        if answer == "yes" || answer == "y" {
            if let Some(ref mut sess) = self.ssh_session {
                let _ = sess.send_response("yes".to_string());
            }
            self.ssh_hostkey_input
                .update(cx, |input, cx| input.clear(cx));
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                ssh_state.error_message = None;
                ssh_state.stage = SshPickerStage::Connecting {
                    status_message: "Authenticating with host...".to_string(),
                };
            }
            cx.notify();
        } else if answer == "no" || answer == "n" {
            if let Some(mut sess) = self.ssh_session.take() {
                let _ = sess.send_response("no".to_string());
                sess.cancel();
            }
            self.ssh_hostkey_input
                .update(cx, |input, cx| input.clear(cx));
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                ssh_state.error_message = None;
                ssh_state.stage = SshPickerStage::Input;
                ssh_state.focus_input = true;
            }
            cx.notify();
        } else {
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
                ssh_state.error_message =
                    Some("Please type 'yes' or 'no' to continue.".to_string());
            }
            cx.notify();
        }
    }

    fn handle_ssh_submit_password(&mut self, cx: &mut Context<Self>) {
        let password = self.ssh_password_input.read(cx).text().to_string();
        self.ssh_password_attempts = self.ssh_password_attempts.saturating_add(1);
        if let Some(ref mut sess) = self.ssh_session {
            let _ = sess.send_response(password);
        }
        self.ssh_password_input
            .update(cx, |input, cx| input.clear(cx));
        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
            let target_title = ssh_state.target_title();
            ssh_state.stage = SshPickerStage::Connecting {
                status_message: format!("Authenticating with {target_title}"),
            };
        }
        cx.notify();
    }

    fn handle_ssh_toggle_password_mask(&mut self, cx: &mut Context<Self>) {
        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.state.subview {
            if let SshPickerStage::PasswordPrompt {
                ref mut is_masked, ..
            } = ssh_state.stage
            {
                *is_masked = !*is_masked;
                cx.notify();
            }
        }
    }

    fn handle_list_action(&mut self, action: ServerListAction, cx: &mut Context<Self>) {
        match action {
            ServerListAction::ConnectSsh => {
                self.navigate_subview(
                    RemoteSubView::SshPicker(SshPickerState::new(Vec::new())),
                    cx,
                );
                if let Ok(rt) = tokio::runtime::Handle::try_current() {
                    let handle = rt.spawn_blocking(|| {
                        load_system_and_user_ssh_hosts()
                            .into_iter()
                            .collect::<Vec<String>>()
                    });
                    self.folder_task = Some(cx.spawn(async move |this, cx| {
                        if let Ok(hosts) = handle.await {
                            let _ = this.update(cx, |modal, cx| {
                                if let RemoteSubView::SshPicker(ref mut ssh) = modal.state.subview {
                                    if ssh.suggested_hosts.is_empty() {
                                        ssh.suggested_hosts = hosts;
                                        cx.notify();
                                    }
                                }
                            });
                        }
                    }));
                }
            }
            ServerListAction::ConnectDevContainer => {
                let next_state = match self.active_location.as_ref() {
                    Some(WorkspaceLocation::Local { working_dir })
                        if !working_dir.trim().is_empty() =>
                    {
                        DevContainerPickerState::connecting(working_dir.trim())
                    }
                    Some(WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))) => {
                        DevContainerPickerState::error(
                            "Current workspace is already connected to a Dev Container.",
                        )
                    }
                    _ => DevContainerPickerState::error(
                        "No local project folder is open. Open a local project with `.devcontainer/devcontainer.json` first.",
                    ),
                };
                self.navigate_subview(RemoteSubView::DevContainerPicker(next_state), cx);
            }
            ServerListAction::AddWslDistro => {
                self.navigate_subview(RemoteSubView::WslPicker, cx);
            }
            ServerListAction::OpenWorkspace(ws) => {
                cx.emit(RemoteServersModalEvent::OpenWorkspace(ws));
            }
            ServerListAction::OpenServerPath { server, path } => {
                let ws = create_server_workspace(&server, &path);
                cx.emit(RemoteServersModalEvent::OpenWorkspace(Box::new(ws)));
            }
            ServerListAction::OpenFolder(server) => {
                self.open_folder_for_server(server, cx);
            }
            ServerListAction::ViewServerOptions(server) => {
                self.navigate_subview(
                    RemoteSubView::ServerOptions(ServerOptionsState {
                        server,
                        selected_index: 0,
                        copied_flash_time: None,
                    }),
                    cx,
                );
            }
        }
    }

    fn handle_wsl_select_distro(&mut self, distro: String, cx: &mut Context<Self>) {
        self.store.ensure_wsl_connection(&distro);
        let _ = self.store.save();
        cx.emit(RemoteServersModalEvent::StoreChanged(Box::new(
            self.store.clone(),
        )));
        if !self.step_back(cx) {
            self.state.subview = RemoteSubView::List;
            cx.notify();
        }
    }

    fn handle_folder_open_dir(&mut self, target_dir: String, cx: &mut Context<Self>) {
        let server = match &self.state.subview {
            RemoteSubView::FolderPicker(fp) => fp.server.clone(),
            _ => return,
        };
        self.store.add_remote_project(&server, &target_dir);
        let ws = create_server_workspace(&server, &target_dir);
        self.store.add_or_update(ws.clone());
        let _ = self.store.save();
        cx.emit(RemoteServersModalEvent::StoreChanged(Box::new(
            self.store.clone(),
        )));
        cx.emit(RemoteServersModalEvent::OpenWorkspace(Box::new(ws)));
    }

    fn handle_folder_tab_complete(&mut self, cx: &mut Context<Self>) {
        let next_drill = match &self.state.subview {
            RemoteSubView::FolderPicker(fp) => {
                let (dir, _suffix, matched, show_open_this_dir, _total) =
                    folder_picker_view_items(fp);
                let target_folder = if show_open_this_dir {
                    if fp.selected_index > 0 {
                        matched.get(fp.selected_index - 1)
                    } else {
                        matched.first()
                    }
                } else {
                    matched.get(fp.selected_index)
                };
                target_folder.map(|folder| {
                    let clean_dir = join_unix_path(&dir, folder);
                    let query = join_unix_dir(&dir, folder);
                    (fp.server.clone(), clean_dir, query)
                })
            }
            _ => None,
        };

        if let Some((server, clean_dir, query)) = next_drill {
            if let RemoteSubView::FolderPicker(ref mut fp) = self.state.subview {
                fp.current_dir = clean_dir.clone();
                fp.path_query = query.clone();
                fp.entries.clear();
                fp.selected_index = 0;
                fp.focus_input = true;
            }
            self.folder_path_input
                .update(cx, |input, cx| input.set_text(query, cx));
            self.trigger_folder_dir_load(server, clean_dir, cx);
            cx.notify();
        }
    }

    fn handle_server_option_action(&mut self, action: ServerOptionAction, cx: &mut Context<Self>) {
        match action {
            ServerOptionAction::CopyAddress(addr) => {
                cx.write_to_clipboard(ClipboardItem::new_string(addr));
                if let RemoteSubView::ServerOptions(ref mut opts) = self.state.subview {
                    opts.copied_flash_time = Some(Instant::now());
                }
                self.copied_flash_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(1050))
                        .await;
                    let _ = this.update(cx, |modal, cx| {
                        if let RemoteSubView::ServerOptions(ref mut opts) = modal.state.subview {
                            opts.copied_flash_time = None;
                        }
                        cx.notify();
                    });
                }));
                cx.notify();
            }
            ServerOptionAction::EditNickname => {
                let current_nick = match &self.state.subview {
                    RemoteSubView::ServerOptions(opts) => match &opts.server {
                        ServerConnection::Ssh(conn) => {
                            Some(conn.nickname.clone().unwrap_or_default())
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(nick) = current_nick {
                    self.nickname_editing = true;
                    self.nickname_input
                        .update(cx, |input, cx| input.set_text(nick, cx));
                    cx.notify();
                }
            }
            ServerOptionAction::RemoveServer => {
                let server = match &self.state.subview {
                    RemoteSubView::ServerOptions(opts) => Some(opts.server.clone()),
                    _ => None,
                };
                if let Some(srv) = server {
                    self.store.remove_server_connection(&srv);
                    let _ = self.store.save();
                    cx.emit(RemoteServersModalEvent::StoreChanged(Box::new(
                        self.store.clone(),
                    )));
                    if !self.step_back(cx) {
                        self.state.subview = RemoteSubView::List;
                        cx.notify();
                    }
                }
            }
            ServerOptionAction::GoBack => {
                if !self.step_back(cx) {
                    cx.emit(RemoteServersModalEvent::Close);
                }
            }
        }
    }

    fn handle_save_server_nickname(&mut self, cx: &mut Context<Self>) {
        let trimmed = self.nickname_input.read(cx).text().trim().to_string();
        let new_nick = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        if let RemoteSubView::ServerOptions(ref mut opts) = self.state.subview {
            if let ServerConnection::Ssh(ref mut conn) = opts.server {
                let host = conn.host.clone();
                conn.nickname = new_nick.clone();
                if let Some(stored) = self.store.find_ssh_connection_mut(&host) {
                    stored.nickname = new_nick;
                }
                let _ = self.store.save();
                cx.emit(RemoteServersModalEvent::StoreChanged(Box::new(
                    self.store.clone(),
                )));
            }
        }
        self.nickname_editing = false;
        self.nickname_input.update(cx, |input, cx| input.clear(cx));
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = &event.keystroke.modifiers;
        let no_cmd = !mods.control && !mods.alt && !mods.platform;
        let key = event.keystroke.key.as_str();
        let resolved = self
            .keymap
            .resolve_gpui_keystroke(&event.keystroke, &KeyContext::RemoteServers);

        if matches!(resolved, Some(KeyAction::Dismiss | KeyAction::Back)) {
            if !self.dismiss_top_layer(cx) {
                cx.emit(RemoteServersModalEvent::Close);
            }
            cx.stop_propagation();
            return;
        }

        let is_tab = (no_cmd && key == "tab") || resolved == Some(KeyAction::TabComplete);
        if is_tab && matches!(self.state.subview, RemoteSubView::FolderPicker(_)) {
            self.handle_folder_tab_complete(cx);
            cx.stop_propagation();
            return;
        }

        let is_down = (no_cmd && key == "down") || resolved == Some(KeyAction::SelectNext);
        let is_up = (no_cmd && key == "up") || resolved == Some(KeyAction::SelectPrev);
        if is_down || is_up {
            match &mut self.state.subview {
                RemoteSubView::List => {
                    let total =
                        collect_server_list_items(&self.state.search_query, &self.store).len();
                    step_selected_index(&mut self.state.selected_index, total, is_down, is_up);
                }
                RemoteSubView::WslPicker => {
                    let total = self.wsl_state.distros().len();
                    step_selected_index(&mut self.wsl_selected_index, total, is_down, is_up);
                }
                RemoteSubView::SshPicker(ssh_state)
                    if matches!(ssh_state.stage, SshPickerStage::Input) =>
                {
                    let (_, _, _, total) = filter_ssh_suggestions(ssh_state);
                    step_selected_index(&mut ssh_state.selected_index, total, is_down, is_up);
                }
                RemoteSubView::FolderPicker(folder_state) => {
                    let (_, _, _, _, total) = folder_picker_view_items(folder_state);
                    step_selected_index(&mut folder_state.selected_index, total, is_down, is_up);
                }
                RemoteSubView::ServerOptions(opts_state) if !self.nickname_editing => {
                    let total = ServerOptionItem::list_for_server(&opts_state.server).len();
                    step_selected_index(&mut opts_state.selected_index, total, is_down, is_up);
                }
                RemoteSubView::SshPicker(_)
                | RemoteSubView::DevContainerPicker(_)
                | RemoteSubView::ServerOptions(_) => {}
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }

        let is_enter = (no_cmd && key == "enter") || resolved == Some(KeyAction::ConfirmSelection);
        if is_enter {
            match &self.state.subview {
                RemoteSubView::List => {
                    let items = collect_server_list_items(&self.state.search_query, &self.store);
                    if let Some(item) = items.get(self.state.selected_index) {
                        let action = item.action.clone();
                        self.handle_list_action(action, cx);
                    }
                }
                RemoteSubView::WslPicker => {
                    if let Some(distro) = self
                        .wsl_state
                        .distros()
                        .get(self.wsl_selected_index)
                        .cloned()
                    {
                        self.handle_wsl_select_distro(distro, cx);
                    }
                }
                RemoteSubView::SshPicker(ssh_state) => match &ssh_state.stage {
                    SshPickerStage::Input => {
                        let (query_trimmed, matched, has_custom, _) =
                            filter_ssh_suggestions(ssh_state);
                        let chosen = if has_custom {
                            if ssh_state.selected_index == 0 {
                                Some(query_trimmed)
                            } else {
                                matched.get(ssh_state.selected_index - 1).cloned()
                            }
                        } else {
                            matched.get(ssh_state.selected_index).cloned()
                        };
                        if let Some(target) = chosen {
                            self.start_ssh_interactive_connect(target, cx);
                        }
                    }
                    SshPickerStage::HostKeyVerification { .. } => {
                        self.handle_ssh_submit_hostkey(cx);
                    }
                    SshPickerStage::PasswordPrompt { .. } => {
                        self.handle_ssh_submit_password(cx);
                    }
                    SshPickerStage::Connecting { .. } => {}
                },
                RemoteSubView::FolderPicker(folder_state) => {
                    let (dir, _suffix, matched, show_open_this_dir, _total) =
                        folder_picker_view_items(folder_state);
                    let target_dir = if show_open_this_dir {
                        if folder_state.selected_index == 0 {
                            Some(dir)
                        } else {
                            matched
                                .get(folder_state.selected_index - 1)
                                .map(|f| join_unix_path(&dir, f))
                        }
                    } else if let Some(folder) = matched.get(folder_state.selected_index) {
                        Some(join_unix_path(&dir, folder))
                    } else if !folder_state.path_query.trim().is_empty() {
                        Some(folder_state.path_query.trim().to_string())
                    } else {
                        None
                    };
                    if let Some(target) = target_dir {
                        self.handle_folder_open_dir(target, cx);
                    }
                }
                RemoteSubView::ServerOptions(opts_state) => {
                    if self.nickname_editing {
                        self.handle_save_server_nickname(cx);
                    } else {
                        let items = ServerOptionItem::list_for_server(&opts_state.server);
                        if let Some(item) = items.get(opts_state.selected_index) {
                            let action = item.action.clone();
                            self.handle_server_option_action(action, cx);
                        }
                    }
                }
                RemoteSubView::DevContainerPicker(_) => {}
            }
            cx.stop_propagation();
        }
    }
}

impl EventEmitter<RemoteServersModalEvent> for RemoteServersModal {}

impl Focusable for RemoteServersModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RemoteServersModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_inputs_from_state(cx);

        let vp = window.viewport_size();
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));

        let weak_dismiss = cx.entity().downgrade();
        let weak_back = cx.entity().downgrade();
        let weak_list = cx.entity().downgrade();
        let weak_wsl = cx.entity().downgrade();
        let weak_ssh_target = cx.entity().downgrade();
        let weak_ssh_hostkey = cx.entity().downgrade();
        let weak_ssh_cancel = cx.entity().downgrade();
        let weak_ssh_pw = cx.entity().downgrade();
        let weak_ssh_mask = cx.entity().downgrade();
        let weak_dc_retry = cx.entity().downgrade();
        let weak_folder_open = cx.entity().downgrade();
        let weak_srv_opt = cx.entity().downgrade();
        let weak_nick_save = cx.entity().downgrade();
        let weak_nick_cancel = cx.entity().downgrade();

        let list_search_fallback = self.list_search_input.read(cx).state().clone();
        let ssh_host_fallback = self.ssh_host_input.read(cx).state().clone();
        let ssh_hostkey_fallback = self.ssh_hostkey_input.read(cx).state().clone();
        let ssh_password_fallback = self.ssh_password_input.read(cx).state().clone();
        let folder_path_fallback = self.folder_path_input.read(cx).state().clone();
        let nickname_fallback = self
            .nickname_editing
            .then(|| self.nickname_input.read(cx).state().clone());
        let active_remote_entity = self.active_input_entity().cloned();

        let modal = render_remote_servers_modal_interactive(
            RemoteModalViewProps {
                state: &self.state,
                placement: self.placement,
                store: &self.store,
                list_search_input: &list_search_fallback,
                ssh_host_input: &ssh_host_fallback,
                ssh_hostkey_input: &ssh_hostkey_fallback,
                ssh_password_input: &ssh_password_fallback,
                folder_path_input: &folder_path_fallback,
                nickname_input: nickname_fallback.as_ref(),
                wsl_discovery: &self.wsl_state,
                wsl_selected_index: self.wsl_selected_index,
                folder_loading: self.folder_loading,
                can_retry_devcontainer: self.last_devcontainer_folder.is_some(),
                viewport_size,
            },
            &self.theme,
            RemoteModalCallbacks {
                on_dismiss: Some(Rc::new(move |_window, cx| {
                    let _ = weak_dismiss.update(cx, |_this, cx| {
                        cx.emit(RemoteServersModalEvent::Close);
                    });
                })),
                on_back: Some(Rc::new(move |_window, cx| {
                    let _ = weak_back.update(cx, |this, cx| {
                        if !this.step_back(cx) {
                            cx.emit(RemoteServersModalEvent::Close);
                        }
                    });
                })),
                on_list_select: Some(Rc::new(move |action, _window, cx| {
                    let _ = weak_list.update(cx, |this, cx| {
                        this.handle_list_action(action, cx);
                    });
                })),
                on_wsl_select: Some(Rc::new(move |distro, _window, cx| {
                    let _ = weak_wsl.update(cx, |this, cx| {
                        this.handle_wsl_select_distro(distro, cx);
                    });
                })),
                on_ssh_select_target: Some(Rc::new(move |target, _window, cx| {
                    let _ = weak_ssh_target.update(cx, |this, cx| {
                        this.start_ssh_interactive_connect(target, cx);
                    });
                })),
                on_ssh_submit_hostkey: Some(Rc::new(move |_window, cx| {
                    let _ = weak_ssh_hostkey.update(cx, |this, cx| {
                        this.handle_ssh_submit_hostkey(cx);
                    });
                })),
                on_ssh_cancel_stage: Some(Rc::new(move |_window, cx| {
                    let _ = weak_ssh_cancel.update(cx, |this, cx| {
                        this.handle_ssh_cancel_stage(cx);
                    });
                })),
                on_ssh_submit_password: Some(Rc::new(move |_window, cx| {
                    let _ = weak_ssh_pw.update(cx, |this, cx| {
                        this.handle_ssh_submit_password(cx);
                    });
                })),
                on_ssh_toggle_mask: Some(Rc::new(move |_window, cx| {
                    let _ = weak_ssh_mask.update(cx, |this, cx| {
                        this.handle_ssh_toggle_password_mask(cx);
                    });
                })),
                on_devcontainer_retry: Some(Rc::new(move |_window, cx| {
                    let _ = weak_dc_retry.update(cx, |this, cx| {
                        this.handle_devcontainer_retry(cx);
                    });
                })),
                on_folder_open_dir: Some(Rc::new(move |dir, _window, cx| {
                    let _ = weak_folder_open.update(cx, |this, cx| {
                        this.handle_folder_open_dir(dir, cx);
                    });
                })),
                on_server_option: Some(Rc::new(move |opt_action, _window, cx| {
                    let _ = weak_srv_opt.update(cx, |this, cx| {
                        this.handle_server_option_action(opt_action, cx);
                    });
                })),
                on_save_nickname: Some(Rc::new(move |_window, cx| {
                    let _ = weak_nick_save.update(cx, |this, cx| {
                        this.handle_save_server_nickname(cx);
                    });
                })),
                on_cancel_nickname: Some(Rc::new(move |_window, cx| {
                    let _ = weak_nick_cancel.update(cx, |this, cx| {
                        this.nickname_editing = false;
                        this.nickname_input.update(cx, |input, cx| input.clear(cx));
                        cx.notify();
                    });
                })),
                on_active_input_paint: None,
                active_input_entity: active_remote_entity,
            },
        );

        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus_handle)
            .key_context("RemoteServers")
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(modal)
    }
}

#[cfg(test)]
mod remote_integration_tests {
    use super::*;
    use crate::shell::GpuiShellRoot;
    use gpui::{point, px, size, VisualContext};
    use uwu_core_workspace::{SourceType, Workspace, WorkspaceLocation, WorkspaceStore};
    use uwu_driver_transport::SshInteractiveEvent;
    use uwu_ui_core::actions::AppAction;
    use uwu_ui_core::overlay::{OverlayLayer, RemoteModalPlacement};

    #[gpui::test]
    fn stage6_server_list_live_search_keyboard_and_click_navigation(cx: &mut gpui::TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        view.update(cx, |shell, cx| {
            let mut ssh = uwu_core_workspace::SshConnection::new("10.0.0.42")
                .with_user("deploy")
                .with_nickname("Staging Cluster");
            ssh.add_project("/srv/payments");
            shell.workspace_store.ssh_connections.push(ssh);
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
        });
        cx.refresh().expect("refresh remote servers list");

        // Type filter query into live search input
        cx.simulate_input("staging");
        cx.refresh().expect("refresh filtered remote servers list");

        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            assert_eq!(st.search_query, "staging");
            let items = collect_server_list_items(&st.search_query, &shell.workspace_store);
            assert_eq!(
                items.len(),
                3,
                "Expected /srv/payments, Open Folder, View Server Options"
            );
            assert_eq!(st.selected_index, 0);
        });

        // Arrow Down wraps through filtered items and Enter opens saved project workspace
        cx.simulate_keystrokes("down down down");
        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            assert_eq!(
                st.selected_index, 0,
                "3 downs over 3 items must wrap back to index 0"
            );
        });

        // Click row 2 ("View Server Options")
        let opts_bounds = cx
            .debug_bounds("remote-list-item-2")
            .expect("View Server Options row bounds");
        cx.simulate_click(opts_bounds.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after clicking server options");

        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            assert!(matches!(st.subview, RemoteSubView::ServerOptions(_)));
        });

        // Escape pops back to List, then clicking row 0 (/srv/payments) opens remote workspace
        cx.simulate_keystrokes("escape");
        cx.refresh().expect("refresh back to list");
        let proj_bounds = cx
            .debug_bounds("remote-list-item-0")
            .expect("saved project row bounds");
        cx.simulate_click(proj_bounds.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after opening remote project");

        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            let active = shell
                .active_session()
                .expect("remote workspace session opened");
            assert_eq!(active.session.name, "payments");
            assert!(matches!(
                active.session.location,
                WorkspaceLocation::Remote(RemoteConnectionOptions::Ssh(_))
            ));
        });
    }

    #[gpui::test]
    fn stage6_ssh_picker_multistage_hostkey_password_inline_error_and_cancel_h6_1(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        // Open RemoteServersModal and enter SshPicker
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.navigate_subview_for_test(
                    RemoteSubView::SshPicker(SshPickerState::new(vec!["prod-box".to_string()])),
                    cx,
                );
            });
        });
        cx.refresh().expect("refresh ssh input stage");

        // Invalid SSH command shows Inline Error Banner inside modal (zero toasts!)
        cx.simulate_input("ssh -p notaport");
        cx.simulate_keystrokes("enter");
        cx.refresh().expect("refresh invalid ssh input error");

        assert!(
            cx.debug_bounds("ssh-input-inline-error").is_some(),
            "Invalid SSH address must render inline error banner inside modal"
        );
        view.read_with(cx, |shell, _| {
            assert!(
                shell.collect_visible_toasts().is_empty(),
                "SSH parse/connection error must stay inside modal, not emit a toast"
            );
        });

        // Simulate live HostKeyVerification stage backed by an ActiveSshSession channel
        let (resp_tx, resp_rx) = std::sync::mpsc::channel::<String>();
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_flag_clone = Arc::clone(&cancel_flag);
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let mut active =
                    ActiveSshSession::new(cancel_flag_clone, cx.spawn(async move |_, _| {}));
                active.pending_response = Some(resp_tx);
                m.set_ssh_session_for_test(Some(active));
                if let RemoteSubView::SshPicker(ref mut ssh) = m.state_mut().subview {
                    ssh.parsed_options = Some(SshConnectionOptions::new("prod-box", "/"));
                    ssh.stage = SshPickerStage::HostKeyVerification {
                        prompt_message: "ED25519 key fingerprint is SHA256:abc123. Continue?"
                            .to_string(),
                        user_input: String::new(),
                    };
                }
                cx.notify();
            });
        });
        cx.refresh().expect("refresh hostkey stage");

        cx.simulate_input("yes");
        let confirm_btn = cx
            .debug_bounds("ssh-hostkey-confirm-btn")
            .expect("hostkey confirm button bounds");
        cx.simulate_click(confirm_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after hostkey confirm");

        assert_eq!(resp_rx.try_recv().ok().as_deref(), Some("yes"));
        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            assert!(matches!(
                st.subview,
                RemoteSubView::SshPicker(SshPickerState {
                    stage: SshPickerStage::Connecting { .. },
                    ..
                })
            ));
        });

        // Simulate PasswordPrompt with inline error banner from failed attempt
        let (pw_tx, pw_rx) = std::sync::mpsc::channel::<String>();
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let mut active = ActiveSshSession::new(
                    Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    cx.spawn(async move |_, _| {}),
                );
                active.pending_response = Some(pw_tx);
                m.set_ssh_session_for_test(Some(active));
                if let RemoteSubView::SshPicker(ref mut ssh) = m.state_mut().subview {
                    ssh.stage = SshPickerStage::PasswordPrompt {
                        prompt_message: "deploy@prod-box's password:".to_string(),
                        password_input: String::new(),
                        is_masked: true,
                        error_message: Some("Permission denied, please try again.".to_string()),
                    };
                }
                cx.notify();
            });
        });
        cx.refresh().expect("refresh password prompt stage");

        assert!(
            cx.debug_bounds("ssh-password-inline-error").is_some(),
            "PasswordPrompt must render inline error banner inside modal"
        );
        view.read_with(cx, |shell, _| {
            assert!(shell.collect_visible_toasts().is_empty());
        });

        // Toggle password visibility mask via button click
        let toggle_mask = cx
            .debug_bounds("ssh-password-toggle-mask-btn")
            .expect("toggle mask button bounds");
        cx.simulate_click(toggle_mask.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh unmasked password");
        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            assert!(matches!(
                st.subview,
                RemoteSubView::SshPicker(SshPickerState {
                    stage: SshPickerStage::PasswordPrompt {
                        is_masked: false,
                        ..
                    },
                    ..
                })
            ));
        });

        // Type retry password and submit cleanly without spawning duplicate session
        cx.simulate_input("s3cr3t!");
        let connect_btn = cx
            .debug_bounds("ssh-password-connect-btn")
            .expect("password connect button bounds");
        cx.simulate_click(connect_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after password submit");
        assert_eq!(pw_rx.try_recv().ok().as_deref(), Some("s3cr3t!"));

        // Cancel from PasswordPrompt sets cancel_flag and returns cleanly to Input
        let cancel_flag2 = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_flag2_clone = Arc::clone(&cancel_flag2);
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.set_ssh_session_for_test(Some(ActiveSshSession::new(
                    cancel_flag2_clone,
                    cx.spawn(async move |_, _| {}),
                )));
                if let RemoteSubView::SshPicker(ref mut ssh) = m.state_mut().subview {
                    ssh.stage = SshPickerStage::PasswordPrompt {
                        prompt_message: "deploy@prod-box's password:".to_string(),
                        password_input: String::new(),
                        is_masked: true,
                        error_message: None,
                    };
                }
                cx.notify();
            });
        });
        cx.refresh().expect("refresh password stage before cancel");
        let cancel_btn = cx
            .debug_bounds("ssh-password-cancel-btn")
            .expect("password cancel button bounds");
        cx.simulate_click(cancel_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after password cancel");

        assert!(
            cancel_flag2.load(Ordering::SeqCst),
            "Canceling SSH AskPass stage must flip cancel_flag to prevent leaked child processes"
        );
        view.read_with(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            assert!(!modal.has_ssh_session());
            assert!(matches!(
                modal.state().subview,
                RemoteSubView::SshPicker(SshPickerState {
                    stage: SshPickerStage::Input,
                    ..
                })
            ));
        });
    }

    #[gpui::test]
    fn stage6_devcontainer_picker_inline_error_retry_back_and_nonblocking_h6_2(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        // Trigger ConnectDevContainer with no local workspace -> inline error banner, zero toasts
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.handle_list_action_for_test(ServerListAction::ConnectDevContainer, cx);
            });
        });
        cx.refresh().expect("refresh devcontainer error view");

        assert!(
            cx.debug_bounds("devcontainer-inline-error-banner")
                .is_some(),
            "DevContainer error must render inline error banner inside modal"
        );
        view.read_with(cx, |shell, _| {
            assert!(shell.collect_visible_toasts().is_empty());
        });

        // Click Back button returns to List
        let back_btn = cx
            .debug_bounds("devcontainer-error-back-btn")
            .expect("devcontainer back button bounds");
        cx.simulate_click(back_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after devcontainer back");

        view.read_with(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            assert_eq!(modal.state().subview, RemoteSubView::List);
            assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
        });

        // Retry flow when a local folder was previously probed
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.set_last_devcontainer_folder_for_test(Some(
                    "/tmp/nonexistent-devcontainer".to_string(),
                ));
                m.navigate_subview_for_test(
                    RemoteSubView::DevContainerPicker(DevContainerPickerState::error(
                        "Docker daemon unreachable",
                    )),
                    cx,
                );
            });
        });
        cx.refresh().expect("refresh devcontainer error with retry");

        let retry_btn = cx
            .debug_bounds("devcontainer-error-retry-btn")
            .expect("devcontainer retry button bounds");
        cx.simulate_click(retry_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after clicking retry");

        view.update(cx, |shell, cx| {
            let subview = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state()
                .subview
                .clone();
            assert!(matches!(
                subview,
                RemoteSubView::DevContainerPicker(DevContainerPickerState {
                    stage: DevContainerPickerStage::Connecting { .. }
                        | DevContainerPickerStage::Error(_)
                })
            ));
            assert!(shell.collect_visible_toasts().is_empty());
            assert!(shell.dispatch_action(AppAction::CloseRemoteServersModal, cx));
        });
    }

    #[gpui::test]
    fn stage6_folder_picker_tab_drilldown_and_enter_open_workspace(cx: &mut gpui::TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let server = ServerConnection::Ssh(
            uwu_core_workspace::SshConnection::new("prod-api.internal").with_nickname("Prod API"),
        );
        cache_directories(
            &server,
            "/srv",
            vec!["auth-api".to_string(), "billing-api".to_string()],
        );
        cache_directories(
            &server,
            "/srv/auth-api",
            vec!["logs".to_string(), "src".to_string()],
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.navigate_subview_for_test(
                    RemoteSubView::FolderPicker(FolderPickerState::new(
                        server.clone(),
                        "/srv",
                        vec!["auth-api".to_string(), "billing-api".to_string()],
                    )),
                    cx,
                );
            });
        });
        cx.refresh().expect("refresh folder picker");

        // Tab drills down into the first subfolder ("/srv/auth-api/") and loads cached children
        cx.simulate_keystrokes("tab");
        cx.refresh().expect("refresh after tab drill-down");

        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            if let RemoteSubView::FolderPicker(ref fp) = st.subview {
                assert_eq!(fp.path_query, "/srv/auth-api/");
                assert_eq!(fp.current_dir, "/srv/auth-api");
                assert_eq!(fp.entries, vec!["logs", "src"]);
                assert_eq!(fp.selected_index, 0);
            } else {
                panic!("Expected FolderPicker subview after Tab drill-down");
            }
        });

        // Enter on "open this directory" opens workspace and closes modal
        cx.simulate_keystrokes("enter");
        cx.refresh().expect("refresh after enter open workspace");

        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            let active = shell
                .active_session()
                .expect("workspace opened from folder picker");
            assert_eq!(active.session.name, "auth-api");
            assert_eq!(active.session.location.working_dir(), "/srv/auth-api");
        });
    }

    #[gpui::test]
    fn stage6_server_options_copy_address_edit_nickname_remove_and_goback(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let ssh = uwu_core_workspace::SshConnection::new("10.1.2.3")
            .with_user("ops")
            .with_port(2222);
        let server = ServerConnection::Ssh(ssh.clone());

        view.update(cx, |shell, cx| {
            shell.workspace_store.ssh_connections.push(ssh);
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.navigate_subview_for_test(
                    RemoteSubView::ServerOptions(ServerOptionsState {
                        server: server.clone(),
                        selected_index: 0,
                        copied_flash_time: None,
                    }),
                    cx,
                );
            });
        });
        cx.refresh().expect("refresh server options");

        // Option 1 is Copy Server Address
        let copy_row = cx
            .debug_bounds("remote-server-option-1")
            .expect("copy address row bounds");
        cx.simulate_click(copy_row.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after copy address");

        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("ops@10.1.2.3:2222")
        );
        view.read_with(cx, |shell, cx| {
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            if let RemoteSubView::ServerOptions(ref opts) = st.subview {
                assert!(opts.copied_flash_time.is_some());
            } else {
                panic!("Expected ServerOptions subview");
            }
        });

        // Option 0 is Add/Edit Nickname -> edit and save
        let nick_row = cx
            .debug_bounds("remote-server-option-0")
            .expect("edit nickname row bounds");
        cx.simulate_click(nick_row.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh nickname editor");

        cx.simulate_input("Primary Edge");
        let save_btn = cx
            .debug_bounds("remote-nickname-save-btn")
            .expect("save nickname button bounds");
        cx.simulate_click(save_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after saving nickname");

        view.read_with(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            assert!(!modal.is_nickname_editing());
            let stored = shell
                .workspace_store
                .find_ssh_connection("10.1.2.3")
                .expect("stored SSH connection");
            assert_eq!(stored.nickname.as_deref(), Some("Primary Edge"));
        });

        // Option 2 is Remove Server -> removes from store and navigates back to List
        let remove_row = cx
            .debug_bounds("remote-server-option-2")
            .expect("remove server row bounds");
        cx.simulate_click(remove_row.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after removing server");

        view.read_with(cx, |shell, cx| {
            assert!(shell
                .workspace_store
                .find_ssh_connection("10.1.2.3")
                .is_none());
            let st = shell
                .remote_modal_entity()
                .expect("remote modal")
                .read(cx)
                .state();
            assert_eq!(st.subview, RemoteSubView::List);
        });
    }

    #[gpui::test]
    fn stage6_placement_topleft_vs_topcenter_focus_trap_and_800x500_clamping(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        // Open a workspace first so we can verify background shortcuts do NOT leak
        let ws = Workspace::new(
            "bg-session",
            WorkspaceLocation::local("/tmp/bg-session"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::ToggleRemoteServersModal, cx));
        });
        cx.refresh().expect("refresh TopLeft remote modal");

        let tl_bounds = cx
            .debug_bounds("remote-servers-modal-panel")
            .expect("TopLeft remote modal bounds");
        assert!(
            f32::from(tl_bounds.left()) < 100.0,
            "ToggleRemoteServersModal must anchor TopLeft (bounds={tl_bounds:?})"
        );

        // Background FocusFilter shortcut (Ctrl+F) must NOT steal focus while RemoteServersModal is open
        cx.simulate_keystrokes("ctrl-f");
        view.read_with(cx, |shell, _| {
            assert!(
                !shell.search_focused,
                "Background search bar must not capture Ctrl+F while RemoteServersModal is open"
            );
            assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
        });

        // Switch to TopCenter via OpenRemoteServersModal
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
        });
        cx.refresh().expect("refresh TopCenter remote modal");

        let tc_bounds = cx
            .debug_bounds("remote-servers-modal-panel")
            .expect("TopCenter remote modal bounds");
        assert!(
            f32::from(tc_bounds.left()) > f32::from(tl_bounds.left()) + 200.0,
            "OpenRemoteServersModal must center horizontally (tc={tc_bounds:?}, tl={tl_bounds:?})"
        );

        // Verify 800x500 viewport clamping with 20 saved SSH servers
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                for i in 0..20 {
                    m.store_mut()
                        .ssh_connections
                        .push(uwu_core_workspace::SshConnection::new(format!(
                            "node-{i}.internal"
                        )));
                }
                cx.notify();
            });
        });
        cx.refresh().expect("refresh 800x500 remote servers modal");

        let clamped = cx
            .debug_bounds("remote-servers-modal-panel")
            .expect("clamped remote modal bounds at 800x500");
        assert!(
            f32::from(clamped.right()) <= 800.0 && f32::from(clamped.bottom()) <= 500.0,
            "RemoteServersModal must clamp cleanly inside 800x500 viewport (bounds={clamped:?})"
        );

        // Clicking backdrop outside the panel (and clear of 6px window resize border) dismisses and resets the modal
        cx.simulate_click(point(px(20.0), px(450.0)), gpui::Modifiers::none());
        cx.refresh().expect("refresh after backdrop click");
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            assert_eq!(shell.remote_modal_state().subview, RemoteSubView::List);
        });
    }

    // =========================================================================
    // Stage 6 Auditor Defect Regression Tests (Fixes 1-7)
    // =========================================================================

    #[gpui::test]
    fn stage6_audit_fix1_escape_during_active_ssh_stages_returns_to_input(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let stages = [
            SshPickerStage::Connecting {
                status_message: "Connecting to prod...".to_string(),
            },
            SshPickerStage::HostKeyVerification {
                prompt_message: "ED25519 fingerprint SHA256:xyz".to_string(),
                user_input: String::new(),
            },
            SshPickerStage::PasswordPrompt {
                prompt_message: "Password:".to_string(),
                password_input: String::new(),
                is_masked: true,
                error_message: None,
            },
        ];

        for stage in stages {
            let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag_clone = Arc::clone(&cancel_flag);
            view.update(cx, |shell, cx| {
                assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
                let modal = shell.remote_modal_entity().expect("remote modal").clone();
                modal.update(cx, |m, cx| {
                    let mut ssh = SshPickerState::new(vec!["prod".to_string()]);
                    ssh.stage = stage;
                    m.navigate_subview_for_test(RemoteSubView::SshPicker(ssh), cx);
                    m.set_ssh_session_for_test(Some(ActiveSshSession::new(
                        flag_clone,
                        cx.spawn(async move |_, _| {}),
                    )));
                });
            });
            cx.refresh().expect("refresh active ssh stage");

            // First Escape cancels SSH stage and returns to SshPickerStage::Input (stays in SshPicker)
            cx.simulate_keystrokes("escape");
            assert!(
                cancel_flag.load(Ordering::SeqCst),
                "Escape on active SSH stage must set cancel_flag"
            );
            view.read_with(cx, |shell, cx| {
                assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
                let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
                assert!(!modal.has_ssh_session());
                assert!(matches!(
                    modal.state().subview,
                    RemoteSubView::SshPicker(SshPickerState {
                        stage: SshPickerStage::Input,
                        ..
                    })
                ));
            });

            // Second Escape on Input pops back to List
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |shell, cx| {
                assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
                let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
                assert_eq!(modal.state().subview, RemoteSubView::List);
            });

            // Third Escape on List closes modal
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |shell, _| {
                assert!(!shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            });
        }
    }

    #[gpui::test]
    fn stage6_audit_fix2_back_from_folder_picker_after_ssh_connect_restores_input_stage(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let opts = SshConnectionOptions::new("prod-api.internal", "/");
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let mut ssh = SshPickerState::new(vec!["prod-api.internal".to_string()]);
                ssh.parsed_options = Some(opts.clone());
                ssh.error_message = Some("stale error".to_string());
                ssh.stage = SshPickerStage::Connecting {
                    status_message: "Connecting...".to_string(),
                };
                m.navigate_subview_for_test(RemoteSubView::SshPicker(ssh), cx);

                let keep_running = m.handle_ssh_interactive_event_for_test(
                    SshInteractiveEvent::Connected(uwu_driver_transport::SshConnectionSuccess {
                        initial_dir: "/srv".to_string(),
                        entries: vec!["api".to_string()],
                    }),
                    &opts,
                    cx,
                );
                assert!(!keep_running);
                assert!(matches!(m.state().subview, RemoteSubView::FolderPicker(_)));
            });
        });
        cx.refresh()
            .expect("refresh folder picker after ssh connect");

        // Escape from FolderPicker must restore SshPicker in clean Input stage (NOT dead Connecting)
        cx.simulate_keystrokes("escape");
        cx.refresh().expect("refresh back to ssh picker");
        view.read_with(cx, |shell, cx| {
            assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            match &modal.state().subview {
                RemoteSubView::SshPicker(ssh) => {
                    assert_eq!(ssh.stage, SshPickerStage::Input);
                    assert_eq!(ssh.error_message, None);
                    assert!(ssh.focus_input);
                }
                other => panic!("Expected SshPicker(Input), got {other:?}"),
            }
        });
    }

    #[gpui::test]
    fn stage6_audit_fix3_unexpected_ssh_worker_disconnect_recovers_with_inline_error(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let opts = SshConnectionOptions::new("broken-worker.internal", "/");
        let (tx, rx) = tokio_mpsc::unbounded_channel::<SshInteractiveEvent>();
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let mut ssh = SshPickerState::new(Vec::new());
                ssh.parsed_options = Some(opts.clone());
                ssh.stage = SshPickerStage::Connecting {
                    status_message: "Connecting...".to_string(),
                };
                m.navigate_subview_for_test(RemoteSubView::SshPicker(ssh), cx);
                m.attach_ssh_event_stream_for_test(opts, cancel_flag, rx, cx);
            });
        });

        // Drop sender unexpectedly without emitting Connected/Failed
        drop(tx);
        cx.run_until_parked();
        cx.refresh()
            .expect("refresh after unexpected ssh disconnect");

        view.read_with(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            assert!(!modal.has_ssh_session());
            assert!(shell.collect_visible_toasts().is_empty());
            match &modal.state().subview {
                RemoteSubView::SshPicker(ssh) => {
                    assert_eq!(ssh.stage, SshPickerStage::Input);
                    assert!(
                        ssh.error_message
                            .as_deref()
                            .is_some_and(|m| m.contains("terminated unexpectedly")),
                        "Unexpected worker disconnect must show inline error, got {:?}",
                        ssh.error_message
                    );
                }
                other => panic!("Expected SshPicker(Input), got {other:?}"),
            }
        });
        assert!(
            cx.debug_bounds("ssh-input-inline-error").is_some(),
            "Unexpected disconnect error must render inline error banner"
        );
    }

    #[gpui::test]
    fn stage6_audit_fix4_invalid_hostkey_input_shows_inline_error_and_clears_on_edit(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let (resp_tx, resp_rx) = std::sync::mpsc::channel::<String>();
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let mut ssh = SshPickerState::new(Vec::new());
                ssh.parsed_options = Some(SshConnectionOptions::new("hostkey-test", "/"));
                ssh.stage = SshPickerStage::HostKeyVerification {
                    prompt_message: "Fingerprint SHA256:testkey. Continue?".to_string(),
                    user_input: String::new(),
                };
                m.navigate_subview_for_test(RemoteSubView::SshPicker(ssh), cx);
                let mut active = ActiveSshSession::new(cancel_flag, cx.spawn(async move |_, _| {}));
                active.pending_response = Some(resp_tx);
                m.set_ssh_session_for_test(Some(active));
            });
        });
        cx.refresh().expect("refresh hostkey verification");

        // Invalid input ("maybe") triggers inline error banner and stays in HostKeyVerification
        cx.simulate_input("maybe");
        cx.simulate_keystrokes("enter");
        cx.refresh().expect("refresh invalid hostkey error");

        assert!(
            cx.debug_bounds("ssh-hostkey-inline-error").is_some(),
            "Invalid hostkey input must render inline error banner"
        );
        view.read_with(cx, |shell, cx| {
            assert!(shell.collect_visible_toasts().is_empty());
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            match &modal.state().subview {
                RemoteSubView::SshPicker(ssh) => {
                    assert!(matches!(
                        ssh.stage,
                        SshPickerStage::HostKeyVerification { .. }
                    ));
                    assert_eq!(
                        ssh.error_message.as_deref(),
                        Some("Please type 'yes' or 'no' to continue.")
                    );
                }
                other => panic!("Expected SshPicker(HostKeyVerification), got {other:?}"),
            }
        });

        // Editing input clears the inline error banner immediately
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input("yes");
        cx.refresh().expect("refresh after editing hostkey input");
        view.read_with(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            if let RemoteSubView::SshPicker(ref ssh) = modal.state().subview {
                assert_eq!(ssh.error_message, None);
            }
        });

        // Valid "yes" submits cleanly
        cx.simulate_keystrokes("enter");
        assert_eq!(resp_rx.try_recv().ok().as_deref(), Some("yes"));
        view.read_with(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").read(cx);
            assert!(matches!(
                modal.state().subview,
                RemoteSubView::SshPicker(SshPickerState {
                    stage: SshPickerStage::Connecting { .. },
                    error_message: None,
                    ..
                })
            ));
        });
    }

    #[gpui::test]
    fn stage6_audit_fix5_header_remote_breadcrumb_toggles_remote_servers_modal(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        // Local workspace must NOT render remote server breadcrumb
        let local_ws = Workspace::new(
            "local-app",
            WorkspaceLocation::local("/tmp/local-app"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(local_ws)), cx));
        });
        cx.refresh().expect("refresh local header");
        assert!(cx.debug_bounds("header-remote-server-btn").is_none());

        // Docker workspace must NOT render remote server breadcrumb (uses Docker Source Switcher pill)
        let docker_ws = Workspace::new(
            "devc-app",
            WorkspaceLocation::remote(RemoteConnectionOptions::Docker(
                uwu_core_workspace::DockerConnectionOptions::new("dev-api-1", "/workspace")
                    .with_devcontainer(true),
            )),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(docker_ws)), cx));
        });
        cx.refresh().expect("refresh docker header");
        assert!(cx.debug_bounds("header-remote-server-btn").is_none());

        // SSH remote workspace MUST render remote server breadcrumb & click opens TopLeft modal
        let ssh_ws = Workspace::new(
            "payments",
            WorkspaceLocation::remote(RemoteConnectionOptions::Ssh(SshConnectionOptions::new(
                "prod.internal",
                "/srv/payments",
            ))),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ssh_ws)), cx));
        });
        cx.refresh().expect("refresh ssh header");

        let btn_bounds = cx
            .debug_bounds("header-remote-server-btn")
            .expect("SSH session must render header-remote-server-btn breadcrumb");
        cx.simulate_click(btn_bounds.center(), gpui::Modifiers::none());
        cx.refresh()
            .expect("refresh after clicking remote breadcrumb");

        view.read_with(cx, |shell, _| {
            assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            assert_eq!(shell.remote_placement(), RemoteModalPlacement::TopLeft);
        });
    }

    #[test]
    fn stage6_audit_fix6_server_list_parity_hides_docker_and_gates_wsl_by_os() {
        let mut store = WorkspaceStore::default();
        store
            .ssh_connections
            .push(uwu_core_workspace::SshConnection::new("ssh-prod.internal"));
        store
            .wsl_connections
            .push(uwu_core_workspace::WslConnection::new("Ubuntu-24.04"));
        store
            .docker_connections
            .push(uwu_core_workspace::DockerConnection::new("dev-container-1"));

        let items = collect_server_list_items("", &store);
        assert!(
            items.iter().any(|i| matches!(
                i.action,
                ServerListAction::OpenFolder(ServerConnection::Ssh(_))
            )),
            "SSH connections must always be listed"
        );
        assert!(
            !items.iter().any(|i| matches!(
                i.action,
                ServerListAction::OpenFolder(ServerConnection::Docker(_))
                    | ServerListAction::ViewServerOptions(ServerConnection::Docker(_))
                    | ServerListAction::OpenServerPath {
                        server: ServerConnection::Docker(_),
                        ..
                    }
            )),
            "Docker connections must not be listed in ServerList (egui parity)"
        );

        let has_wsl = items.iter().any(|i| {
            matches!(
                i.action,
                ServerListAction::OpenFolder(ServerConnection::Wsl(_))
                    | ServerListAction::ViewServerOptions(ServerConnection::Wsl(_))
            )
        });
        #[cfg(target_os = "windows")]
        assert!(has_wsl, "WSL connections must be listed on Windows");
        #[cfg(not(target_os = "windows"))]
        assert!(
            !has_wsl,
            "WSL connections must be gated off on non-Windows (egui parity)"
        );
    }

    #[gpui::test]
    fn stage6_audit_fix7_long_multiline_errors_and_hostkey_prompts_stay_unclipped_at_800x500(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let long_error = (0..35)
            .map(|i| format!("Line {i}: Detailed diagnostic trace from remote transport daemon"))
            .collect::<Vec<_>>()
            .join("\n");

        // 1. DevContainerPicker long multi-line error at 800x500
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                m.set_last_devcontainer_folder_for_test(Some("/tmp/project".to_string()));
                m.navigate_subview_for_test(
                    RemoteSubView::DevContainerPicker(DevContainerPickerState::error(
                        long_error.clone(),
                    )),
                    cx,
                );
            });
        });
        cx.refresh()
            .expect("refresh long devcontainer error at 800x500");

        let dc_back = cx
            .debug_bounds("devcontainer-error-back-btn")
            .expect("devcontainer back button bounds");
        let dc_retry = cx
            .debug_bounds("devcontainer-error-retry-btn")
            .expect("devcontainer retry button bounds");
        assert!(
            f32::from(dc_back.bottom()) <= 500.0 && f32::from(dc_retry.bottom()) <= 500.0,
            "DevContainer action buttons must stay inside 800x500 (back={dc_back:?}, retry={dc_retry:?})"
        );

        // 2. SshPicker HostKeyVerification long fingerprint + inline error at 800x500
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let mut ssh = SshPickerState::new(Vec::new());
                ssh.parsed_options = Some(SshConnectionOptions::new("long-hostkey", "/"));
                ssh.error_message = Some("Please type 'yes' or 'no' to continue.".to_string());
                ssh.stage = SshPickerStage::HostKeyVerification {
                    prompt_message: long_error.clone(),
                    user_input: String::new(),
                };
                m.navigate_subview_for_test(RemoteSubView::SshPicker(ssh), cx);
            });
        });
        cx.refresh()
            .expect("refresh long hostkey prompt at 800x500");

        let hk_confirm = cx
            .debug_bounds("ssh-hostkey-confirm-btn")
            .expect("hostkey confirm button bounds");
        let hk_cancel = cx
            .debug_bounds("ssh-hostkey-cancel-btn")
            .expect("hostkey cancel button bounds");
        assert!(
            f32::from(hk_confirm.bottom()) <= 500.0 && f32::from(hk_cancel.bottom()) <= 500.0,
            "SSH hostkey buttons must stay inside 800x500 (confirm={hk_confirm:?}, cancel={hk_cancel:?})"
        );

        // 3. SshPicker Input long error + many suggested hosts at 800x500
        view.update(cx, |shell, cx| {
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let hosts = (0..15).map(|i| format!("ssh-node-{i}.internal")).collect();
                let mut ssh = SshPickerState::new(hosts);
                ssh.error_message = Some(long_error);
                m.navigate_subview_for_test(RemoteSubView::SshPicker(ssh), cx);
            });
        });
        cx.refresh()
            .expect("refresh long ssh input error at 800x500");

        let panel = cx
            .debug_bounds("remote-servers-modal-panel")
            .expect("ssh input panel bounds at 800x500");
        assert!(
            f32::from(panel.bottom()) <= 500.0 && f32::from(panel.right()) <= 800.0,
            "SSH input panel with long error must clamp inside 800x500 (panel={panel:?})"
        );
    }
}
