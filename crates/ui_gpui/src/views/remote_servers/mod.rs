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

use crate::components::ui::{TextInputPaintHandler, TextInputState};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
    Window,
};
use std::rc::Rc;
use uwu_core_workspace::WorkspaceStore;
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
