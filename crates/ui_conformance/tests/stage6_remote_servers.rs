//! Stage 6 External Conformance Tests:
//! Remote Servers Ecosystem (`views/remote_servers/{mod,types,helpers,server_list,server_options,
//! ssh_picker,wsl_picker,devcontainer_picker,folder_picker}`), `OverlayLayer::RemoteServersModal`,
//! `Open/Close/ToggleRemoteServersModal`, `TopLeft` vs `TopCenter` placement, Back-Stack Escape,
//! SSH Interactive AskPass & Inline Error Banner (H6.1), and Non-Blocking DevContainer Error (H6.2).

use gpui::TestAppContext;
use uwu_core_keymap::KeyContext;
use uwu_core_workspace::{
    ServerConnection, SshConnection, SshConnectionOptions, WorkspaceLocation, WorkspaceStore,
    WslConnection,
};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::{OverlayLayer, RemoteModalPlacement};
use uwu_ui_core::theme::presets;
use uwu_ui_gpui::theme::core_theme_to_gpui;
use uwu_ui_gpui::views::remote_servers::devcontainer_picker::render_devcontainer_picker_subview;
use uwu_ui_gpui::views::remote_servers::folder_picker::{
    filter_folder_entries, render_folder_picker_subview,
};
use uwu_ui_gpui::views::remote_servers::helpers::{
    calculate_adaptive_scroll_height, compute_remote_picker_origin, create_server_workspace,
    get_dir_and_suffix, join_unix_dir, join_unix_path, step_selected_index,
};
use uwu_ui_gpui::views::remote_servers::render_remote_servers_modal;
use uwu_ui_gpui::views::remote_servers::server_list::{
    collect_server_list_items, render_remote_list_subview, ServerListAction,
};
use uwu_ui_gpui::views::remote_servers::server_options::render_server_options_subview;
use uwu_ui_gpui::views::remote_servers::ssh_picker::{
    render_ssh_picker_subview, SshInteractiveSession,
};
use uwu_ui_gpui::views::remote_servers::types::{
    DevContainerPickerState, FolderPickerState, RemoteModalState, RemoteSubView,
    ServerOptionAction, ServerOptionItem, ServerOptionsState, SshPickerStage, SshPickerState,
};
use uwu_ui_gpui::views::remote_servers::wsl_picker::render_wsl_picker_subview;
use uwu_ui_gpui::GpuiShellRoot;

fn sample_ssh_server() -> ServerConnection {
    ServerConnection::Ssh(SshConnection::new("prod-app.internal").with_nickname("Prod API"))
}

fn sample_wsl_server() -> ServerConnection {
    ServerConnection::Wsl(WslConnection::new("Ubuntu-24.04"))
}

// =========================================================================
// 1. RemoteModalState Back-Stack & ServerOptionItem
// =========================================================================

#[test]
fn remote_modal_back_stack_and_server_options_list() {
    let mut state = RemoteModalState::default();
    assert_eq!(state.subview, RemoteSubView::List);
    assert!(!state.back(), "Back on empty history must return false");

    // Navigate List -> SshPicker -> FolderPicker
    state.navigate(RemoteSubView::SshPicker(SshPickerState::new(vec![
        "staging".to_string(),
    ])));
    assert!(matches!(state.subview, RemoteSubView::SshPicker(_)));
    assert_eq!(state.history.len(), 1);

    let ssh_server = sample_ssh_server();
    state.navigate(RemoteSubView::FolderPicker(FolderPickerState::new(
        ssh_server.clone(),
        "/srv",
        vec!["app".to_string(), "logs".to_string()],
    )));
    assert!(matches!(state.subview, RemoteSubView::FolderPicker(_)));
    assert_eq!(state.history.len(), 2);

    // Back pops LIFO: FolderPicker -> SshPicker -> List
    assert!(state.back());
    assert!(matches!(state.subview, RemoteSubView::SshPicker(_)));
    assert!(state.back());
    assert_eq!(state.subview, RemoteSubView::List);
    assert!(!state.back());

    // Reset returns to clean List state
    state.search_query = "prod".to_string();
    state.selected_index = 4;
    state.navigate(RemoteSubView::WslPicker);
    state.reset();
    assert_eq!(state.subview, RemoteSubView::List);
    assert!(state.history.is_empty());
    assert!(state.search_query.is_empty());
    assert_eq!(state.selected_index, 0);

    // ServerOptionItem lists SSH-specific actions (CopyAddress, RemoveServer, GoBack)
    let ssh_opts = ServerOptionItem::list_for_server(&ssh_server);
    assert!(
        ssh_opts
            .iter()
            .any(|i| matches!(i.action, ServerOptionAction::CopyAddress(_))),
        "SSH server options must include CopyAddress"
    );
    assert!(
        ssh_opts
            .iter()
            .any(|i| i.action == ServerOptionAction::RemoveServer && i.is_destructive),
        "SSH server options must include destructive RemoveServer"
    );
    assert!(
        ssh_opts
            .iter()
            .any(|i| i.action == ServerOptionAction::GoBack),
        "Server options must include GoBack"
    );

    let wsl_opts = ServerOptionItem::list_for_server(&sample_wsl_server());
    assert!(wsl_opts
        .iter()
        .any(|i| i.action == ServerOptionAction::RemoveServer));
}

// =========================================================================
// 2. Remote Path Helpers, Adaptive Height, Selection Wrap & Placement
// =========================================================================

#[test]
fn remote_helpers_unix_paths_workspace_creation_and_placement() {
    assert_eq!(
        join_unix_path("/home/user", "project"),
        "/home/user/project"
    );
    assert_eq!(join_unix_path("/", "var"), "/var");
    assert_eq!(
        join_unix_dir("/home/user", "project"),
        "/home/user/project/"
    );

    let (dir, suffix) = get_dir_and_suffix("/home/user/pro");
    assert_eq!(dir, "/home/user");
    assert_eq!(suffix, "pro");

    let (root_dir, root_suffix) = get_dir_and_suffix("/var/");
    assert_eq!(root_dir, "/var");
    assert_eq!(root_suffix, "");

    let ws = create_server_workspace(&sample_ssh_server(), "/srv/api-service");
    assert_eq!(ws.name, "api-service");
    assert!(matches!(ws.location, WorkspaceLocation::Remote(_)));

    // Adaptive scroll height clamps cleanly
    let h_empty = calculate_adaptive_scroll_height(0, 32.0, 260.0);
    let h_few = calculate_adaptive_scroll_height(3, 32.0, 260.0);
    let h_many = calculate_adaptive_scroll_height(30, 32.0, 260.0);
    assert!(h_empty > 0.0);
    assert!((96.0..=260.0).contains(&h_few));
    assert!((h_many - 260.0).abs() < 1.0);

    // Selection index wrap-around
    let mut idx = 0usize;
    step_selected_index(&mut idx, 3, false, true);
    assert_eq!(idx, 2, "ArrowUp at index 0 must wrap to last item");
    step_selected_index(&mut idx, 3, true, false);
    assert_eq!(idx, 0, "ArrowDown at last item must wrap to 0");

    // Placement origin: TopLeft vs TopCenter
    let (tl_x, tl_y) = compute_remote_picker_origin(RemoteModalPlacement::TopLeft, 1280.0, 460.0);
    let (tc_x, tc_y) = compute_remote_picker_origin(RemoteModalPlacement::TopCenter, 1280.0, 460.0);
    assert!(
        tl_x < 100.0,
        "TopLeft placement must anchor near left edge (got {tl_x})"
    );
    assert!(
        tc_x > tl_x + 200.0,
        "TopCenter placement must center horizontally (got {tc_x} vs TopLeft {tl_x})"
    );
    assert!(tl_y > 0.0 && tc_y > 0.0);
}

// =========================================================================
// 3. Server List Collection, Folder Filtering & All Subview Renders
// =========================================================================

#[test]
fn remote_server_list_collection_folder_filter_and_subview_renders() {
    let mut store = WorkspaceStore::default();
    store
        .ssh_connections
        .push(SshConnection::new("10.0.0.5").with_nickname("Staging Box"));
    store.wsl_connections.push(WslConnection::new("Ubuntu"));

    let all_items = collect_server_list_items("", &store);
    assert!(
        all_items
            .iter()
            .any(|i| i.action == ServerListAction::ConnectSsh),
        "Server list must offer Connect via SSH"
    );
    assert!(
        all_items
            .iter()
            .any(|i| i.action == ServerListAction::ConnectDevContainer),
        "Server list must offer Open in Dev Container"
    );
    assert!(
        all_items
            .iter()
            .any(|i| matches!(i.action, ServerListAction::OpenFolder(_))),
        "Configured servers must expose OpenFolder actions"
    );

    // Search filtering narrows list cleanly
    let filtered_staging = collect_server_list_items("staging", &store);
    assert!(
        !filtered_staging.is_empty(),
        "Searching 'staging' must match the configured Staging Box SSH server"
    );
    assert!(filtered_staging.len() < all_items.len());

    // Folder picker filtering by trailing suffix
    let mut folder_state = FolderPickerState::new(
        sample_ssh_server(),
        "/srv",
        vec![
            "auth-api".to_string(),
            "billing-api".to_string(),
            "worker".to_string(),
        ],
    );
    folder_state.path_query = "/srv/api".to_string();
    let matched_folders = filter_folder_entries(&folder_state);
    assert_eq!(matched_folders, vec!["auth-api", "billing-api"]);

    // Smoke render all 6 subviews + modal wrapper without panic
    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let _list = render_remote_list_subview("", 0, &store, &theme);
    let _wsl = render_wsl_picker_subview(
        &["Ubuntu".to_string(), "Debian".to_string()],
        &store,
        &theme,
    );
    let mut ssh_state = SshPickerState::new(vec!["prod".to_string()]);
    ssh_state.parsed_options = Some(SshConnectionOptions::new("prod", "/"));
    ssh_state.stage = SshPickerStage::PasswordPrompt {
        prompt_message: "Password for deploy@prod:".to_string(),
        password_input: String::new(),
        is_masked: true,
        error_message: Some("Permission denied, please try again.".to_string()),
    };
    let _ssh = render_ssh_picker_subview(&ssh_state, &theme);
    let dc_err = DevContainerPickerState::error("Docker daemon is not running");
    let _dc = render_devcontainer_picker_subview(&dc_err, &theme);
    let _fp = render_folder_picker_subview(&folder_state, &theme);
    let opts_state = ServerOptionsState {
        server: sample_ssh_server(),
        selected_index: 0,
        copied_flash_time: None,
    };
    let _opts = render_server_options_subview(&opts_state, &theme);
    let modal_state = RemoteModalState::default();
    let _modal = render_remote_servers_modal(
        &modal_state,
        RemoteModalPlacement::TopCenter,
        &store,
        &theme,
    );

    // Verify SshInteractiveSession cancel flag flips cleanly
    let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let session = SshInteractiveSession {
        cancel_flag: cancel_flag.clone(),
    };
    session.cancel();
    assert!(cancel_flag.load(std::sync::atomic::Ordering::SeqCst));
}

// =========================================================================
// 4. Headless GPUI Shell: Open/Toggle/Close Placement, Context & Back-Stack Escape
// =========================================================================

#[gpui::test]
fn gpui_shell_stage6_remote_servers_placement_and_escape_back_stack(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    // OpenRemoteServersModal opens with TopCenter placement and RemoteServers key context
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenRemoteServersModal, cx));
        assert!(root.overlays().is_open(OverlayLayer::RemoteServersModal));
        assert_eq!(root.remote_placement(), RemoteModalPlacement::TopCenter);
        assert_eq!(root.active_context(), KeyContext::RemoteServers);
    });

    // Navigate deep into subview: List -> SshPicker -> PasswordPrompt (Holdout H6.1 inline error state)
    view.update(cx, |root, cx| {
        let mut ssh_state = SshPickerState::new(vec!["prod".to_string()]);
        ssh_state.stage = SshPickerStage::PasswordPrompt {
            prompt_message: "Enter passphrase:".to_string(),
            password_input: "wrong".to_string(),
            is_masked: true,
            error_message: Some("Authentication failed".to_string()),
        };
        root.remote_modal_state_mut()
            .navigate(RemoteSubView::SshPicker(ssh_state));
        assert!(matches!(
            root.remote_modal_state().subview,
            RemoteSubView::SshPicker(_)
        ));
        cx.notify();
    });

    // First Escape (DismissTopLayer) cancels PasswordPrompt back to SshPickerStage::Input
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert!(
            root.overlays().is_open(OverlayLayer::RemoteServersModal),
            "Escape on PasswordPrompt must cancel stage back to Input, not close modal"
        );
        assert!(
            matches!(
                &root.remote_modal_state().subview,
                RemoteSubView::SshPicker(s) if s.stage == SshPickerStage::Input
            ),
            "First Escape from PasswordPrompt must return to SshPickerStage::Input"
        );
    });

    // Second Escape (DismissTopLayer) steps back from SshPicker(Input) to List WITHOUT closing modal
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert!(
            root.overlays().is_open(OverlayLayer::RemoteServersModal),
            "Escape on SshPicker(Input) must navigate back to List, not close the whole modal"
        );
        assert_eq!(root.remote_modal_state().subview, RemoteSubView::List);
    });

    // Third Escape on root List closes RemoteServersModal
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert!(!root.overlays().is_open(OverlayLayer::RemoteServersModal));
    });

    // ToggleRemoteServersModal opens with TopLeft placement, second toggle closes
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleRemoteServersModal, cx));
        assert!(root.overlays().is_open(OverlayLayer::RemoteServersModal));
        assert_eq!(root.remote_placement(), RemoteModalPlacement::TopLeft);

        assert!(root.dispatch_action(AppAction::ToggleRemoteServersModal, cx));
        assert!(!root.overlays().is_open(OverlayLayer::RemoteServersModal));
    });

    // Holdout H6.2: DevContainer error state stays non-blocking inside modal without crashing or adding toasts
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenRemoteServersModal, cx));
        root.remote_modal_state_mut()
            .navigate(RemoteSubView::DevContainerPicker(
                DevContainerPickerState::error("Cannot connect to Docker daemon"),
            ));
        assert!(matches!(
            root.remote_modal_state().subview,
            RemoteSubView::DevContainerPicker(DevContainerPickerState {
                stage: uwu_ui_gpui::views::remote_servers::types::DevContainerPickerStage::Error(_)
            })
        ));
        assert!(
            root.collect_visible_toasts().is_empty(),
            "DevContainer modal error must be shown as inline error banner inside modal, not a toast"
        );
        assert!(root.dispatch_action(AppAction::CloseRemoteServersModal, cx));
        assert!(!root.overlays().is_open(OverlayLayer::RemoteServersModal));
        assert_eq!(
            root.remote_modal_state().subview,
            RemoteSubView::List,
            "Closing RemoteServersModal must reset subview back to List"
        );
    });
}
