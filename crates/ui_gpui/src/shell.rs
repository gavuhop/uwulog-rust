//! Pure GPUI Application Shell root entity (`GpuiShellRoot`).

use crate::components::menu_popup::{
    render_main_menu_popup_interactive, MainMenuCallbacks, ThemeSubmenuPreviewState,
};
use crate::components::ui::input::estimate_text_width_px;
use crate::components::ui::TextInputState;
use crate::theme::{active_gpui_theme, switch_gpui_theme, GpuiTheme, StyledTypography};
use crate::views::detail::fields::{render_field_context_menu_interactive, OpenFieldContextMenu};
use crate::views::detail::{
    render_detail_interactive, DetailCallbacks, DETAIL_MAX_WIDTH, DETAIL_MIN_WIDTH,
};
use crate::views::header::devcontainer::{
    render_source_switcher_popup_interactive, ActiveContainerSessionInfo,
    LocalDevContainerProbeCache, SwitcherContainersState,
};
use crate::views::modals::about::render_about_modal_interactive;
use crate::views::modals::columns::{
    check_and_apply_modal_swap, filter_column_draft_indices, render_columns_modal_interactive,
    ColumnsModalCallbacks,
};
use crate::views::modals::key_customizer::{
    apply_customizer_binding, render_key_customizer_popup_interactive, KeyCustomizerCallbacks,
};
use crate::views::modals::keymap::{
    format_keystroke_zed, render_keymap_modal_interactive, KeymapModalCallbacks, KeymapModalState,
};
use crate::views::modals::launch::{
    render_launch_modal_interactive, validate_launch_draft, LaunchModalCallbacks, LaunchModalField,
    LaunchModalInputs, MAX_CAPACITY, MAX_DISPLAY_LIMIT, MIN_CAPACITY, MIN_DISPLAY_LIMIT,
};
use crate::views::modals::project_picker::{
    filter_project_picker_entries, render_project_picker_popup_interactive, ProjectPickerCallbacks,
    ProjectPickerSessionInfo,
};
use crate::views::remote_servers::{
    cache_directories, collect_server_list_items, create_server_workspace, filter_ssh_suggestions,
    folder_picker_view_items, get_cached_directories, get_dir_and_suffix, join_unix_dir,
    join_unix_path, render_remote_servers_modal_interactive, spawn_devcontainer_open,
    spawn_read_directories_async, spawn_ssh_interactive_bridge, step_selected_index,
    ActiveDevContainerSession, ActiveSshSession, DevContainerPickerStage, DevContainerPickerState,
    FolderPickerState, RemoteModalCallbacks, RemoteModalState, RemoteModalViewProps, RemoteSubView,
    ServerListAction, ServerOptionAction, ServerOptionItem, ServerOptionsState, SshPickerStage,
    SshPickerState, WslDiscoveryState,
};
use crate::views::table::autoscroll::{
    pick_autoscroll_direction, AutoScrollDirection, AutoScrollState,
};
use crate::views::table::compute_scrollbar_click_ratio;
use crate::views::table::context_menu::{
    build_cell_menu_items, render_cell_context_menu_interactive, CellMenuContext,
};
use crate::views::table::header::{
    clamp_column_width, compute_column_spans, find_drop_target_idx, total_visible_columns_width,
    ColumnResizeDrag, TableHeaderCallbacks,
};
use crate::views::{
    build_buffer_overflow_toast, build_field_collision_toast, render_log_table_live,
    render_shell_body_interactive, should_trigger_reverse_pagination, OpenCellContextMenu,
    ShellCallbacks, ShellSearchView, TableCallbacks, TableSessionScrollState, ToastDismiss,
    ToastItem, ToastStackState, WindowControlsPlatform, MAX_VISIBLE_TOASTS, TABLE_ROW_HEIGHT,
};
use gpui::{
    div, point, px, size, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler,
    EntityInputHandler, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Render, ScrollEvent, Styled, Task, TitlebarOptions, UTF16Selection, Window, WindowBounds,
    WindowDecorations, WindowOptions,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::poll_fn;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager, Keystroke};
use uwu_core_workspace::{
    extract_project_name, EnvLoadStatus, RemoteConnectionOptions, ServerConnection, SourceConfig,
    SourceType, SshConnectionOptions, Workspace, WorkspaceLocation, WorkspaceSession,
    WorkspaceStore,
};
use uwu_driver_transport::{
    load_system_and_user_ssh_hosts, DockerTransport, SshInteractiveEvent, SshInteractivePromptType,
    WslTransport,
};
use uwu_ui_core::actions::{AppAction, AppEvent};
use uwu_ui_core::animation::Point2D;
use uwu_ui_core::overlay::{OverlayLayer, OverlayStack, RemoteModalPlacement};
use uwu_ui_core::reducer::reduce_sessions;
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::{
    generate_suggestions, ActiveTab, HeaderDragState, ScrollAlign, ScrollCommand, RAW_STREAM_LIMIT,
};

/// Maximum number of queued background events drained per frame tick to preserve < 16.6ms UI responsiveness.
const MAX_EVENTS_PER_DRAIN: usize = 4096;
/// Default Arrow in-memory ring capacity when opening a workspace from Welcome view.
const DEFAULT_WORKSPACE_CAPACITY: usize = 100_000;
/// Default display window size when opening a workspace from Welcome view.
const DEFAULT_WORKSPACE_DISPLAY_LIMIT: usize = 50_000;
/// Tick interval for the active-work-gated reactive session pump (exits immediately when idle).
const SESSION_PUMP_INTERVAL: Duration = Duration::from_millis(40);

/// Maps a resolved [`KeyAction`] to its corresponding [`AppAction`] with exhaustive matching.
fn key_action_to_app_action(
    key_action: KeyAction,
    active_context: &KeyContext,
) -> Option<AppAction> {
    match key_action {
        KeyAction::Dismiss => Some(AppAction::DismissTopLayer),
        KeyAction::Back => {
            if *active_context == KeyContext::Modal || *active_context == KeyContext::RemoteServers
            {
                Some(AppAction::DismissTopLayer)
            } else {
                None
            }
        }
        KeyAction::Quit => Some(AppAction::QuitApp),
        KeyAction::ZoomIn | KeyAction::ZoomOut | KeyAction::ResetZoom => None,
        KeyAction::ToggleProjectPicker => Some(AppAction::ToggleProjectPicker),
        KeyAction::PreviousSession => Some(AppAction::CycleSession(false)),
        KeyAction::NextSession => Some(AppAction::CycleSession(true)),
        KeyAction::ToggleRemoteServers => Some(AppAction::ToggleRemoteServersModal),
        KeyAction::OpenLaunchModal => Some(AppAction::OpenLaunchModal),
        KeyAction::OpenColumnsModal => Some(AppAction::OpenColumnsModal),
        KeyAction::OpenKeymapModal => Some(AppAction::OpenKeymapModal),
        KeyAction::RestartSource => Some(AppAction::RestartSource),
        KeyAction::ToggleLatch => Some(AppAction::ToggleLatch),
        KeyAction::ToggleStreamView => Some(AppAction::ToggleStreamView),
        KeyAction::SelectMainView => Some(AppAction::SwitchTab(ActiveTab::Filtered)),
        KeyAction::SelectRawView => Some(AppAction::SwitchTab(ActiveTab::Unfiltered)),
        KeyAction::ViewRawContext => Some(AppAction::ViewRawContext),
        KeyAction::FocusFilter => Some(AppAction::FocusSearch),
        KeyAction::ToggleSearchHistory => Some(AppAction::ToggleSearchHistory),
        KeyAction::CommitSearch => Some(AppAction::CommitSearch),
        KeyAction::ClearSearch => Some(AppAction::ClearQuery),
        KeyAction::SelectNext => {
            if *active_context == KeyContext::Autocomplete {
                Some(AppAction::AutocompleteNext)
            } else {
                Some(AppAction::NavigateDown)
            }
        }
        KeyAction::SelectPrev => {
            if *active_context == KeyContext::Autocomplete {
                Some(AppAction::AutocompletePrev)
            } else {
                Some(AppAction::NavigateUp)
            }
        }
        KeyAction::ConfirmSelection => {
            if *active_context == KeyContext::Autocomplete {
                Some(AppAction::AutocompleteConfirm)
            } else if *active_context == KeyContext::SearchInput {
                Some(AppAction::CommitSearch)
            } else {
                None
            }
        }
        KeyAction::ScrollLeft => Some(AppAction::ScrollTableLeft),
        KeyAction::ScrollRight => Some(AppAction::ScrollTableRight),
        KeyAction::ScrollToLeft => Some(AppAction::ScrollTableLeftMost),
        KeyAction::PageUp => Some(AppAction::PageUp),
        KeyAction::PageDown => Some(AppAction::PageDown),
        KeyAction::ScrollToTop => Some(AppAction::ScrollToTop),
        KeyAction::ScrollToBottom => Some(AppAction::ScrollToBottom),
        KeyAction::CopySelection => Some(AppAction::CopySelectedLog),
        KeyAction::TabComplete => {
            if *active_context == KeyContext::Autocomplete {
                Some(AppAction::AutocompleteConfirm)
            } else {
                None
            }
        }
        KeyAction::Unbind => None,
    }
}

/// Horizontal text origin inside the header search input (8px left padding + 12px icon + 6px gap).
const SEARCH_INPUT_TEXT_ORIGIN_X: f32 = 26.0;
/// Total horizontal chrome inside the header search input (left origin + 8px right padding).
const SEARCH_INPUT_HORIZONTAL_CHROME: f32 = 34.0;

fn sanitize_single_line_text(text: &str) -> String {
    if text.contains(['\r', '\n']) {
        text.replace("\r\n", " ").replace(['\r', '\n'], " ")
    } else {
        text.to_string()
    }
}

/// Active single-line text input routed by [`GpuiShellRoot`]'s keyboard and IME handlers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTextInput {
    ProjectPicker,
    LaunchModal(LaunchModalField),
    ColumnsFilter,
    KeymapSearch,
    KeymapCustomizerContext,
    RemoteListSearch,
    RemoteSshHost,
    RemoteSshHostKey,
    RemoteSshPassword,
    RemoteFolderPath,
    RemoteNickname,
    SearchBar,
}

/// Root pure-GPUI entity hosting theme state, keymap context, overlays, toasts, and reactive Tokio event bridge.
pub struct GpuiShellRoot {
    focus_handle: FocusHandle,
    theme: GpuiTheme,
    keymap: KeymapManager,
    overlays: OverlayStack,
    toasts: ToastStackState,
    sessions: Vec<GuiSession>,
    active_session_index: usize,
    table_scrolls: HashMap<uuid::Uuid, TableSessionScrollState>,
    cell_context_menu: Option<OpenCellContextMenu>,
    field_context_menu: Option<OpenFieldContextMenu>,
    column_resize_drag: Option<ColumnResizeDrag>,
    detail_resize_drag: Option<(f32, f32)>,
    header_drag_pointer_x: Option<f32>,
    autoscroll: Option<(AutoScrollState, AutoScrollDirection)>,
    autoscroll_pointer: Option<(f32, f32)>,
    autoscroll_stepped_on_move: bool,
    vscrollbar_dragging: bool,
    hscrollbar_dragging: bool,
    pending_reverse_pagination_check: bool,
    search_input: TextInputState,
    search_focused: bool,
    search_input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    project_picker_input: TextInputState,
    project_picker_selected_index: usize,
    project_picker_input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    theme_preview: ThemeSubmenuPreviewState,
    source_switcher_state: SwitcherContainersState,
    devcontainer_probe_cache: LocalDevContainerProbeCache,
    source_switcher_scan_task: Option<Task<()>>,
    last_viewport_width: f32,
    zoom_factor: f32,
    keymap_modal_state: Option<KeymapModalState>,
    keymap_search_input: TextInputState,
    keymap_search_input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    keymap_customizer_context_input: TextInputState,
    keymap_customizer_context_focused: bool,
    keymap_customizer_context_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    launch_modal_draft: Option<SourceConfig>,
    launch_modal_inputs: LaunchModalInputs,
    launch_modal_error: Option<String>,
    launch_modal_input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    columns_filter_input: TextInputState,
    columns_filter_input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    columns_modal_row_spans: Rc<RefCell<Vec<(usize, f32, f32)>>>,
    remote_modal_state: RemoteModalState,
    remote_placement: RemoteModalPlacement,
    remote_list_search_input: TextInputState,
    remote_ssh_host_input: TextInputState,
    remote_ssh_hostkey_input: TextInputState,
    remote_ssh_password_input: TextInputState,
    remote_folder_path_input: TextInputState,
    remote_nickname_editing: bool,
    remote_nickname_input: TextInputState,
    remote_active_input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    remote_wsl_state: WslDiscoveryState,
    remote_wsl_selected_index: usize,
    remote_wsl_task: Option<Task<()>>,
    remote_ssh_session: Option<ActiveSshSession>,
    remote_ssh_password_attempts: usize,
    remote_devcontainer_session: Option<ActiveDevContainerSession>,
    remote_last_devcontainer_folder: Option<String>,
    remote_folder_loading: bool,
    remote_folder_task: Option<Task<()>>,
    remote_copied_flash_task: Option<Task<()>>,
    workspace_store: WorkspaceStore,
    platform: WindowControlsPlatform,
    should_quit: bool,
    render_count: u64,
    event_tx: tokio_mpsc::UnboundedSender<AppEvent>,
    event_rx: Arc<Mutex<tokio_mpsc::UnboundedReceiver<AppEvent>>>,
    _event_bridge_task: Task<()>,
    session_pump_task: Option<Task<()>>,
    incremental_in_flight: HashSet<uuid::Uuid>,
}

impl GpuiShellRoot {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        #[cfg(target_os = "macos")]
        window.set_native_titlebar_visibility(false);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let (event_tx, raw_rx) = tokio_mpsc::unbounded_channel();
        let event_rx = Arc::new(Mutex::new(raw_rx));
        let rx_for_task = Arc::clone(&event_rx);

        // Zero-polling reactive Tokio->GPUI bridge: wakes immediately when any background
        // Tokio task pushes an AppEvent, drains up to MAX_EVENTS_PER_DRAIN, reduces, and notifies.
        let event_bridge_task = cx.spawn(async move |this, cx| loop {
            let first_event = poll_fn(|task_cx| match rx_for_task.lock() {
                Ok(mut rx) => rx.poll_recv(task_cx),
                Err(poisoned) => poisoned.into_inner().poll_recv(task_cx),
            })
            .await;

            let Some(event) = first_event else {
                break;
            };

            let update_res = this.update(cx, |shell, cx| {
                shell.reduce_event_batch(event, cx);
            });
            if update_res.is_err() {
                break;
            }
        });

        #[allow(unused_mut)]
        let mut keymap = KeymapManager::new();
        #[cfg(not(test))]
        {
            let _ = uwu_core_keymap::load_user_keymap(&mut keymap, None);
        }

        Self {
            focus_handle,
            theme: active_gpui_theme(),
            keymap,
            overlays: OverlayStack::new(),
            toasts: ToastStackState::new(),
            sessions: Vec::new(),
            active_session_index: 0,
            table_scrolls: HashMap::new(),
            cell_context_menu: None,
            field_context_menu: None,
            column_resize_drag: None,
            detail_resize_drag: None,
            header_drag_pointer_x: None,
            autoscroll: None,
            autoscroll_pointer: None,
            autoscroll_stepped_on_move: false,
            vscrollbar_dragging: false,
            hscrollbar_dragging: false,
            pending_reverse_pagination_check: false,
            search_input: TextInputState::default(),
            search_focused: false,
            search_input_bounds: Rc::new(Cell::new(None)),
            project_picker_input: TextInputState::default(),
            project_picker_selected_index: 0,
            project_picker_input_bounds: Rc::new(Cell::new(None)),
            theme_preview: ThemeSubmenuPreviewState::default(),
            source_switcher_state: SwitcherContainersState::default(),
            devcontainer_probe_cache: LocalDevContainerProbeCache::default(),
            source_switcher_scan_task: None,
            last_viewport_width: 1280.0,
            zoom_factor: 1.0,
            keymap_modal_state: None,
            keymap_search_input: TextInputState::default(),
            keymap_search_input_bounds: Rc::new(Cell::new(None)),
            keymap_customizer_context_input: TextInputState::default(),
            keymap_customizer_context_focused: false,
            keymap_customizer_context_bounds: Rc::new(Cell::new(None)),
            launch_modal_draft: None,
            launch_modal_inputs: LaunchModalInputs::default(),
            launch_modal_error: None,
            launch_modal_input_bounds: Rc::new(Cell::new(None)),
            columns_filter_input: TextInputState::default(),
            columns_filter_input_bounds: Rc::new(Cell::new(None)),
            columns_modal_row_spans: Rc::new(RefCell::new(Vec::new())),
            remote_modal_state: RemoteModalState::default(),
            remote_placement: RemoteModalPlacement::TopCenter,
            remote_list_search_input: TextInputState::default(),
            remote_ssh_host_input: TextInputState::default(),
            remote_ssh_hostkey_input: TextInputState::default(),
            remote_ssh_password_input: TextInputState::default(),
            remote_folder_path_input: TextInputState::default(),
            remote_nickname_editing: false,
            remote_nickname_input: TextInputState::default(),
            remote_active_input_bounds: Rc::new(Cell::new(None)),
            remote_wsl_state: WslDiscoveryState::default(),
            remote_wsl_selected_index: 0,
            remote_wsl_task: None,
            remote_ssh_session: None,
            remote_ssh_password_attempts: 0,
            remote_devcontainer_session: None,
            remote_last_devcontainer_folder: None,
            remote_folder_loading: false,
            remote_folder_task: None,
            remote_copied_flash_task: None,
            workspace_store: WorkspaceStore::default(),
            platform: WindowControlsPlatform::current(),
            should_quit: false,
            render_count: 0,
            event_tx,
            event_rx,
            _event_bridge_task: event_bridge_task,
            session_pump_task: None,
            incremental_in_flight: HashSet::new(),
        }
    }

    /// Persists a single session's viewer preferences and (if non-ephemeral) workspace metadata into `store`.
    /// When `allow_disk_write` is `false`, updates `store` purely in memory without touching disk.
    fn persist_session_into_store(
        store: &mut WorkspaceStore,
        gui_session: &mut GuiSession,
        allow_disk_write: bool,
    ) {
        if gui_session.session.name.trim().is_empty() {
            gui_session.session.name = "Workspace".to_string();
        }
        gui_session.session.sync_location();

        store.upsert_viewer_prefs(gui_session.viewer_key(), gui_session.to_viewer_prefs());

        let is_project_root = !gui_session.session.is_following_container_logs()
            || store
                .recent_workspaces
                .iter()
                .any(|w| w.id == gui_session.session.id);
        if is_project_root {
            let ws = gui_session.session.to_workspace();
            if allow_disk_write {
                store.add_or_update(ws);
            } else {
                let ws_id = ws.id;
                store.recent_workspaces.retain(|w| {
                    w.id != ws_id
                        && !w.location.is_same(&ws.location)
                        && !(w.location.working_dir().is_empty()
                            && ws.location.working_dir().is_empty()
                            && w.name == ws.name)
                });
                store.recent_workspaces.insert(0, ws);
                if store.recent_workspaces.len() > 50 {
                    store.recent_workspaces.truncate(50);
                }
            }
        }
    }

    /// Builds an initial [`GuiSession`] from parsed [`uwu_ui_core::cli::CliArgs`]
    /// and a persisted [`WorkspaceStore`], returning `(session, has_custom_source, saved_id)`.
    pub fn build_initial_session(
        cli: &uwu_ui_core::cli::CliArgs,
        store: &WorkspaceStore,
    ) -> (GuiSession, bool, Option<uuid::Uuid>) {
        let saved_ws = if let Some(id) = cli.workspace_id {
            store.recent_workspaces.iter().find(|ws| ws.id == id)
        } else {
            None
        };

        let (location, source_type, cmd, file, has_custom_source) = if let Some(ws) = saved_ws {
            (
                ws.location.clone(),
                ws.source_type,
                ws.command_str.clone(),
                ws.file_path.clone(),
                false,
            )
        } else {
            cli.resolve_target()
        };

        let saved_ws = saved_ws.or_else(|| {
            store
                .find_by_location(&location)
                .or_else(|| store.find_by_workdir(location.working_dir()))
        });

        let saved_id = saved_ws.map(|ws| ws.id);

        let initial_session = if let (Some(ws), false) = (saved_ws, has_custom_source) {
            WorkspaceSession::from_workspace(ws, cli.capacity, cli.display_limit)
        } else {
            let project_name = saved_ws.map(|ws| ws.name.clone()).unwrap_or_else(|| {
                let dir = location.working_dir();
                if !dir.is_empty() {
                    extract_project_name(dir)
                } else {
                    location.display_name().to_string()
                }
            });

            let source_config = SourceConfig {
                source_type,
                command_str: cmd,
                file_path: file,
                working_dir: location.working_dir().to_string(),
                capacity: cli.capacity,
                display_limit: cli.display_limit,
            };

            let mut s = WorkspaceSession::new(project_name, location, source_config);
            if let Some(ws) = saved_ws {
                s.id = ws.id;
                if !ws.env_vars.is_empty() {
                    s.env_vars = ws.env_vars.clone();
                    s.env_watch_tx.send_replace(Some(s.env_vars.clone()));
                }
            }
            s
        };

        let mut gui_session = GuiSession::new(initial_session);
        if let Some(prefs) = store.get_viewer_prefs(&gui_session.viewer_key()) {
            gui_session.apply_viewer_prefs(prefs);
        }
        if let Some(ref q) = cli.query {
            gui_session.view.search.query = q.clone();
        } else if has_custom_source {
            gui_session.view.search.query.clear();
        }

        (gui_session, has_custom_source, saved_id)
    }

    /// Constructs [`GpuiShellRoot`] with parsed CLI args and a persisted [`WorkspaceStore`],
    /// restoring active theme, open workspaces (or CLI target), and environment loaders.
    pub fn new_with_startup(
        cli: uwu_ui_core::cli::CliArgs,
        mut store: WorkspaceStore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        store.recent_workspaces.retain(|w| {
            !matches!(
                &w.location,
                WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(d))
                    if d.follow_container_logs
            )
        });

        let mut shell = Self::new(window, cx);

        if let Some(ref theme_id) = store.active_theme {
            if !uwu_ui_core::theme::is_builtin_theme(theme_id) {
                let _ = uwu_ui_core::theme::load_theme_by_id(theme_id);
            }
            if let Some(gpui_theme) = switch_gpui_theme(theme_id) {
                shell.theme = gpui_theme;
            }
        }

        let rt_handle = tokio::runtime::Handle::try_current().ok();

        if cli.has_target() {
            let (mut initial_gui_session, has_custom_source, saved_id) =
                Self::build_initial_session(&cli, &store);
            initial_gui_session.view.search.mark_needs_search();

            if let Some(ref rt) = rt_handle {
                initial_gui_session.session.spawn_load_environment(rt);
            }

            if (saved_id.is_none() || has_custom_source)
                && !initial_gui_session.session.is_following_container_logs()
            {
                Self::persist_session_into_store(
                    &mut store,
                    &mut initial_gui_session,
                    cfg!(not(test)),
                );
                store.active_workspace_id = Some(initial_gui_session.session.id);
                store.open_workspace_ids = vec![initial_gui_session.session.id];
                #[cfg(not(test))]
                {
                    let _ = store.save();
                }
            }

            if let Some(ref rt) = rt_handle {
                let should_auto_start = has_custom_source
                    || (initial_gui_session.session.is_following_container_logs()
                        && !initial_gui_session.has_auto_started_source
                        && !initial_gui_session.user_stopped_source
                        && !initial_gui_session.session.is_source_running);
                if should_auto_start {
                    initial_gui_session.session.start_source(rt);
                    initial_gui_session.has_auto_started_source = true;
                }
            }

            shell.sessions.push(initial_gui_session);
            shell.active_session_index = 0;
        } else {
            let open_ids = store.open_workspace_ids.clone();
            for id in open_ids {
                if let Some(ws) = store.recent_workspaces.iter().find(|w| w.id == id).cloned() {
                    if ws.is_valid_to_open()
                        && !shell.sessions.iter().any(|s| {
                            s.session.id == ws.id
                                || s.session.location.is_same_docker_project(&ws.location)
                        })
                    {
                        let mut gui_session =
                            GuiSession::from_workspace(&ws, cli.capacity, cli.display_limit);
                        if let Some(prefs) = store.get_viewer_prefs(&gui_session.viewer_key()) {
                            gui_session.apply_viewer_prefs(prefs);
                        }
                        if let Some(ref rt) = rt_handle {
                            gui_session.session.spawn_load_environment(rt);
                        }
                        shell.sessions.push(gui_session);
                    }
                }
            }

            if !shell.sessions.is_empty() {
                if let Some(active_id) = store.active_workspace_id {
                    if let Some(pos) = shell
                        .sessions
                        .iter()
                        .position(|s| s.session.id == active_id)
                    {
                        shell.active_session_index = pos;
                    }
                }
                if let Some(active) = shell.sessions.get_mut(shell.active_session_index) {
                    if let Some(ref rt) = rt_handle {
                        if active.session.is_following_container_logs()
                            && !active.has_auto_started_source
                            && !active.user_stopped_source
                            && !active.session.is_source_running
                        {
                            active.session.start_source(rt);
                            active.has_auto_started_source = true;
                        }
                    }
                    active.view.search.mark_needs_search();
                }
            }
        }

        shell.workspace_store = store;
        shell.sync_search_input_from_active_session();
        if shell
            .active_session()
            .is_some_and(|s| s.view.search.needs_search)
        {
            shell.spawn_search(cx);
        }
        shell.ensure_session_pump(cx);
        shell
    }

    /// Cleanly stops all active log sources, cancels in-flight background/remote tasks,
    /// updates open workspace IDs, viewer preferences, and active theme in [`WorkspaceStore`],
    /// and persists to disk when `persist_to_disk` is `true` outside unit tests.
    pub fn shutdown_and_persist(&mut self, persist_to_disk: bool) {
        self.session_pump_task = None;
        self.incremental_in_flight.clear();

        for session in &mut self.sessions {
            session.session.stop_source();
        }

        self.cancel_remote_background_tasks();
        self.remote_modal_state.reset();
        self.source_switcher_scan_task = None;
        self.source_switcher_state.reset();

        self.workspace_store.active_theme = Some(self.theme.id.clone());

        let write_to_disk = persist_to_disk && cfg!(not(test));

        if self.sessions.is_empty() {
            self.workspace_store.open_workspace_ids.clear();
            self.workspace_store.active_workspace_id = None;
        } else {
            for session in &mut self.sessions {
                Self::persist_session_into_store(&mut self.workspace_store, session, write_to_disk);
            }

            let mut open_ids = Vec::with_capacity(self.sessions.len());
            for session in &self.sessions {
                if !session.session.is_following_container_logs()
                    && !open_ids.contains(&session.session.id)
                {
                    open_ids.push(session.session.id);
                }
            }
            self.workspace_store.open_workspace_ids = open_ids;
            self.workspace_store.active_workspace_id = self
                .sessions
                .get(self.active_session_index)
                .filter(|s| !s.session.is_following_container_logs())
                .map(|s| s.session.id)
                .or_else(|| self.workspace_store.open_workspace_ids.first().copied());
        }

        if write_to_disk {
            let _ = self.workspace_store.save();
        }
    }

    /// Total number of `Render::render` frames executed on this shell (used by idle resource checks).
    #[inline]
    pub fn render_count(&self) -> u64 {
        self.render_count
    }

    #[inline]
    pub fn theme(&self) -> &GpuiTheme {
        &self.theme
    }

    #[inline]
    pub fn keymap(&self) -> &KeymapManager {
        &self.keymap
    }

    #[inline]
    pub fn keymap_mut(&mut self) -> &mut KeymapManager {
        &mut self.keymap
    }

    #[inline]
    pub fn zoom_factor(&self) -> f32 {
        self.zoom_factor
    }

    #[inline]
    pub fn remote_modal_state(&self) -> &crate::views::remote_servers::RemoteModalState {
        &self.remote_modal_state
    }

    #[inline]
    pub fn remote_modal_state_mut(
        &mut self,
    ) -> &mut crate::views::remote_servers::RemoteModalState {
        &mut self.remote_modal_state
    }

    #[inline]
    pub fn remote_placement(&self) -> uwu_ui_core::overlay::RemoteModalPlacement {
        self.remote_placement
    }

    #[inline]
    pub fn keymap_modal_state(&self) -> Option<&KeymapModalState> {
        self.keymap_modal_state.as_ref()
    }

    #[inline]
    pub fn keymap_modal_state_mut(&mut self) -> Option<&mut KeymapModalState> {
        self.keymap_modal_state.as_mut()
    }

    #[inline]
    pub fn launch_modal_draft(&self) -> Option<&uwu_core_workspace::SourceConfig> {
        self.launch_modal_draft.as_ref()
    }

    #[inline]
    pub fn launch_modal_draft_mut(&mut self) -> Option<&mut uwu_core_workspace::SourceConfig> {
        self.launch_modal_draft.as_mut()
    }

    #[inline]
    pub fn overlays(&self) -> &OverlayStack {
        &self.overlays
    }

    #[inline]
    pub fn overlays_mut(&mut self) -> &mut OverlayStack {
        &mut self.overlays
    }

    #[inline]
    pub fn toasts(&self) -> &ToastStackState {
        &self.toasts
    }

    #[inline]
    pub fn toasts_mut(&mut self) -> &mut ToastStackState {
        &mut self.toasts
    }

    #[inline]
    pub fn sessions(&self) -> &[GuiSession] {
        &self.sessions
    }

    #[inline]
    pub fn sessions_mut(&mut self) -> &mut Vec<GuiSession> {
        &mut self.sessions
    }

    #[inline]
    pub fn active_session(&self) -> Option<&GuiSession> {
        self.sessions.get(self.active_session_index)
    }

    #[inline]
    pub fn active_session_mut(&mut self) -> Option<&mut GuiSession> {
        self.sessions.get_mut(self.active_session_index)
    }

    #[inline]
    pub fn active_session_index(&self) -> usize {
        self.active_session_index
    }

    /// Switches the active session tab while keeping every session's scroll handles, horizontal
    /// scroll offsets, and column state completely isolated.
    pub fn switch_active_session(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if index >= self.sessions.len() {
            return false;
        }
        self.active_session_index = index;
        self.cell_context_menu = None;
        self.field_context_menu = None;
        self.column_resize_drag = None;
        self.detail_resize_drag = None;
        self.header_drag_pointer_x = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        self.vscrollbar_dragging = false;
        self.hscrollbar_dragging = false;
        self.pending_reverse_pagination_check = false;
        let is_docker_active = self.active_session().is_some_and(|s| {
            matches!(
                s.session.location,
                WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))
            )
        });
        if !is_docker_active {
            self.close_source_switcher_internal();
        }
        self.sync_search_input_from_active_session();
        cx.notify();
        true
    }

    fn clear_context_menus(&mut self) {
        self.cell_context_menu = None;
        self.field_context_menu = None;
    }

    fn clamp_project_picker_selection(&mut self) {
        if !self.overlays.is_open(OverlayLayer::ProjectPicker) {
            return;
        }
        let picker_sessions = self.build_project_picker_sessions();
        let (open_list, recent_list) = filter_project_picker_entries(
            &picker_sessions,
            &self.workspace_store,
            self.project_picker_input.text(),
        );
        let total = open_list.len() + recent_list.len();
        if total == 0 {
            self.project_picker_selected_index = 0;
        } else {
            self.project_picker_selected_index = self.project_picker_selected_index.min(total - 1);
        }
    }

    #[inline]
    pub fn theme_preview(&self) -> &ThemeSubmenuPreviewState {
        &self.theme_preview
    }

    #[inline]
    pub fn open_field_context_menu(&self) -> Option<&OpenFieldContextMenu> {
        self.field_context_menu.as_ref()
    }

    pub fn open_field_context_menu_at(
        &mut self,
        menu: OpenFieldContextMenu,
        cx: &mut Context<Self>,
    ) {
        self.cell_context_menu = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        self.field_context_menu = Some(menu);
        cx.notify();
    }

    pub fn close_field_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.field_context_menu.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn project_picker_query(&self) -> &str {
        self.project_picker_input.text()
    }

    pub fn set_project_picker_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        self.project_picker_input.set_text(query);
        self.project_picker_selected_index = 0;
        cx.notify();
    }

    #[inline]
    pub fn source_switcher_state(&self) -> &SwitcherContainersState {
        &self.source_switcher_state
    }

    pub fn begin_theme_hover_preview(&mut self, hovered_id: &str, cx: &mut Context<Self>) -> bool {
        let current_id = self.theme.id.clone();
        self.theme_preview.begin_preview(&current_id, hovered_id);
        self.set_theme(hovered_id, cx)
    }

    pub fn commit_theme_selection(&mut self, theme_id: &str, cx: &mut Context<Self>) -> bool {
        self.theme_preview.commit();
        let switched = self.dispatch_action(AppAction::SwitchTheme(theme_id.to_string()), cx);
        self.overlays.close_main_menu();
        cx.notify();
        switched
    }

    fn restore_uncommitted_theme_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(orig_id) = self.theme_preview.cancel_and_restore_id() {
            let _ = self.set_theme(&orig_id, cx);
        }
    }

    fn close_main_menu_and_restore(&mut self, cx: &mut Context<Self>) -> bool {
        let was_open = self.overlays.is_open(OverlayLayer::MainMenu)
            || self.overlays.is_open(OverlayLayer::ThemeSubmenu);
        self.overlays.close_main_menu();
        self.restore_uncommitted_theme_preview(cx);
        if was_open {
            cx.notify();
        }
        was_open
    }

    fn close_project_picker_internal(&mut self) {
        self.overlays.close(OverlayLayer::ProjectPicker);
        self.project_picker_input.clear();
        self.project_picker_selected_index = 0;
    }

    fn close_source_switcher_internal(&mut self) {
        self.overlays.close(OverlayLayer::SourceSwitcher);
        self.source_switcher_scan_task = None;
        self.source_switcher_state.reset();
    }

    fn cancel_remote_background_tasks(&mut self) {
        if let Some(mut sess) = self.remote_ssh_session.take() {
            sess.cancel();
        }
        if let Some(mut dc) = self.remote_devcontainer_session.take() {
            dc.cancel();
        }
        self.remote_wsl_task = None;
        self.remote_folder_task = None;
        self.remote_copied_flash_task = None;
        self.remote_folder_loading = false;
        self.remote_wsl_state.in_flight = false;
        self.remote_ssh_password_attempts = 0;
    }

    fn close_remote_servers_internal(&mut self) {
        self.cancel_remote_background_tasks();
        self.remote_modal_state.reset();
        self.remote_list_search_input.clear();
        self.remote_ssh_host_input.clear();
        self.remote_ssh_hostkey_input.clear();
        self.remote_ssh_password_input.clear();
        self.remote_folder_path_input.clear();
        self.remote_nickname_editing = false;
        self.remote_nickname_input.clear();
        self.remote_wsl_state.reset();
        self.remote_wsl_selected_index = 0;
        self.remote_last_devcontainer_folder = None;
        self.overlays.close(OverlayLayer::RemoteServersModal);
    }

    fn sync_remote_inputs_from_state(&mut self) {
        match &self.remote_modal_state.subview {
            RemoteSubView::List => {
                if self.remote_list_search_input.text() != self.remote_modal_state.search_query {
                    self.remote_list_search_input
                        .set_text(self.remote_modal_state.search_query.clone());
                }
            }
            RemoteSubView::SshPicker(ssh_state) => {
                if self.remote_ssh_host_input.text() != ssh_state.input_query {
                    self.remote_ssh_host_input
                        .set_text(ssh_state.input_query.clone());
                }
                match &ssh_state.stage {
                    SshPickerStage::HostKeyVerification { user_input, .. } => {
                        if self.remote_ssh_hostkey_input.text() != user_input {
                            self.remote_ssh_hostkey_input.set_text(user_input.clone());
                        }
                    }
                    SshPickerStage::PasswordPrompt { password_input, .. } => {
                        if self.remote_ssh_password_input.text() != password_input {
                            self.remote_ssh_password_input
                                .set_text(password_input.clone());
                        }
                    }
                    SshPickerStage::Input | SshPickerStage::Connecting { .. } => {}
                }
            }
            RemoteSubView::FolderPicker(folder_state) => {
                if self.remote_folder_path_input.text() != folder_state.path_query {
                    self.remote_folder_path_input
                        .set_text(folder_state.path_query.clone());
                }
            }
            RemoteSubView::WslPicker
            | RemoteSubView::DevContainerPicker(_)
            | RemoteSubView::ServerOptions(_) => {}
        }
    }

    fn navigate_remote_subview(&mut self, next: RemoteSubView, cx: &mut Context<Self>) {
        self.cancel_remote_background_tasks();
        self.remote_nickname_editing = false;
        self.remote_nickname_input.clear();

        let pending_wsl = matches!(next, RemoteSubView::WslPicker);
        let pending_dc_folder = match &next {
            RemoteSubView::DevContainerPicker(DevContainerPickerState {
                stage: DevContainerPickerStage::Connecting { local_folder },
            }) if !local_folder.trim().is_empty() => Some(local_folder.clone()),
            _ => None,
        };

        self.remote_modal_state.navigate(next);
        self.sync_remote_inputs_from_state();

        if pending_wsl {
            self.trigger_wsl_discovery(cx);
        }
        if let Some(local_folder) = pending_dc_folder {
            self.trigger_devcontainer_connect(local_folder, cx);
        }
        cx.notify();
    }

    fn step_back_remote_modal(&mut self, cx: &mut Context<Self>) -> bool {
        self.cancel_remote_background_tasks();
        self.remote_nickname_editing = false;
        self.remote_nickname_input.clear();
        if self.remote_modal_state.back() {
            self.sync_remote_inputs_from_state();
            cx.notify();
            true
        } else {
            false
        }
    }

    fn trigger_wsl_discovery(&mut self, cx: &mut Context<Self>) {
        self.remote_wsl_state.in_flight = true;
        self.remote_wsl_state.error = None;
        self.remote_wsl_selected_index = 0;

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            self.remote_wsl_state.in_flight = false;
            self.remote_wsl_state.loaded = Some(Vec::new());
            return;
        };

        let handle = rt.spawn_blocking(WslTransport::detect_distros);
        self.remote_wsl_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.overlays.is_open(OverlayLayer::RemoteServersModal)
                    || !matches!(shell.remote_modal_state.subview, RemoteSubView::WslPicker)
                {
                    return;
                }
                shell.remote_wsl_state.in_flight = false;
                match result {
                    Ok(distros) => {
                        shell.remote_wsl_state.loaded = Some(distros);
                        shell.remote_wsl_state.error = None;
                    }
                    Err(err) => {
                        shell.remote_wsl_state.loaded = Some(Vec::new());
                        shell.remote_wsl_state.error =
                            Some(format!("WSL discovery task failed: {err}"));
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
            if let RemoteSubView::FolderPicker(ref mut fp) = self.remote_modal_state.subview {
                fp.entries = cached;
            }
            self.remote_folder_loading = false;
            self.remote_folder_task = None;
            return;
        }

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            self.remote_folder_loading = false;
            return;
        };

        self.remote_folder_loading = true;
        let handle = spawn_read_directories_async(&rt, server, dir);
        self.remote_folder_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |shell, cx| {
                shell.remote_folder_loading = false;
                if let Ok((loaded_dir, entries)) = result {
                    if let RemoteSubView::FolderPicker(ref mut fp) =
                        shell.remote_modal_state.subview
                    {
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
        self.navigate_remote_subview(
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

        self.remote_folder_loading = true;
        let handle = rt.spawn_blocking(move || {
            let home = server.resolve_home_dir();
            let entries =
                crate::views::remote_servers::get_cached_or_read_directories(&server, &home);
            (home, entries)
        });

        self.remote_folder_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.await;
            let _ = this.update(cx, |shell, cx| {
                shell.remote_folder_loading = false;
                if let Ok((home, entries)) = result {
                    if let RemoteSubView::FolderPicker(ref mut fp) =
                        shell.remote_modal_state.subview
                    {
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
                            shell.remote_folder_path_input.set_text(query);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn trigger_devcontainer_connect(&mut self, local_folder: String, cx: &mut Context<Self>) {
        self.remote_last_devcontainer_folder = Some(local_folder.clone());
        if let Some(mut prev) = self.remote_devcontainer_session.take() {
            prev.cancel();
        }

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            if let RemoteSubView::DevContainerPicker(ref mut dc) = self.remote_modal_state.subview {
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
            let _ = this.update(cx, |shell, cx| {
                shell.remote_devcontainer_session = None;
                if !shell.overlays.is_open(OverlayLayer::RemoteServersModal)
                    || !matches!(
                        shell.remote_modal_state.subview,
                        RemoteSubView::DevContainerPicker(_)
                    )
                {
                    return;
                }
                match res {
                    Ok(opened) => {
                        shell
                            .workspace_store
                            .upsert_docker_connection(opened.connection.clone());
                        let server = ServerConnection::Docker(opened.connection);
                        let ws = create_server_workspace(&server, &opened.workspace_folder);
                        shell
                            .workspace_store
                            .add_remote_project(&server, &opened.workspace_folder);
                        shell.workspace_store.add_or_update(ws.clone());
                        shell.close_remote_servers_internal();
                        shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx);
                    }
                    Err(err) => {
                        if let RemoteSubView::DevContainerPicker(ref mut dc) =
                            shell.remote_modal_state.subview
                        {
                            dc.stage = DevContainerPickerStage::Error(err);
                        }
                        cx.notify();
                    }
                }
            });
        });

        self.remote_devcontainer_session = Some(ActiveDevContainerSession::new(
            local_folder,
            task,
            abort_handle,
        ));
    }

    fn handle_devcontainer_retry(&mut self, cx: &mut Context<Self>) {
        if let Some(local_folder) = self.remote_last_devcontainer_folder.clone() {
            if let RemoteSubView::DevContainerPicker(ref mut dc) = self.remote_modal_state.subview {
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
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
                    ssh_state.error_message = Some(format!("Could not parse SSH address: {e}"));
                }
                cx.notify();
                return;
            }
        };

        if let Some(mut prev) = self.remote_ssh_session.take() {
            prev.cancel();
        }
        self.remote_ssh_password_attempts = 0;

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
                ssh_state.error_message =
                    Some("Background async runtime is unavailable.".to_string());
            }
            cx.notify();
            return;
        };

        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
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
                    .update(cx, |shell, cx| {
                        shell.handle_ssh_interactive_event(event, &opts, cx)
                    })
                    .unwrap_or(false);
                if !keep_running {
                    terminated_cleanly = true;
                    break;
                }
            }
            if !terminated_cleanly && !task_cancel_flag.load(Ordering::SeqCst) {
                let _ = this.update(cx, |shell, cx| {
                    shell.remote_ssh_session = None;
                    let _ = shell.handle_ssh_interactive_event(
                        SshInteractiveEvent::Failed(
                            "SSH connection worker thread terminated unexpectedly".to_string(),
                        ),
                        &opts,
                        cx,
                    );
                });
            }
        });

        self.remote_ssh_session = Some(ActiveSshSession::new(cancel_flag, task));
    }

    fn handle_ssh_interactive_event(
        &mut self,
        event: SshInteractiveEvent,
        opts: &SshConnectionOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.overlays.is_open(OverlayLayer::RemoteServersModal)
            || !matches!(self.remote_modal_state.subview, RemoteSubView::SshPicker(_))
        {
            return false;
        }

        match event {
            SshInteractiveEvent::Status(msg) => {
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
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
                if let Some(ref mut active) = self.remote_ssh_session {
                    active.pending_response = Some(response_sender);
                }
                match prompt_type {
                    SshInteractivePromptType::HostKeyConfirmation => {
                        self.remote_ssh_hostkey_input.clear();
                        if let RemoteSubView::SshPicker(ref mut ssh_state) =
                            self.remote_modal_state.subview
                        {
                            ssh_state.error_message = None;
                            ssh_state.focus_input = true;
                            ssh_state.stage = SshPickerStage::HostKeyVerification {
                                prompt_message,
                                user_input: String::new(),
                            };
                        }
                    }
                    SshInteractivePromptType::Password => {
                        self.remote_ssh_password_input.clear();
                        let retry_err = if self.remote_ssh_password_attempts > 0 {
                            Some("Permission denied, please try again.".to_string())
                        } else {
                            None
                        };
                        if let RemoteSubView::SshPicker(ref mut ssh_state) =
                            self.remote_modal_state.subview
                        {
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
                self.remote_ssh_session = None;
                let conn = self.workspace_store.ensure_ssh_connection(&opts.host);
                if let Some(ref u) = opts.username {
                    conn.username = Some(u.clone());
                }
                if let Some(p) = opts.port {
                    conn.port = Some(p);
                }
                if let Some(ref args) = opts.args {
                    conn.args = Some(args.clone());
                }
                let _ = self.workspace_store.save();

                let server = ServerConnection::ssh_from_options(opts);
                cache_directories(&server, &success.initial_dir, success.entries.clone());
                let folder_state =
                    FolderPickerState::new(server, success.initial_dir, success.entries);
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
                    ssh_state.stage = SshPickerStage::Input;
                    ssh_state.error_message = None;
                    ssh_state.focus_input = true;
                }
                self.navigate_remote_subview(RemoteSubView::FolderPicker(folder_state), cx);
                false
            }
            SshInteractiveEvent::Failed(err) => {
                self.remote_ssh_session = None;
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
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
        if let Some(mut sess) = self.remote_ssh_session.take() {
            sess.cancel();
        }
        self.remote_ssh_password_attempts = 0;
        self.remote_ssh_hostkey_input.clear();
        self.remote_ssh_password_input.clear();
        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
            ssh_state.stage = SshPickerStage::Input;
            ssh_state.error_message = None;
            ssh_state.focus_input = true;
        }
        cx.notify();
    }

    fn handle_ssh_submit_hostkey(&mut self, cx: &mut Context<Self>) {
        let answer = self.remote_ssh_hostkey_input.text().trim().to_lowercase();
        if answer == "yes" || answer == "y" {
            if let Some(ref mut sess) = self.remote_ssh_session {
                let _ = sess.send_response("yes".to_string());
            }
            self.remote_ssh_hostkey_input.clear();
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
                ssh_state.error_message = None;
                ssh_state.stage = SshPickerStage::Connecting {
                    status_message: "Authenticating with host...".to_string(),
                };
            }
            cx.notify();
        } else if answer == "no" || answer == "n" {
            if let Some(mut sess) = self.remote_ssh_session.take() {
                let _ = sess.send_response("no".to_string());
                sess.cancel();
            }
            self.remote_ssh_hostkey_input.clear();
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
                ssh_state.error_message = None;
                ssh_state.stage = SshPickerStage::Input;
                ssh_state.focus_input = true;
            }
            cx.notify();
        } else {
            if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
                ssh_state.error_message =
                    Some("Please type 'yes' or 'no' to continue.".to_string());
            }
            cx.notify();
        }
    }

    fn handle_ssh_submit_password(&mut self, cx: &mut Context<Self>) {
        let password = self.remote_ssh_password_input.text().to_string();
        self.remote_ssh_password_attempts = self.remote_ssh_password_attempts.saturating_add(1);
        if let Some(ref mut sess) = self.remote_ssh_session {
            let _ = sess.send_response(password);
        }
        self.remote_ssh_password_input.clear();
        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
            let target_title = ssh_state.target_title();
            ssh_state.stage = SshPickerStage::Connecting {
                status_message: format!("Authenticating with {target_title}"),
            };
        }
        cx.notify();
    }

    fn handle_ssh_toggle_password_mask(&mut self, cx: &mut Context<Self>) {
        if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview {
            if let SshPickerStage::PasswordPrompt {
                ref mut is_masked, ..
            } = ssh_state.stage
            {
                *is_masked = !*is_masked;
                cx.notify();
            }
        }
    }

    fn handle_remote_list_action(&mut self, action: ServerListAction, cx: &mut Context<Self>) {
        match action {
            ServerListAction::ConnectSsh => {
                self.navigate_remote_subview(
                    RemoteSubView::SshPicker(SshPickerState::new(Vec::new())),
                    cx,
                );
                if let Ok(rt) = tokio::runtime::Handle::try_current() {
                    let handle = rt.spawn_blocking(|| {
                        load_system_and_user_ssh_hosts()
                            .into_iter()
                            .collect::<Vec<String>>()
                    });
                    self.remote_folder_task = Some(cx.spawn(async move |this, cx| {
                        if let Ok(hosts) = handle.await {
                            let _ = this.update(cx, |shell, cx| {
                                if let RemoteSubView::SshPicker(ref mut ssh) =
                                    shell.remote_modal_state.subview
                                {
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
                let active_location = self.active_session().map(|s| s.session.location.clone());
                let next_state = match active_location.as_ref() {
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
                self.navigate_remote_subview(RemoteSubView::DevContainerPicker(next_state), cx);
            }
            ServerListAction::AddWslDistro => {
                self.navigate_remote_subview(RemoteSubView::WslPicker, cx);
            }
            ServerListAction::OpenWorkspace(ws) => {
                self.close_remote_servers_internal();
                self.dispatch_action(AppAction::OpenWorkspace(ws), cx);
            }
            ServerListAction::OpenServerPath { server, path } => {
                let ws = create_server_workspace(&server, &path);
                self.close_remote_servers_internal();
                self.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx);
            }
            ServerListAction::OpenFolder(server) => {
                self.open_folder_for_server(server, cx);
            }
            ServerListAction::ViewServerOptions(server) => {
                self.navigate_remote_subview(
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
        self.workspace_store.ensure_wsl_connection(&distro);
        let _ = self.workspace_store.save();
        if !self.step_back_remote_modal(cx) {
            self.remote_modal_state.subview = RemoteSubView::List;
            cx.notify();
        }
    }

    fn handle_folder_open_dir(&mut self, target_dir: String, cx: &mut Context<Self>) {
        let server = match &self.remote_modal_state.subview {
            RemoteSubView::FolderPicker(fp) => fp.server.clone(),
            _ => return,
        };
        self.workspace_store
            .add_remote_project(&server, &target_dir);
        let ws = create_server_workspace(&server, &target_dir);
        self.workspace_store.add_or_update(ws.clone());
        let _ = self.workspace_store.save();
        self.close_remote_servers_internal();
        self.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx);
    }

    fn handle_folder_tab_complete(&mut self, cx: &mut Context<Self>) {
        let next_drill = match &self.remote_modal_state.subview {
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
            if let RemoteSubView::FolderPicker(ref mut fp) = self.remote_modal_state.subview {
                fp.current_dir = clean_dir.clone();
                fp.path_query = query.clone();
                fp.entries.clear();
                fp.selected_index = 0;
                fp.focus_input = true;
            }
            self.remote_folder_path_input.set_text(query);
            self.trigger_folder_dir_load(server, clean_dir, cx);
            cx.notify();
        }
    }

    fn handle_server_option_action(&mut self, action: ServerOptionAction, cx: &mut Context<Self>) {
        match action {
            ServerOptionAction::CopyAddress(addr) => {
                cx.write_to_clipboard(ClipboardItem::new_string(addr));
                if let RemoteSubView::ServerOptions(ref mut opts) = self.remote_modal_state.subview
                {
                    opts.copied_flash_time = Some(Instant::now());
                }
                self.remote_copied_flash_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(1050))
                        .await;
                    let _ = this.update(cx, |shell, cx| {
                        if let RemoteSubView::ServerOptions(ref mut opts) =
                            shell.remote_modal_state.subview
                        {
                            opts.copied_flash_time = None;
                        }
                        cx.notify();
                    });
                }));
                cx.notify();
            }
            ServerOptionAction::EditNickname => {
                let current_nick = match &self.remote_modal_state.subview {
                    RemoteSubView::ServerOptions(opts) => match &opts.server {
                        ServerConnection::Ssh(conn) => {
                            Some(conn.nickname.clone().unwrap_or_default())
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(nick) = current_nick {
                    self.remote_nickname_editing = true;
                    self.remote_nickname_input.set_text(nick);
                    cx.notify();
                }
            }
            ServerOptionAction::RemoveServer => {
                let server = match &self.remote_modal_state.subview {
                    RemoteSubView::ServerOptions(opts) => Some(opts.server.clone()),
                    _ => None,
                };
                if let Some(srv) = server {
                    self.workspace_store.remove_server_connection(&srv);
                    let _ = self.workspace_store.save();
                    if !self.step_back_remote_modal(cx) {
                        self.remote_modal_state.subview = RemoteSubView::List;
                        cx.notify();
                    }
                }
            }
            ServerOptionAction::GoBack => {
                if !self.step_back_remote_modal(cx) {
                    self.close_remote_servers_internal();
                    cx.notify();
                }
            }
        }
    }

    fn handle_save_server_nickname(&mut self, cx: &mut Context<Self>) {
        let trimmed = self.remote_nickname_input.text().trim().to_string();
        let new_nick = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        if let RemoteSubView::ServerOptions(ref mut opts) = self.remote_modal_state.subview {
            if let ServerConnection::Ssh(ref mut conn) = opts.server {
                let host = conn.host.clone();
                conn.nickname = new_nick.clone();
                if let Some(stored) = self.workspace_store.find_ssh_connection_mut(&host) {
                    stored.nickname = new_nick;
                }
                let _ = self.workspace_store.save();
            }
        }
        self.remote_nickname_editing = false;
        self.remote_nickname_input.clear();
        cx.notify();
    }

    fn handle_remote_modal_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.overlays.top() != Some(OverlayLayer::RemoteServersModal) {
            return false;
        }
        let mods = &event.keystroke.modifiers;
        let no_cmd = !mods.control && !mods.alt && !mods.platform;
        let key = event.keystroke.key.as_str();
        let resolved = self
            .keymap
            .resolve_gpui_keystroke(&event.keystroke, &KeyContext::RemoteServers);

        let is_tab = (no_cmd && key == "tab") || resolved == Some(KeyAction::TabComplete);
        if is_tab
            && matches!(
                self.remote_modal_state.subview,
                RemoteSubView::FolderPicker(_)
            )
        {
            self.handle_folder_tab_complete(cx);
            cx.stop_propagation();
            return true;
        }

        let is_down = (no_cmd && key == "down") || resolved == Some(KeyAction::SelectNext);
        let is_up = (no_cmd && key == "up") || resolved == Some(KeyAction::SelectPrev);
        if is_down || is_up {
            match &mut self.remote_modal_state.subview {
                RemoteSubView::List => {
                    let total = collect_server_list_items(
                        &self.remote_modal_state.search_query,
                        &self.workspace_store,
                    )
                    .len();
                    step_selected_index(
                        &mut self.remote_modal_state.selected_index,
                        total,
                        is_down,
                        is_up,
                    );
                }
                RemoteSubView::WslPicker => {
                    let total = self.remote_wsl_state.distros().len();
                    step_selected_index(&mut self.remote_wsl_selected_index, total, is_down, is_up);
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
                RemoteSubView::ServerOptions(opts_state) if !self.remote_nickname_editing => {
                    let total = ServerOptionItem::list_for_server(&opts_state.server).len();
                    step_selected_index(&mut opts_state.selected_index, total, is_down, is_up);
                }
                RemoteSubView::SshPicker(_)
                | RemoteSubView::DevContainerPicker(_)
                | RemoteSubView::ServerOptions(_) => {}
            }
            cx.notify();
            cx.stop_propagation();
            return true;
        }

        let is_enter = (no_cmd && key == "enter") || resolved == Some(KeyAction::ConfirmSelection);
        if is_enter {
            match &self.remote_modal_state.subview {
                RemoteSubView::List => {
                    let items = collect_server_list_items(
                        &self.remote_modal_state.search_query,
                        &self.workspace_store,
                    );
                    if let Some(item) = items.get(self.remote_modal_state.selected_index) {
                        let action = item.action.clone();
                        self.handle_remote_list_action(action, cx);
                    }
                }
                RemoteSubView::WslPicker => {
                    if let Some(distro) = self
                        .remote_wsl_state
                        .distros()
                        .get(self.remote_wsl_selected_index)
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
                    if self.remote_nickname_editing {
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
            return true;
        }

        false
    }

    fn trigger_source_switcher_scan_if_docker(&mut self, cx: &mut Context<Self>) {
        let is_docker = self.active_session().is_some_and(|s| {
            matches!(
                s.session.location,
                WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))
            )
        });
        if !is_docker
            || self.source_switcher_state.in_flight
            || self.source_switcher_state.loaded.is_some()
        {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        self.source_switcher_state.in_flight = true;
        self.source_switcher_state.error = None;
        let handle = rt.spawn_blocking(|| {
            DockerTransport::list_running_containers_sync().map_err(|e| format!("{e:#}"))
        });
        self.source_switcher_scan_task = Some(cx.spawn(async move |this, cx| {
            let scan_res = match handle.await {
                Ok(res) => res,
                Err(join_err) => Err(format!("Container scan task failed: {join_err}")),
            };
            let _ = this.update(cx, |shell, cx| {
                if !shell.overlays.is_open(OverlayLayer::SourceSwitcher) {
                    return;
                }
                shell.source_switcher_state.in_flight = false;
                match scan_res {
                    Ok(list) => {
                        shell.source_switcher_state.loaded = Some(list);
                        shell.source_switcher_state.error = None;
                    }
                    Err(err) => {
                        shell.source_switcher_state.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn build_project_picker_sessions(&self) -> Vec<ProjectPickerSessionInfo> {
        let active_loc = self
            .sessions
            .get(self.active_session_index)
            .map(|s| &s.session.location);

        let mut out = Vec::with_capacity(self.sessions.len());
        for (idx, s) in self.sessions.iter().enumerate() {
            if matches!(
                s.session.location,
                WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))
            ) {
                let rep_ix =
                    if active_loc.is_some_and(|al| s.session.location.is_same_docker_project(al)) {
                        self.active_session_index
                    } else {
                        self.sessions
                            .iter()
                            .enumerate()
                            .find(|(_, other)| {
                                !other.session.is_following_container_logs()
                                    && s.session
                                        .location
                                        .is_same_docker_project(&other.session.location)
                            })
                            .or_else(|| {
                                self.sessions.iter().enumerate().find(|(_, other)| {
                                    s.session
                                        .location
                                        .is_same_docker_project(&other.session.location)
                                })
                            })
                            .map(|(j, _)| j)
                            .unwrap_or(idx)
                    };
                if idx != rep_ix {
                    continue;
                }
            }

            let is_active = idx == self.active_session_index
                || active_loc.is_some_and(|al| s.session.location.is_same_docker_project(al));

            let icon = if s.session.location.is_remote() {
                s.session.location.icon()
            } else {
                uwu_icons::IconName::Folder
            };
            out.push(ProjectPickerSessionInfo {
                session_index: idx,
                id: s.session.id,
                name: s.session.name.clone(),
                server_name: s.session.location.short_server_name().map(str::to_string),
                icon,
                target_summary: s.session.location.summary(),
                normalized_dir: s.session.location.normalized_dir(),
                is_active,
            });
        }
        out
    }

    fn build_active_container_sessions(&self) -> Vec<ActiveContainerSessionInfo> {
        let Some(active) = self.active_session() else {
            return Vec::new();
        };
        let active_loc = &active.session.location;
        if !matches!(
            active_loc,
            WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))
        ) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (idx, s) in self.sessions.iter().enumerate() {
            if let WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(ref d)) =
                s.session.location
            {
                if s.session.location.is_same_docker_project(active_loc)
                    || s.session.location.is_same(active_loc)
                {
                    let short_label = s.session.active_docker_short_label().unwrap_or_else(|| {
                        d.compose_service
                            .as_deref()
                            .filter(|svc| !svc.is_empty())
                            .unwrap_or(&d.container_name)
                            .to_string()
                    });
                    out.push(ActiveContainerSessionInfo {
                        session_index: idx,
                        container_name: d.container_name.clone(),
                        short_label,
                        source_summary: s.session.source_badge_label(),
                        is_active: idx == self.active_session_index,
                    });
                }
            }
        }
        out
    }

    fn close_session_at(&mut self, index: usize) -> bool {
        if index >= self.sessions.len() {
            return false;
        }
        let mut removed = self.sessions.remove(index);
        removed.session.stop_source();
        self.incremental_in_flight.remove(&removed.session.id);
        self.table_scrolls.remove(&removed.session.id);
        self.cell_context_menu = None;
        self.field_context_menu = None;
        self.column_resize_drag = None;
        self.detail_resize_drag = None;
        self.header_drag_pointer_x = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        self.vscrollbar_dragging = false;
        self.hscrollbar_dragging = false;

        if self.sessions.is_empty() {
            self.active_session_index = 0;
            self.search_input.clear();
            self.search_focused = false;
            self.close_source_switcher_internal();
        } else {
            if self.active_session_index > index {
                self.active_session_index -= 1;
            } else if self.active_session_index >= self.sessions.len() {
                self.active_session_index = self.sessions.len() - 1;
            }
            let is_docker_active = self.active_session().is_some_and(|s| {
                matches!(
                    s.session.location,
                    WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))
                )
            });
            if !is_docker_active {
                self.close_source_switcher_internal();
            }
            self.sync_search_input_from_active_session();
        }
        true
    }

    fn open_workspace_window_async(&self, ws: Workspace, cx: &mut Context<Self>) {
        let mut inherited_store = self.workspace_store.clone();
        inherited_store.add_or_update(ws.clone());
        let prebuilt_session = tokio::runtime::Handle::try_current().ok().map(|rt| {
            let mut gui_session = GuiSession::from_workspace(
                &ws,
                DEFAULT_WORKSPACE_CAPACITY,
                DEFAULT_WORKSPACE_DISPLAY_LIMIT,
            );
            if let Some(prefs) = inherited_store.get_viewer_prefs(&gui_session.viewer_key()) {
                gui_session.apply_viewer_prefs(prefs);
            }
            gui_session.session.spawn_load_environment(&rt);
            gui_session
        });
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Uwu Log".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_decorations: Some(WindowDecorations::Client),
            app_owns_titlebar_drag: true,
            window_min_size: Some(size(px(800.0), px(500.0))),
            ..Default::default()
        };
        cx.spawn(async move |_this, cx| {
            let _ = cx
                .open_window(options, move |window, cx| {
                    let root_entity = cx.new(|cx| {
                        let mut root = GpuiShellRoot::new(window, cx);
                        root.workspace_store = inherited_store;
                        if let Some(gui_session) = prebuilt_session {
                            root.sessions.insert(0, gui_session);
                            root.active_session_index = 0;
                            root.sync_search_input_from_active_session();
                            root.ensure_session_pump(cx);
                        }
                        root
                    });
                    let close_weak = root_entity.downgrade();
                    window.on_window_should_close(cx, move |_window, cx| {
                        let _ = close_weak.update(cx, |shell, _cx| {
                            shell.shutdown_and_persist(false);
                        });
                        true
                    });
                    root_entity
                })
                .await;
        })
        .detach();
    }

    fn begin_detail_resize(&mut self, pointer_x: f32, cx: &mut Context<Self>) {
        let start_w = self
            .active_session()
            .map(|s| {
                (self.last_viewport_width * s.view.shared.inspector.width_ratio)
                    .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH)
            })
            .unwrap_or(380.0);
        self.detail_resize_drag = Some((pointer_x, start_w));
        cx.notify();
    }

    #[inline]
    pub fn table_scroll_state(&self, session_id: uuid::Uuid) -> Option<&TableSessionScrollState> {
        self.table_scrolls.get(&session_id)
    }

    #[inline]
    pub fn is_autoscroll_active(&self) -> bool {
        self.autoscroll.is_some()
    }

    /// Cancels any active middle-mouse autoscroll session and returns `true` if one was active.
    pub fn cancel_autoscroll(&mut self, cx: &mut Context<Self>) -> bool {
        if self.autoscroll.take().is_some() {
            self.autoscroll_pointer = None;
            self.autoscroll_stepped_on_move = false;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Returns `true` when any overlay modal, cell context menu, autocomplete popup, or search
    /// history popup is currently open and must occlude table scroll-wheel input.
    fn has_blocking_scroll_overlay(&self) -> bool {
        if !self.overlays.is_empty()
            || self.cell_context_menu.is_some()
            || self.field_context_menu.is_some()
        {
            return true;
        }
        self.active_session().is_some_and(|s| {
            (s.view.search.autocomplete.is_open
                && !s.view.search.autocomplete.suggestions.is_empty())
                || s.view.search.history.is_open
        })
    }

    /// Centrally evaluates [`should_trigger_reverse_pagination`] after any scroll or navigation
    /// update and dispatches [`AppAction::LoadOlderLogs`] while guarding against double-fires.
    fn maybe_trigger_reverse_pagination(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((sid, tab, row_count, summary)) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                s.stream_summary(tab),
            )
        }) else {
            return false;
        };
        if row_count == 0 {
            return false;
        }
        let first_visible = self
            .table_scrolls
            .get(&sid)
            .and_then(|s| s.tab(tab).first_visible_row(row_count))
            .or_else(|| {
                self.active_session()
                    .and_then(|s| s.view.stream(tab).first_visible_row)
            });
        if should_trigger_reverse_pagination(first_visible, summary) {
            self.dispatch_action(AppAction::LoadOlderLogs(1000), cx)
        } else {
            false
        }
    }

    #[inline]
    pub fn open_cell_context_menu(&self) -> Option<&OpenCellContextMenu> {
        self.cell_context_menu.as_ref()
    }

    pub fn open_cell_context_menu_at(&mut self, menu: OpenCellContextMenu, cx: &mut Context<Self>) {
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        self.cell_context_menu = Some(menu);
        cx.notify();
    }

    pub fn close_cell_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cell_context_menu.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn begin_column_resize(
        &mut self,
        col_name: String,
        start_width: f32,
        pointer_x: f32,
        cx: &mut Context<Self>,
    ) {
        self.cell_context_menu = None;
        self.header_drag_pointer_x = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        if let Some(session) = self.active_session_mut() {
            session.view.shared.columns.clear_header_drag();
            session.view.shared.columns.table_animations.reset();
        }
        self.column_resize_drag = Some(ColumnResizeDrag {
            col_name,
            start_pointer_x: pointer_x,
            start_width,
        });
        cx.notify();
    }

    pub fn begin_header_drag(
        &mut self,
        col_name: String,
        width: f32,
        pointer_x: f32,
        cx: &mut Context<Self>,
    ) {
        self.cell_context_menu = None;
        self.column_resize_drag = None;
        self.autoscroll = None;
        self.autoscroll_pointer = None;
        self.autoscroll_stepped_on_move = false;
        if let Some(session) = self.active_session_mut() {
            session.view.shared.columns.header_drag = Some(HeaderDragState {
                name: col_name,
                width,
                offset_x: Some(width * 0.5),
            });
            self.header_drag_pointer_x = Some(pointer_x);
            cx.notify();
        }
    }

    pub fn begin_vscrollbar_drag(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.vscrollbar_dragging = true;
        self.hscrollbar_dragging = false;
        self.jump_vertical_scrollbar(ratio, cx);
    }

    pub fn begin_hscrollbar_drag(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.hscrollbar_dragging = true;
        self.vscrollbar_dragging = false;
        self.jump_horizontal_scrollbar(ratio, cx);
    }

    fn step_autoscroll(&mut self, pointer_x: f32, pointer_y: f32, cx: &mut Context<Self>) -> bool {
        let Some((mut state, _)) = self.autoscroll else {
            return false;
        };
        let out = state.step(pointer_x, pointer_y);
        let dir = pick_autoscroll_direction(out.delta_x, out.delta_y);
        self.autoscroll = Some((state, dir));

        if let Some((sid, tab, row_count, is_live, total_w)) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                s.view.stream(tab).is_auto_scroll,
                total_visible_columns_width(&visible_cols),
            )
        }) {
            let (updated_h, updated_first_vis, should_unlatch, should_latch) = {
                let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
                let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
                let updated_h = if out.delta_x != 0.0 {
                    scroll_tab.h_scroll_offset =
                        (scroll_tab.h_scroll_offset + out.delta_x).clamp(0.0, max_h);
                    Some(scroll_tab.h_scroll_offset)
                } else {
                    None
                };
                let mut should_unlatch = false;
                let mut should_latch = false;
                let mut updated_first_vis = None;
                if out.delta_y != 0.0 {
                    let base = scroll_tab.list_handle.0.borrow().base_handle.clone();
                    let cur = base.offset();
                    let base_max_y = f32::from(base.max_offset().y);
                    let max_y = if base_max_y.is_finite() && base_max_y > 0.0 {
                        base_max_y
                    } else {
                        (row_count as f32 * TABLE_ROW_HEIGHT - scroll_tab.viewport_height_px(400.0))
                            .max(0.0)
                    };
                    let next_y = (f32::from(cur.y) - out.delta_y).clamp(-max_y, 0.0);
                    base.set_offset(point(cur.x, px(next_y)));
                    scroll_tab.clear_cached_scroll_range();
                    updated_first_vis = scroll_tab.first_visible_row(row_count);
                    if out.delta_y < 0.0 && is_live {
                        should_unlatch = true;
                    } else if out.delta_y > 0.0 && !is_live && scroll_tab.is_at_bottom(row_count) {
                        should_latch = true;
                    }
                }
                (updated_h, updated_first_vis, should_unlatch, should_latch)
            };
            if let Some(h) = updated_h {
                if let Some(session) = self.active_session_mut() {
                    session.view.tab_or_main_mut(tab).hscroll_offset = h;
                    session.view.shared.columns.table_animations.reset();
                }
            }
            if let Some(first_vis) = updated_first_vis {
                if let Some(session) = self.active_session_mut() {
                    session.view.stream_mut(tab).first_visible_row = Some(first_vis);
                }
            }
            if should_unlatch {
                let _ = self.dispatch_action(AppAction::Unlatch, cx);
            } else if should_latch {
                let _ = self.dispatch_action(AppAction::Latch, cx);
            }
            if out.delta_y < 0.0 {
                let _ = self.maybe_trigger_reverse_pagination(cx);
            }
        }
        true
    }

    /// Updates active scrollbar drag, column resize, column header drag-reorder, or middle-mouse autoscroll.
    pub fn update_pointer_drag(&mut self, pointer_x: f32, pointer_y: f32, cx: &mut Context<Self>) {
        if self.overlays.top() == Some(OverlayLayer::ColumnsModal) {
            let spans = self.columns_modal_row_spans.borrow().clone();
            let swapped = self
                .active_session_mut()
                .and_then(|s| s.view.shared.columns.draft.as_mut())
                .is_some_and(|draft| {
                    if draft.dragged_index.is_none() {
                        return false;
                    }
                    let matching = filter_column_draft_indices(draft);
                    check_and_apply_modal_swap(draft, &matching, &spans, Some(pointer_y))
                });
            if swapped {
                cx.notify();
            }
            return;
        }

        if self.vscrollbar_dragging {
            if let Some((sid, tab)) = self
                .active_session()
                .map(|s| (s.session.id, s.view.active_tab))
            {
                let (origin_y, height) = self
                    .table_scrolls
                    .get(&sid)
                    .map(|st| {
                        let t = st.tab(tab);
                        let bounds = t.vscrollbar_bounds.get().or_else(|| t.body_bounds.get());
                        match bounds {
                            Some(b) if f32::from(b.size.height) > 1.0 => {
                                (f32::from(b.origin.y), f32::from(b.size.height))
                            }
                            _ => (0.0, t.viewport_height_px(400.0)),
                        }
                    })
                    .unwrap_or((0.0, 400.0));
                let ratio = compute_scrollbar_click_ratio(pointer_y, origin_y, height);
                self.jump_vertical_scrollbar(ratio, cx);
            }
            return;
        }

        if self.hscrollbar_dragging {
            if let Some((sid, tab)) = self
                .active_session()
                .map(|s| (s.session.id, s.view.active_tab))
            {
                let (origin_x, width) = self
                    .table_scrolls
                    .get(&sid)
                    .map(|st| {
                        let t = st.tab(tab);
                        let bounds = t.hscrollbar_bounds.get().or_else(|| t.body_bounds.get());
                        match bounds {
                            Some(b) if f32::from(b.size.width) > 1.0 => {
                                (f32::from(b.origin.x), f32::from(b.size.width))
                            }
                            _ => (0.0, t.viewport_width_px(1024.0)),
                        }
                    })
                    .unwrap_or((0.0, 1024.0));
                let ratio = compute_scrollbar_click_ratio(pointer_x, origin_x, width);
                self.jump_horizontal_scrollbar(ratio, cx);
            }
            return;
        }

        if let Some((start_px, start_w)) = self.detail_resize_drag {
            let delta = start_px - pointer_x;
            let next_w = (start_w + delta).clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
            let vp_w = self.last_viewport_width.max(DETAIL_MIN_WIDTH);
            if let Some(session) = self.active_session_mut() {
                session.view.shared.inspector.width_ratio = (next_w / vp_w).clamp(0.18, 0.7);
                cx.notify();
            }
            return;
        }

        if let Some(resize) = self.column_resize_drag.clone() {
            let delta = pointer_x - resize.start_pointer_x;
            let clamped = clamp_column_width(&resize.col_name, resize.start_width + delta);
            if let Some(session) = self.active_session_mut() {
                session.view.shared.columns.table_animations.reset();
                session
                    .view
                    .shared
                    .columns
                    .set_column_width(&resize.col_name, clamped);
                cx.notify();
            }
            return;
        }

        if self
            .active_session()
            .is_some_and(|s| s.view.shared.columns.header_drag.is_some())
        {
            self.header_drag_pointer_x = Some(pointer_x);
            cx.notify();
            return;
        }

        if self.autoscroll.is_some() {
            self.autoscroll_pointer = Some((pointer_x, pointer_y));
            self.step_autoscroll(pointer_x, pointer_y, cx);
            self.autoscroll_stepped_on_move = true;
            cx.notify();
        }
    }

    /// Commits any in-flight scrollbar drag, column resize, or drag-reorder and releases active autoscroll hold.
    pub fn end_pointer_drag(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;

        if self.vscrollbar_dragging {
            self.vscrollbar_dragging = false;
            changed = true;
        }
        if self.hscrollbar_dragging {
            self.hscrollbar_dragging = false;
            changed = true;
        }

        if self.detail_resize_drag.take().is_some() {
            changed = true;
        }
        if self.column_resize_drag.take().is_some() {
            if let Some(session) = self.active_session_mut() {
                session.view.shared.columns.schedule_save_after_drag();
            }
            changed = true;
        }

        let drag_px = self.header_drag_pointer_x.take();
        if let Some(session) = self.active_session_mut() {
            if let Some(drag) = session.view.shared.columns.header_drag.take() {
                let visible_cols: Vec<_> = session
                    .view
                    .shared
                    .columns
                    .columns
                    .iter()
                    .filter(|c| c.visible)
                    .cloned()
                    .collect();
                let h_scroll = session
                    .view
                    .tab_or_main(session.view.active_tab)
                    .hscroll_offset;
                let spans = compute_column_spans(&visible_cols, h_scroll);
                if let Some(target_idx) = drag_px
                    .and_then(|px_x| find_drop_target_idx(&drag.name, &visible_cols, &spans, px_x))
                {
                    if let Some(target_col) = visible_cols.get(target_idx) {
                        let now = Instant::now();
                        let old_positions: Vec<(String, f32)> = visible_cols
                            .iter()
                            .zip(spans.iter())
                            .map(|(c, (start, _))| (c.name.clone(), *start))
                            .collect();

                        session
                            .view
                            .shared
                            .columns
                            .move_column(&drag.name, &target_col.name);

                        let new_visible: Vec<_> = session
                            .view
                            .shared
                            .columns
                            .columns
                            .iter()
                            .filter(|c| c.visible)
                            .cloned()
                            .collect();
                        let new_spans = compute_column_spans(&new_visible, h_scroll);
                        for (col, (new_x, _)) in new_visible.iter().zip(new_spans.iter()) {
                            if let Some((_, old_x)) =
                                old_positions.iter().find(|(n, _)| n == &col.name)
                            {
                                if (old_x - new_x).abs() > 0.5 {
                                    session.view.shared.columns.table_animations.start(
                                        &col.name,
                                        Point2D::new(*old_x, 0.0),
                                        Point2D::new(*new_x, 0.0),
                                        now,
                                    );
                                }
                            }
                        }
                    }
                }
                session.view.shared.columns.schedule_save_after_drag();
                changed = true;
            }
        }

        if let Some(session) = self.active_session_mut() {
            if let Some(draft) = session.view.shared.columns.draft.as_mut() {
                if draft.dragged_index.take().is_some() {
                    changed = true;
                }
            }
        }

        if let Some((ref mut st, _)) = self.autoscroll {
            if st.is_holding {
                st.is_holding = false;
                if st.max_displacement > 6.0 {
                    self.autoscroll = None;
                    self.autoscroll_pointer = None;
                    self.autoscroll_stepped_on_move = false;
                }
                changed = true;
            }
        }

        if changed {
            cx.notify();
        }
    }

    pub fn toggle_middle_autoscroll(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        cx: &mut Context<Self>,
    ) {
        if self.has_blocking_scroll_overlay() {
            return;
        }
        if self.autoscroll.is_some() {
            self.autoscroll = None;
            self.autoscroll_pointer = None;
            self.autoscroll_stepped_on_move = false;
        } else {
            self.autoscroll = Some((
                AutoScrollState::begin(origin_x, origin_y),
                AutoScrollDirection::Idle,
            ));
            self.autoscroll_pointer = Some((origin_x, origin_y));
            self.autoscroll_stepped_on_move = false;
        }
        cx.notify();
    }

    /// Processes scroll-wheel input on the active virtualized log table:
    /// horizontal scrolling (Shift+wheel or delta.x), overflow-guarded Unlatch on wheel-up,
    /// bottom Latch on wheel-down, and reverse pagination when scrolling near row 0 while paused.
    pub fn handle_table_scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.has_blocking_scroll_overlay() {
            return;
        }
        if self.cancel_autoscroll(cx) {
            return;
        }

        let Some((sid, tab, row_count, summary, total_w)) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                s.stream_summary(tab),
                total_visible_columns_width(&visible_cols),
            )
        }) else {
            return;
        };

        let delta = event.delta.pixel_delta(px(TABLE_ROW_HEIGHT));
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);

        let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
        let viewport_h = scroll_tab.viewport_height_px(400.0);
        let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
        let content_h = row_count as f32 * TABLE_ROW_HEIGHT;

        // Shift + vertical wheel or horizontal wheel -> horizontal scroll
        if event.modifiers.shift && dy != 0.0 {
            scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset - dy).clamp(0.0, max_h);
            let updated_h = scroll_tab.h_scroll_offset;
            if let Some(session) = self.active_session_mut() {
                session.view.tab_or_main_mut(tab).hscroll_offset = updated_h;
                session.view.shared.columns.table_animations.reset();
            }
            cx.notify();
            return;
        }
        if dx != 0.0 {
            scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset - dx).clamp(0.0, max_h);
            let updated_h = scroll_tab.h_scroll_offset;
            if let Some(session) = self.active_session_mut() {
                session.view.tab_or_main_mut(tab).hscroll_offset = updated_h;
                session.view.shared.columns.table_animations.reset();
            }
            cx.notify();
        }

        let (v_offset, first_visible, at_bottom) = {
            let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
            if dy != 0.0 {
                scroll_tab.clear_cached_scroll_range();
            }
            (
                scroll_tab.vertical_offset_px(),
                scroll_tab.first_visible_row(row_count),
                scroll_tab.is_at_bottom(row_count),
            )
        };

        if let Some(session) = self.active_session_mut() {
            session.view.stream_mut(tab).first_visible_row = first_visible;
        }

        // Scroll up (positive GPUI delta.y) unlatches ONLY when content actually overflows
        let has_vertical_overflow = content_h > viewport_h + 1.0 || v_offset > 0.5;
        if dy > 0.0 && has_vertical_overflow {
            let _ = self.dispatch_action(AppAction::Unlatch, cx);
        } else if dy < 0.0 && at_bottom && !summary.is_live {
            let _ = self.dispatch_action(AppAction::Latch, cx);
        }

        let _ = self.maybe_trigger_reverse_pagination(cx);
        if dy > 0.0 {
            self.pending_reverse_pagination_check = true;
        }
        if dy != 0.0 {
            cx.notify();
        }
    }

    pub fn jump_vertical_scrollbar(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let Some((sid, tab, row_count)) = self
            .active_session()
            .map(|s| (s.session.id, s.view.active_tab, s.active_logs().len()))
        else {
            return;
        };
        if row_count == 0 {
            return;
        }
        let target_row =
            ((ratio.clamp(0.0, 1.0) * (row_count - 1) as f32).round() as usize).min(row_count - 1);
        {
            let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
            scroll_tab.scroll_to_row(target_row, Some(ScrollAlign::Min));
        }
        if let Some(session) = self.active_session_mut() {
            session.view.stream_mut(tab).first_visible_row = Some(target_row);
        }
        if target_row + 1 < row_count {
            let _ = self.dispatch_action(AppAction::Unlatch, cx);
        } else {
            let _ = self.dispatch_action(AppAction::Latch, cx);
        }
        let _ = self.maybe_trigger_reverse_pagination(cx);
        cx.notify();
    }

    pub fn jump_horizontal_scrollbar(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let Some((sid, tab, total_w)) = self.active_session().map(|s| {
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                s.view.active_tab,
                total_visible_columns_width(&visible_cols),
            )
        }) else {
            return;
        };
        let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
        let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
        let next_h = (ratio.clamp(0.0, 1.0) * max_h).clamp(0.0, max_h);
        scroll_tab.h_scroll_offset = next_h;
        if let Some(session) = self.active_session_mut() {
            session.view.tab_or_main_mut(tab).hscroll_offset = next_h;
            session.view.shared.columns.table_animations.reset();
        }
        cx.notify();
    }

    /// Spawns off-thread reverse pagination (`ArrowStorage::search_before`) emitting
    /// [`AppEvent::ReversePaginationReady`] over `event_tx`, guarding duplicate in-flight requests.
    pub fn spawn_reverse_pagination(
        &mut self,
        is_unfiltered: bool,
        page_size: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = self.active_session_mut() else {
            return false;
        };
        let session_id = active.session.id;
        let tab = if is_unfiltered {
            ActiveTab::Unfiltered
        } else {
            ActiveTab::Filtered
        };

        if active.view.stream(tab).reached_oldest || active.view.stream(tab).is_loading_older {
            return false;
        }
        let Some(before_id) = active.view.stream(tab).cached_logs.first().map(|e| e.id) else {
            return false;
        };

        active.view.stream_mut(tab).is_loading_older = true;
        active.view.stream_mut(tab).unlatch();

        let query = if is_unfiltered {
            String::new()
        } else {
            active.view.search.query.clone()
        };
        let engine = Arc::clone(&active.session.engine);
        let tx = self.event_tx.clone();

        cx.background_executor()
            .spawn(async move {
                let logs = engine.search_before(&query, before_id, page_size);
                let reached_oldest = logs.len() < page_size;
                let _ = tx.send(AppEvent::ReversePaginationReady {
                    session_id,
                    logs,
                    is_unfiltered,
                    reached_oldest,
                });
            })
            .detach();

        cx.notify();
        true
    }

    /// Spawns an off-thread `ArrowStorage::get_unfiltered_events` snapshot fetch for the active
    /// session's Raw Stream tab and applies results without blocking the GPUI UI thread.
    pub fn spawn_refresh_unfiltered_snapshot(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.active_session() else {
            return false;
        };
        let session_id = active.session.id;
        let target_id = active.view.raw_tab().and_then(|r| r.target_id());
        let engine = Arc::clone(&active.session.engine);
        let weak = cx.entity().downgrade();

        cx.spawn(async move |_this, cx| {
            let (target_idx, unfiltered) = cx
                .background_executor()
                .spawn(async move { engine.get_unfiltered_events(target_id, RAW_STREAM_LIMIT) })
                .await;

            let _ = weak.update(cx, |shell, cx| {
                if let Some(session) = shell
                    .sessions
                    .iter_mut()
                    .find(|s| s.session.id == session_id)
                {
                    if let Some(raw) = session.view.raw_tab_mut() {
                        raw.stream.reached_oldest = false;
                        raw.stream.cached_logs = unfiltered;
                        raw.stream.pending_scroll = target_idx
                            .map(|idx| ScrollCommand::Row(idx, Some(ScrollAlign::Center)));
                    }
                    cx.notify();
                }
            });
        })
        .detach();

        cx.notify();
        true
    }

    fn apply_horizontal_scroll_delta(&mut self, delta: f32) {
        let Some((sid, tab, total_w)) = self.active_session().map(|s| {
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                s.view.active_tab,
                total_visible_columns_width(&visible_cols),
            )
        }) else {
            return;
        };
        let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
        let max_h = scroll_tab.max_horizontal_scroll(total_w, 1024.0);
        scroll_tab.h_scroll_offset = (scroll_tab.h_scroll_offset + delta).clamp(0.0, max_h);
        let updated_h = scroll_tab.h_scroll_offset;
        if let Some(session) = self.active_session_mut() {
            session.view.tab_or_main_mut(tab).hscroll_offset = updated_h;
            session.view.shared.columns.table_animations.reset();
        }
    }

    fn copy_selected_log_to_clipboard(&self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.active_session() else {
            return false;
        };
        let tab = session.view.active_tab;
        let picked_event = session
            .view
            .shared
            .inspector
            .selected_log
            .as_ref()
            .or_else(|| session.view.stream(tab).selected_log.as_ref())
            .or_else(|| session.active_logs().get(session.first_visible_row()));

        let Some(event) = picked_event else {
            return false;
        };

        let text = if session.view.shared.inspector.is_beauty_payload && !event.fields.is_empty() {
            let formatted = event.beauty_display();
            if event
                .raw_field_for_standard(uwu_core_schema::StandardField::Message)
                .is_none()
                && !event.message.is_empty()
            {
                format!("{}\n{}", event.message, formatted)
            } else {
                formatted.into_owned()
            }
        } else {
            let formatted = event.raw_display();
            if !event.fields.is_empty()
                && event
                    .raw_field_for_standard(uwu_core_schema::StandardField::Message)
                    .is_none()
                && !event.message.is_empty()
            {
                format!("{} {}", formatted, event.message)
            } else {
                formatted.into_owned()
            }
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    #[inline]
    pub fn search_input(&self) -> &TextInputState {
        &self.search_input
    }

    #[inline]
    pub fn search_input_mut(&mut self) -> &mut TextInputState {
        &mut self.search_input
    }

    #[inline]
    pub fn is_search_focused(&self) -> bool {
        self.search_focused
    }

    #[inline]
    pub fn search_input_bounds(&self) -> Option<Bounds<Pixels>> {
        self.search_input_bounds.get()
    }

    #[cfg(test)]
    pub(crate) fn set_platform(&mut self, platform: WindowControlsPlatform) {
        self.platform = platform;
    }

    #[inline]
    pub fn workspace_store(&self) -> &WorkspaceStore {
        &self.workspace_store
    }

    #[inline]
    pub fn workspace_store_mut(&mut self) -> &mut WorkspaceStore {
        &mut self.workspace_store
    }

    #[inline]
    pub fn platform(&self) -> WindowControlsPlatform {
        self.platform
    }

    #[inline]
    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    #[inline]
    pub fn event_tx(&self) -> tokio_mpsc::UnboundedSender<AppEvent> {
        self.event_tx.clone()
    }

    #[inline]
    pub fn active_context(&self) -> KeyContext {
        match self.overlays.top() {
            Some(OverlayLayer::RemoteServersModal) => KeyContext::RemoteServers,
            Some(
                OverlayLayer::MainMenu
                | OverlayLayer::ThemeSubmenu
                | OverlayLayer::AboutModal
                | OverlayLayer::LaunchModal
                | OverlayLayer::ProjectPicker
                | OverlayLayer::ColumnsModal
                | OverlayLayer::KeymapModal
                | OverlayLayer::SourceSwitcher,
            ) => KeyContext::Modal,
            None => {
                if self.search_focused {
                    let ac_open = self.active_session().is_some_and(|s| {
                        s.view.search.autocomplete.is_open
                            && !s.view.search.autocomplete.suggestions.is_empty()
                    });
                    if ac_open {
                        KeyContext::Autocomplete
                    } else {
                        KeyContext::SearchInput
                    }
                } else if self.active_session().is_some() {
                    KeyContext::Table
                } else {
                    KeyContext::Global
                }
            }
        }
    }

    /// Spawns a non-blocking background search off the GPUI UI thread (using Tokio's blocking pool
    /// or GPUI's background executor), honoring cooperative early cancellation via
    /// `active_query_atomic` and emitting `AppEvent::SearchResultsReady` / `SearchCountUpdated`.
    pub fn spawn_search(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.active_session_mut() else {
            return;
        };
        active.view.search.needs_search = false;
        active.view.search.last_query = active.view.search.query.clone();
        active.view.search.last_search_time = Instant::now();
        let (query_id, cancel_token) = active.view.search.advance_query();
        let session_id = active.session.id;
        let query = active.view.search.query.clone();
        let limit = active.session.display_limit();
        let engine = Arc::clone(&active.session.engine);
        let tx = self.event_tx.clone();
        self.incremental_in_flight.remove(&session_id);

        let run_search = move || {
            let Some((phase1, count_task)) =
                engine.search_phase1(&query, limit, &cancel_token, query_id)
            else {
                return;
            };
            if cancel_token.load(Ordering::Relaxed) != query_id {
                return;
            }
            let _ = tx.send(AppEvent::SearchResultsReady {
                session_id,
                query_id,
                total_matched: phase1.total_matched,
                logs: phase1.logs,
                is_count_exact: phase1.is_count_exact,
            });

            if let Some(task) = count_task {
                if let Some(exact_total) = task.execute(&cancel_token, query_id) {
                    if cancel_token.load(Ordering::Relaxed) == query_id {
                        let _ = tx.send(AppEvent::SearchCountUpdated {
                            session_id,
                            query_id,
                            total_matched: exact_total,
                        });
                    }
                }
            }
        };

        // Run off the GPUI UI thread on GPUI's background executor (real OS threadpool in
        // production, deterministic cooperative background scheduler under `#[gpui::test]`),
        // invoking ArrowStorage/Rayon `search_phase1` + phase-2 exact counting without blocking UI.
        cx.background_executor()
            .spawn(async move {
                run_search();
            })
            .detach();
    }

    fn sync_search_input_from_active_session(&mut self) {
        if let Some(query) = self.active_session().map(|s| s.view.search.query.clone()) {
            if self.search_input.text() != query {
                self.search_input.set_text(query);
            }
        }
    }

    fn sync_active_session_from_search_input(&mut self, cx: &mut Context<Self>) {
        let new_query = self.search_input.text().to_string();
        let updated = if let Some(session) = self.active_session_mut() {
            session.view.search.query = new_query;
            session.view.search.history.close_popup();
            let fields = session.view.search.get_available_fields();
            let (suggestions, range) = generate_suggestions(&session.view.search.query, &fields);
            session.view.search.autocomplete.suggestions = suggestions;
            session.view.search.autocomplete.active_token_range = range;
            session.view.search.autocomplete.selected_index = 0;
            session.view.search.autocomplete.is_open =
                !session.view.search.autocomplete.suggestions.is_empty();
            session
                .view
                .search
                .history
                .mark_query_changed(Instant::now());
            session.view.search.mark_needs_search();
            true
        } else {
            false
        };
        if updated {
            self.spawn_search(cx);
            self.ensure_session_pump(cx);
        }
    }

    fn has_active_session_pump_work(&self) -> bool {
        self.sessions.iter().any(|s| {
            let env_loading = matches!(s.session.env_status, EnvLoadStatus::Loading { .. })
                && s.session.env_channel_rx.is_some();
            let has_new_logs =
                s.session.engine.total_processed() > s.view.main_tab().last_processed_count();
            let has_in_flight = self.incremental_in_flight.contains(&s.session.id);
            let has_pending_history = s.view.search.history.pending_record;
            s.session.is_source_running
                || env_loading
                || has_new_logs
                || has_in_flight
                || has_pending_history
        })
    }

    /// Returns whether the background reactive session pump is currently active.
    pub fn is_session_pump_active(&self) -> bool {
        self.session_pump_task.is_some()
    }

    /// Ensures the active-work-gated reactive session pump is running whenever at least one
    /// session has a running source, pending environment load, newly ingested logs, pending
    /// incremental scan, or pending debounced search history. Exits immediately when all
    /// sessions become idle so zero spurious `cx.notify()` repaints fire at rest.
    pub fn ensure_session_pump(&mut self, cx: &mut Context<Self>) {
        if self.session_pump_task.is_some() || !self.has_active_session_pump_work() {
            return;
        }

        self.session_pump_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(SESSION_PUMP_INTERVAL).await;

            let keep_running = this
                .update(cx, |shell, cx| {
                    shell.pump_sessions_tick(cx);
                    let still_active = shell.has_active_session_pump_work();
                    if !still_active {
                        shell.session_pump_task = None;
                    }
                    still_active
                })
                .unwrap_or(false);

            if !keep_running {
                break;
            }
        }));
    }

    fn pump_sessions_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut ui_changed = false;
        let mut incremental_jobs = Vec::new();

        for session in &mut self.sessions {
            let was_running = session.session.is_source_running;
            let prev_env_discriminant = std::mem::discriminant(&session.session.env_status);

            session.session.tick();

            let env_discriminant = std::mem::discriminant(&session.session.env_status);
            if env_discriminant != prev_env_discriminant {
                ui_changed = true;
                if !matches!(session.session.env_status, EnvLoadStatus::Loading { .. }) {
                    session.session.env_channel_rx = None;
                }
            } else if matches!(session.session.env_status, EnvLoadStatus::Loading { .. })
                && session
                    .session
                    .env_channel_rx
                    .as_ref()
                    .is_some_and(|rx| rx.is_closed() && rx.is_empty())
            {
                session.session.env_channel_rx = None;
            }

            if session.session.is_source_running != was_running {
                ui_changed = true;
            }

            if session.view.search.history.pending_record {
                let query = session.view.search.query.clone();
                session
                    .view
                    .search
                    .history
                    .try_debounced_record(&query, now);
                if !session.view.search.history.pending_record {
                    ui_changed = true;
                }
            }

            let collisions_ver = session.session.engine.get_collisions_version();
            if collisions_ver != session.view.warnings.last_version {
                let collisions = session.session.engine.get_field_collisions();
                session.view.warnings.sync(collisions_ver, collisions);
                ui_changed = true;
            }

            let total_processed = session.session.engine.total_processed();
            let prev_processed = session.view.main_tab().last_processed_count();
            if total_processed > prev_processed && !session.view.search.needs_search {
                let prev_schema_ver = session.view.search.last_synced_schema_version;
                session.sync_engine_schema_if_changed();
                if session.view.search.last_synced_schema_version != prev_schema_ver {
                    ui_changed = true;
                }

                let sid = session.session.id;
                if !self.incremental_in_flight.contains(&sid) {
                    let want_filtered = session.should_stream_filtered();
                    let want_unfiltered = session.should_stream_unfiltered();
                    if want_filtered || want_unfiltered {
                        incremental_jobs.push((
                            sid,
                            Arc::clone(&session.session.engine),
                            session.view.search.query.clone(),
                            prev_processed,
                            session.view.search.active_query_id,
                            Arc::clone(&session.view.search.active_query_atomic),
                            want_filtered,
                            want_unfiltered,
                        ));
                    } else {
                        session
                            .view
                            .main_tab_mut()
                            .set_last_processed_count(total_processed);
                        ui_changed = true;
                    }
                }
            }
        }

        for (
            session_id,
            engine,
            query,
            prev_processed,
            expected_query_id,
            cancel_token,
            want_filtered,
            want_unfiltered,
        ) in incremental_jobs
        {
            self.incremental_in_flight.insert(session_id);
            let tx = self.event_tx.clone();
            let run_incremental = move || {
                let before = engine.total_processed();
                let filtered_res = if want_filtered {
                    Some(engine.filter_incremental(&query, prev_processed))
                } else {
                    None
                };
                let unfiltered_res = if want_unfiltered {
                    Some(engine.filter_incremental("", prev_processed))
                } else {
                    None
                };
                let after = engine.total_processed();

                if cancel_token.load(Ordering::Relaxed) != expected_query_id {
                    return;
                }

                if let Some((_unfiltered_matched, unfiltered_logs)) = unfiltered_res {
                    if !unfiltered_logs.is_empty() {
                        let _ = tx.send(AppEvent::IncrementalUnfilteredReady {
                            session_id,
                            logs: unfiltered_logs,
                        });
                    }
                }

                let (matched, logs) = filtered_res.unwrap_or((0, Vec::new()));
                let total_processed = if before == after {
                    after
                } else {
                    before
                        .max(prev_processed.saturating_add(matched as u64))
                        .min(after)
                };
                let _ = tx.send(AppEvent::IncrementalLogsReady {
                    session_id,
                    matched,
                    logs,
                    total_processed,
                });
            };

            // Run off the GPUI UI thread on GPUI's background executor (real OS threadpool in
            // production, deterministic cooperative background scheduler under `#[gpui::test]`),
            // invoking ArrowStorage/Rayon `filter_incremental` without blocking UI.
            cx.background_executor()
                .spawn(async move {
                    run_incremental();
                })
                .detach();
        }

        if ui_changed {
            cx.notify();
        }
    }

    /// Handles the CSD window close button: closes only the current window when multiple
    /// windows are open, or dispatches [`AppAction::QuitApp`] for the last remaining window.
    pub fn handle_window_close_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.windows().len() > 1 {
            self.shutdown_and_persist(false);
            window.remove_window();
        } else if !self.dispatch_action(AppAction::QuitApp, cx) {
            window.remove_window();
        }
    }

    /// Blurs search input focus, clears any IME preedit state, and closes open search popups.
    pub fn blur_search(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        if self.search_focused {
            self.search_focused = false;
            changed = true;
        }
        if self.search_input.marked_range().is_some() {
            self.search_input.unmark_text();
            changed = true;
        }
        if self.dismiss_search_popups(cx) {
            changed = true;
        } else if changed {
            cx.notify();
        }
        changed
    }

    /// Applies an autocomplete item selected by click and syncs the search input buffer.
    pub fn apply_autocomplete_selection(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let updated_query = {
            let Some(session) = self.active_session_mut() else {
                return false;
            };
            if let Some(item) = session
                .view
                .search
                .autocomplete
                .suggestions
                .get(index)
                .cloned()
            {
                session.view.search.autocomplete.selected_index = index;
                session.view.search.apply_autocomplete_suggestion(&item);
                session.view.search.mark_needs_search();
                Some(session.view.search.query.clone())
            } else {
                None
            }
        };

        if let Some(updated_query) = updated_query {
            self.search_input.set_text(updated_query);
            self.search_focused = true;
            self.spawn_search(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Applies a search history entry selected by click and syncs the search input buffer.
    pub fn apply_history_selection(&mut self, query: String, cx: &mut Context<Self>) -> bool {
        {
            let Some(session) = self.active_session_mut() else {
                return false;
            };
            session.view.search.query = query.clone();
            session.view.search.history.apply_history_item(&query);
            session.view.search.autocomplete.is_open = false;
            session.view.search.autocomplete.suggestions.clear();
            session.view.search.autocomplete.just_applied = true;
            session.view.search.mark_needs_search();
        }
        self.search_input.set_text(query);
        self.search_focused = true;
        self.spawn_search(cx);
        cx.notify();
        true
    }

    /// Clears all search history entries for the active session.
    pub fn clear_search_history(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.active_session_mut() else {
            return false;
        };
        session.view.search.history.entries.clear();
        session.view.search.history.pending_record = false;
        cx.notify();
        true
    }

    /// Closes open search popups (autocomplete & history) without modifying overlays.
    pub fn dismiss_search_popups(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.active_session_mut() else {
            return false;
        };
        let mut changed = false;
        if session.view.search.autocomplete.is_open {
            session.view.search.autocomplete.is_open = false;
            changed = true;
        }
        if session.view.search.history.is_open {
            session.view.search.history.close_popup();
            changed = true;
        }
        if changed {
            cx.notify();
        }
        changed
    }

    /// Collects visible toasts ordered oldest-at-top to newest-at-bottom, combining session-derived
    /// diagnostics (`build_field_collision_toast`, `build_buffer_overflow_toast`) with queued toasts.
    pub fn collect_visible_toasts(&self) -> Vec<ToastItem> {
        let mut combined = Vec::new();
        if let Some(session) = self.active_session() {
            if let Some(collision) = build_field_collision_toast(session) {
                combined.push(collision);
            }
            if let Some(overflow) = build_buffer_overflow_toast(session) {
                combined.push(overflow);
            }
        }
        combined.extend(self.toasts.visible_top_to_bottom().iter().cloned());
        if combined.len() > MAX_VISIBLE_TOASTS {
            combined.drain(0..(combined.len() - MAX_VISIBLE_TOASTS));
        }
        combined
    }

    /// Dismisses a toast by ID and payload (handling both stacked toasts and session-derived alerts).
    pub fn dismiss_toast(
        &mut self,
        id: u64,
        dismiss: ToastDismiss,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = match dismiss {
            ToastDismiss::Custom(_) => self.toasts.dismiss_by_id(id).is_some(),
            ToastDismiss::DevContainerSuggest(dir_key) => {
                self.devcontainer_probe_cache.dismiss(&dir_key);
                let _ = self.toasts.dismiss_by_id(id);
                true
            }
            ToastDismiss::BufferOverflow => {
                let mut updated = self.toasts.dismiss_by_id(id).is_some();
                if let Some(session) = self.active_session_mut() {
                    if !session.view.buffer_overflow_dismissed {
                        session.view.buffer_overflow_dismissed = true;
                        updated = true;
                    }
                }
                updated
            }
            ToastDismiss::Action(action_name) => {
                let removed = self.toasts.dismiss_by_id(id).is_some();
                let handled = if action_name == "DismissFieldWarnings" {
                    self.dispatch_action(AppAction::DismissFieldWarnings, cx)
                } else {
                    false
                };
                removed || handled
            }
        };

        if changed {
            cx.notify();
        }
        changed
    }

    /// Switches the active theme in both the shared `uwu_ui_core::theme` registry and this shell instance,
    /// triggering a GPUI re-render if `id` exists.
    pub fn set_theme(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if let Some(gpui_theme) = switch_gpui_theme(id) {
            self.theme = gpui_theme;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Dispatches an [`AppAction`] with exhaustive variant matching (no wildcard swallowing).
    /// Returns `true` if handled and state was updated.
    pub fn dispatch_action(&mut self, action: AppAction, cx: &mut Context<Self>) -> bool {
        match action {
            AppAction::SwitchTheme(theme_id) => {
                if self.set_theme(&theme_id, cx) {
                    self.workspace_store.active_theme = Some(theme_id);
                    true
                } else {
                    false
                }
            }
            AppAction::DismissTopLayer => {
                if self.cancel_autoscroll(cx) {
                    return true;
                }
                if self.cell_context_menu.take().is_some() {
                    cx.notify();
                    return true;
                }
                if self.field_context_menu.take().is_some() {
                    cx.notify();
                    return true;
                }
                if let Some(session) = self.active_session_mut() {
                    if session.view.search.autocomplete.is_open {
                        session.view.search.autocomplete.is_open = false;
                        cx.notify();
                        return true;
                    }
                    if session.view.search.history.is_open {
                        session.view.search.history.close_popup();
                        cx.notify();
                        return true;
                    }
                }
                if self.overlays.top() == Some(OverlayLayer::KeymapModal) {
                    if let Some(ref mut km_state) = self.keymap_modal_state {
                        if km_state.search_recording {
                            km_state.search_recording = false;
                            cx.notify();
                            return true;
                        }
                        if let Some(ref mut cust) = km_state.customizer {
                            if cust.is_recording_keystroke {
                                cust.is_recording_keystroke = false;
                                cx.notify();
                                return true;
                            }
                            km_state.close_customizer();
                            self.keymap_customizer_context_focused = false;
                            cx.notify();
                            return true;
                        }
                    }
                }
                if self.overlays.top() == Some(OverlayLayer::RemoteServersModal) {
                    if self.remote_nickname_editing {
                        self.remote_nickname_editing = false;
                        self.remote_nickname_input.clear();
                        cx.notify();
                        return true;
                    }
                    if matches!(
                        self.remote_modal_state.subview,
                        RemoteSubView::SshPicker(ref ssh_state)
                            if !matches!(ssh_state.stage, SshPickerStage::Input)
                    ) {
                        self.handle_ssh_cancel_stage(cx);
                        return true;
                    }
                    if self.step_back_remote_modal(cx) {
                        return true;
                    }
                }
                if let Some(popped) = self.overlays.pop() {
                    match popped {
                        OverlayLayer::ThemeSubmenu => {
                            self.restore_uncommitted_theme_preview(cx);
                        }
                        OverlayLayer::MainMenu => {
                            self.overlays.close(OverlayLayer::ThemeSubmenu);
                            self.restore_uncommitted_theme_preview(cx);
                        }
                        OverlayLayer::ProjectPicker => {
                            self.project_picker_input.clear();
                            self.project_picker_selected_index = 0;
                        }
                        OverlayLayer::SourceSwitcher => {
                            self.source_switcher_scan_task = None;
                            self.source_switcher_state.reset();
                        }
                        OverlayLayer::LaunchModal => {
                            self.launch_modal_draft = None;
                            self.launch_modal_error = None;
                        }
                        OverlayLayer::ColumnsModal => {
                            if let Some(session) = self.active_session_mut() {
                                session.view.shared.columns.close_modal();
                            }
                            self.columns_filter_input.clear();
                        }
                        OverlayLayer::KeymapModal => {
                            self.keymap_modal_state = None;
                            self.keymap_search_input.clear();
                            self.keymap_customizer_context_input.clear();
                            self.keymap_customizer_context_focused = false;
                        }
                        OverlayLayer::AboutModal => {}
                        OverlayLayer::RemoteServersModal => {
                            self.close_remote_servers_internal();
                        }
                    }
                    cx.notify();
                    true
                } else if self.search_focused {
                    self.search_focused = false;
                    cx.notify();
                    true
                } else if self
                    .active_session()
                    .is_some_and(|s| s.view.active_tab == ActiveTab::Unfiltered)
                {
                    if let Some(session) = self.active_session_mut() {
                        session.close_unfiltered_stream();
                    }
                    cx.notify();
                    true
                } else if self
                    .active_session()
                    .is_some_and(|s| s.view.shared.inspector.selected_log.is_some())
                {
                    if let Some(session) = self.active_session_mut() {
                        session.set_selected_log(None);
                    }
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::QuitApp => {
                self.overlays.close_main_menu();
                self.shutdown_and_persist(cfg!(not(test)));
                self.should_quit = true;
                cx.notify();
                cx.quit();
                true
            }
            AppAction::OpenWorkspace(ws) => {
                if let Some(pos) = self
                    .sessions
                    .iter()
                    .position(|s| s.session.id == ws.id || s.session.location.is_same(&ws.location))
                {
                    if pos > 0 {
                        let existing = self.sessions.remove(pos);
                        self.sessions.insert(0, existing);
                    }
                } else {
                    let mut gui_session = GuiSession::from_workspace(
                        &ws,
                        DEFAULT_WORKSPACE_CAPACITY,
                        DEFAULT_WORKSPACE_DISPLAY_LIMIT,
                    );
                    if let Some(prefs) = self
                        .workspace_store
                        .get_viewer_prefs(&gui_session.viewer_key())
                    {
                        gui_session.apply_viewer_prefs(prefs);
                    }
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        gui_session.session.spawn_load_environment(&rt);
                    }
                    self.sessions.insert(0, gui_session);
                }
                self.active_session_index = 0;
                self.cell_context_menu = None;
                self.field_context_menu = None;
                self.sync_search_input_from_active_session();
                self.workspace_store.add_or_update(*ws);
                self.close_project_picker_internal();
                self.ensure_session_pump(cx);
                cx.notify();
                true
            }
            AppAction::DeleteWorkspace(id) => {
                let before = self.workspace_store.recent_workspaces.len();
                self.workspace_store.remove(id);
                if self.workspace_store.recent_workspaces.len() != before {
                    self.clamp_project_picker_selection();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::DismissFieldWarnings => {
                if let Some(session) = self.active_session_mut() {
                    session.view.warnings.dismiss_current();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::FocusSearch => {
                if let Some(session) = self.active_session_mut() {
                    session.view.search.focus_requested = false;
                    self.search_focused = true;
                    self.sync_search_input_from_active_session();
                    self.search_input.select_all();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ToggleSearchHistory => {
                if let Some(session) = self.active_session_mut() {
                    let opened = session.view.search.history.toggle_popup();
                    if opened {
                        session.view.search.autocomplete.is_open = false;
                        session.view.search.autocomplete.suggestions.clear();
                    }
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ApplyFilterTerm(term) => {
                let updated = if let Some(session) = self.active_session_mut() {
                    session.apply_filter_term(&term);
                    session.view.search.mark_needs_search();
                    Some(session.view.search.query.clone())
                } else {
                    None
                };
                if let Some(updated) = updated {
                    self.search_input.set_text(updated);
                    self.spawn_search(cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ExcludeFilterTerm(term) => {
                let updated = if let Some(session) = self.active_session_mut() {
                    session.exclude_filter_term(&term);
                    session.view.search.mark_needs_search();
                    Some(session.view.search.query.clone())
                } else {
                    None
                };
                if let Some(updated) = updated {
                    self.search_input.set_text(updated);
                    self.spawn_search(cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ClearQuery => {
                let cleared = if let Some(session) = self.active_session_mut() {
                    session.view.search.clear();
                    if session.view.active_tab == ActiveTab::Unfiltered {
                        session.close_unfiltered_stream();
                    }
                    session.view.search.mark_needs_search();
                    true
                } else {
                    false
                };
                if cleared {
                    self.search_input.clear();
                    self.spawn_search(cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::CommitSearch => {
                let pending_input = self
                    .search_focused
                    .then(|| self.search_input.text().to_string());
                let committed = if let Some(session) = self.active_session_mut() {
                    if let Some(input_text) = pending_input {
                        if input_text != session.view.search.query {
                            session.view.search.query = input_text;
                        }
                    }
                    let q = session.view.search.query.clone();
                    session.view.search.history.record(&q);
                    session.view.search.history.mark_recorded();
                    session.view.search.autocomplete.is_open = false;
                    session.view.search.history.close_popup();
                    session.view.search.mark_needs_search();
                    true
                } else {
                    false
                };
                if committed {
                    self.spawn_search(cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::AutocompleteNext => {
                if let Some(session) = self.active_session_mut() {
                    if session.view.search.autocomplete.is_open
                        && !session.view.search.autocomplete.suggestions.is_empty()
                    {
                        session.view.search.autocomplete.selected_index =
                            (session.view.search.autocomplete.selected_index + 1)
                                % session.view.search.autocomplete.suggestions.len();
                        cx.notify();
                        return true;
                    }
                }
                false
            }
            AppAction::AutocompletePrev => {
                if let Some(session) = self.active_session_mut() {
                    if session.view.search.autocomplete.is_open
                        && !session.view.search.autocomplete.suggestions.is_empty()
                    {
                        if session.view.search.autocomplete.selected_index == 0 {
                            session.view.search.autocomplete.selected_index =
                                session.view.search.autocomplete.suggestions.len() - 1;
                        } else {
                            session.view.search.autocomplete.selected_index -= 1;
                        }
                        cx.notify();
                        return true;
                    }
                }
                false
            }
            AppAction::AutocompleteConfirm => {
                let updated = if let Some(session) = self.active_session_mut() {
                    if session.view.search.autocomplete.is_open {
                        let idx = session.view.search.autocomplete.selected_index;
                        if let Some(item) = session
                            .view
                            .search
                            .autocomplete
                            .suggestions
                            .get(idx)
                            .cloned()
                        {
                            session.view.search.apply_autocomplete_suggestion(&item);
                            session.view.search.mark_needs_search();
                            Some(session.view.search.query.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(updated) = updated {
                    self.search_input.set_text(updated);
                    self.spawn_search(cx);
                    cx.notify();
                    return true;
                }
                false
            }
            AppAction::StartSource => {
                let started = if let Some(session) = self.active_session_mut() {
                    session.has_auto_started_source = true;
                    session.user_stopped_source = false;
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        session.session.start_source(&rt);
                    }
                    true
                } else {
                    false
                };
                if started {
                    self.ensure_session_pump(cx);
                    cx.notify();
                }
                started
            }
            AppAction::StopSource => {
                if let Some(session) = self.active_session_mut() {
                    session.user_stopped_source = true;
                    session.session.stop_source();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::RestartSource => {
                let restarted_sid = if let Some(session) = self.active_session_mut() {
                    session.has_auto_started_source = true;
                    session.user_stopped_source = false;
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        session.session.restart_source(&rt);
                    }
                    session.view.reset_stream_data();
                    session.view.search.mark_needs_search();
                    Some(session.session.id)
                } else {
                    None
                };
                if let Some(sid) = restarted_sid {
                    self.incremental_in_flight.remove(&sid);
                    self.spawn_search(cx);
                    self.ensure_session_pump(cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::OpenLocalFolder => {
                self.clear_context_menus();
                self.close_main_menu_and_restore(cx);
                self.overlays.close(OverlayLayer::ProjectPicker);
                self.search_focused = false;
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Open Folder".into()),
                });
                cx.spawn(async move |this, cx| match rx.await {
                    Ok(Ok(Some(paths))) => {
                        if let Some(folder) = paths.into_iter().next() {
                            let path_str =
                                uwu_core_workspace::clean_path(&folder.to_string_lossy());
                            let _ = std::env::set_current_dir(&folder);
                            let folder_name = uwu_core_workspace::extract_project_name(&path_str);
                            let ws = Workspace::new(
                                folder_name,
                                WorkspaceLocation::local(path_str),
                                SourceType::Process,
                            );
                            let _ = this.update(cx, |shell, cx| {
                                shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx);
                            });
                        }
                    }
                    Ok(Err(err)) => {
                        let msg = format!("Failed to open folder dialog: {err}");
                        let _ = this.update(cx, |shell, cx| {
                            shell.toasts.push(
                                uwu_icons::IconName::AlertTriangle,
                                crate::views::ToastTone::Error,
                                "Could not open folder picker",
                                msg,
                                None,
                                ToastDismiss::Custom(0),
                            );
                            cx.notify();
                        });
                    }
                    Ok(Ok(None)) | Err(_) => {}
                })
                .detach();
                cx.notify();
                true
            }
            AppAction::OpenLaunchModal => {
                self.clear_context_menus();
                self.close_main_menu_and_restore(cx);
                self.search_focused = false;
                let draft = self
                    .active_session()
                    .map(|s| s.session.source_config.clone())
                    .unwrap_or_default();
                self.launch_modal_inputs = LaunchModalInputs::from_config(&draft);
                self.launch_modal_draft = Some(draft);
                self.launch_modal_error = None;
                self.overlays.push(OverlayLayer::LaunchModal);
                cx.notify();
                true
            }
            AppAction::CloseLaunchModal => {
                let was_open = self.overlays.is_open(OverlayLayer::LaunchModal)
                    || self.launch_modal_draft.is_some();
                self.overlays.close(OverlayLayer::LaunchModal);
                self.launch_modal_draft = None;
                self.launch_modal_error = None;
                if was_open {
                    cx.notify();
                }
                was_open
            }
            AppAction::ApplyLaunchModal => {
                let Some(draft) = self.launch_modal_draft.clone() else {
                    self.overlays.close(OverlayLayer::LaunchModal);
                    return false;
                };
                if let Err(err) = validate_launch_draft(&draft) {
                    self.launch_modal_error = Some(err);
                    cx.notify();
                    return false;
                }
                if let Some(session) = self.active_session_mut() {
                    if let WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(ref mut d)) =
                        session.session.location
                    {
                        d.follow_container_logs = false;
                    }
                    let sid = session.session.id;
                    session.session.source_config = draft;
                    session.session.sync_location();
                    let ws = session.session.to_workspace();
                    session.has_auto_started_source = true;
                    session.user_stopped_source = false;
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        session.session.restart_source(&rt);
                    }
                    session.view.reset_stream_data();
                    session.view.search.mark_needs_search();
                    self.incremental_in_flight.remove(&sid);
                    self.workspace_store.add_or_update(ws);
                    self.spawn_search(cx);
                    self.ensure_session_pump(cx);
                } else {
                    let dir = if draft.working_dir.trim().is_empty() {
                        ".".to_string()
                    } else {
                        draft.working_dir.clone()
                    };
                    let mut ws = Workspace::new(
                        uwu_core_workspace::extract_project_name(&dir),
                        WorkspaceLocation::local(dir),
                        draft.source_type,
                    );
                    ws.command_str = draft.command_str.clone();
                    ws.file_path = draft.file_path.clone();
                    let mut gui_session =
                        GuiSession::from_workspace(&ws, draft.capacity, draft.display_limit);
                    gui_session.session.source_config = draft;
                    gui_session.session.sync_location();
                    gui_session.has_auto_started_source = true;
                    gui_session.user_stopped_source = false;
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        gui_session.session.spawn_load_environment(&rt);
                        gui_session.session.start_source(&rt);
                    }
                    let ws_synced = gui_session.session.to_workspace();
                    self.sessions.insert(0, gui_session);
                    self.active_session_index = 0;
                    self.workspace_store.add_or_update(ws_synced);
                    self.sync_search_input_from_active_session();
                    self.spawn_search(cx);
                    self.ensure_session_pump(cx);
                }
                self.launch_modal_draft = None;
                self.launch_modal_error = None;
                self.overlays.close(OverlayLayer::LaunchModal);
                cx.notify();
                true
            }
            AppAction::OpenRemoteServersModal => {
                self.clear_context_menus();
                self.close_main_menu_and_restore(cx);
                self.close_project_picker_internal();
                self.close_source_switcher_internal();
                self.search_focused = false;
                self.remote_placement = RemoteModalPlacement::TopCenter;
                self.close_remote_servers_internal();
                self.overlays.push(OverlayLayer::RemoteServersModal);
                cx.notify();
                true
            }
            AppAction::CloseRemoteServersModal => {
                let was_open = self.overlays.is_open(OverlayLayer::RemoteServersModal);
                self.close_remote_servers_internal();
                if was_open {
                    cx.notify();
                }
                was_open
            }
            AppAction::ToggleRemoteServersModal => {
                if self.overlays.is_open(OverlayLayer::RemoteServersModal) {
                    self.close_remote_servers_internal();
                } else {
                    self.clear_context_menus();
                    self.close_main_menu_and_restore(cx);
                    self.close_project_picker_internal();
                    self.close_source_switcher_internal();
                    self.search_focused = false;
                    self.remote_placement = RemoteModalPlacement::TopLeft;
                    self.close_remote_servers_internal();
                    self.overlays.push(OverlayLayer::RemoteServersModal);
                }
                cx.notify();
                true
            }
            AppAction::OpenAboutModal => {
                self.clear_context_menus();
                self.close_main_menu_and_restore(cx);
                self.search_focused = false;
                self.overlays.push(OverlayLayer::AboutModal);
                cx.notify();
                true
            }
            AppAction::CloseAboutModal => {
                let was_open = self.overlays.is_open(OverlayLayer::AboutModal);
                self.overlays.close(OverlayLayer::AboutModal);
                if was_open {
                    cx.notify();
                }
                was_open
            }
            AppAction::OpenColumnsModal => {
                if self.active_session().is_none() {
                    return false;
                }
                self.clear_context_menus();
                self.close_main_menu_and_restore(cx);
                self.search_focused = false;
                if let Some(session) = self.active_session_mut() {
                    session.view.shared.columns.open_modal();
                }
                self.columns_filter_input.clear();
                self.overlays.push(OverlayLayer::ColumnsModal);
                cx.notify();
                true
            }
            AppAction::CloseColumnsModal => {
                let was_open = self.overlays.is_open(OverlayLayer::ColumnsModal);
                if let Some(session) = self.active_session_mut() {
                    session.view.shared.columns.close_modal();
                }
                self.columns_filter_input.clear();
                self.overlays.close(OverlayLayer::ColumnsModal);
                if was_open {
                    cx.notify();
                }
                was_open
            }
            AppAction::ApplyColumnsModal => {
                if let Some(session) = self.active_session_mut() {
                    session.view.shared.columns.apply_modal();
                    let ws = session.session.to_workspace();
                    let viewer_key = session.viewer_key();
                    let viewer_prefs = session.to_viewer_prefs();
                    self.workspace_store.add_or_update(ws);
                    self.workspace_store
                        .upsert_viewer_prefs(viewer_key, viewer_prefs);
                }
                self.columns_filter_input.clear();
                self.overlays.close(OverlayLayer::ColumnsModal);
                cx.notify();
                true
            }
            AppAction::OpenKeymapModal => {
                self.clear_context_menus();
                self.close_main_menu_and_restore(cx);
                self.search_focused = false;
                self.keymap_modal_state = Some(KeymapModalState::new(&self.keymap));
                self.keymap_search_input.clear();
                self.keymap_customizer_context_input.clear();
                self.keymap_customizer_context_focused = false;
                self.overlays.push(OverlayLayer::KeymapModal);
                cx.notify();
                true
            }
            AppAction::CloseKeymapModal => {
                let was_open = self.overlays.is_open(OverlayLayer::KeymapModal)
                    || self.keymap_modal_state.is_some();
                self.overlays.close(OverlayLayer::KeymapModal);
                self.keymap_modal_state = None;
                self.keymap_search_input.clear();
                self.keymap_customizer_context_input.clear();
                self.keymap_customizer_context_focused = false;
                if was_open {
                    cx.notify();
                }
                was_open
            }
            AppAction::ApplyKeymapModal(new_keymap) => {
                self.keymap = *new_keymap;
                #[cfg(not(test))]
                {
                    let _ = uwu_core_keymap::save_user_keymap(&self.keymap, None);
                }
                self.overlays.close(OverlayLayer::KeymapModal);
                self.keymap_modal_state = None;
                self.keymap_search_input.clear();
                self.keymap_customizer_context_input.clear();
                self.keymap_customizer_context_focused = false;
                cx.notify();
                true
            }
            AppAction::ToggleMainMenu => {
                if self.overlays.is_open(OverlayLayer::MainMenu) {
                    self.close_main_menu_and_restore(cx);
                } else {
                    self.clear_context_menus();
                    self.close_project_picker_internal();
                    self.close_source_switcher_internal();
                    self.overlays.push(OverlayLayer::MainMenu);
                    cx.notify();
                }
                true
            }
            AppAction::CloseMainMenu => self.close_main_menu_and_restore(cx),
            AppAction::ToggleProjectPicker => {
                if self.overlays.is_open(OverlayLayer::ProjectPicker) {
                    self.close_project_picker_internal();
                } else {
                    self.clear_context_menus();
                    self.close_main_menu_and_restore(cx);
                    self.close_source_switcher_internal();
                    self.close_remote_servers_internal();
                    self.project_picker_input.clear();
                    self.project_picker_selected_index = 0;
                    self.overlays.push(OverlayLayer::ProjectPicker);
                }
                cx.notify();
                true
            }
            AppAction::CloseProjectPicker => {
                let was_open = self.overlays.is_open(OverlayLayer::ProjectPicker);
                self.close_project_picker_internal();
                if was_open {
                    cx.notify();
                }
                was_open
            }
            AppAction::ToggleSourceSwitcher => {
                if self.overlays.is_open(OverlayLayer::SourceSwitcher) {
                    self.close_source_switcher_internal();
                } else {
                    self.clear_context_menus();
                    self.close_main_menu_and_restore(cx);
                    self.close_project_picker_internal();
                    self.close_remote_servers_internal();
                    self.overlays.push(OverlayLayer::SourceSwitcher);
                    self.trigger_source_switcher_scan_if_docker(cx);
                }
                cx.notify();
                true
            }
            AppAction::CloseSourceSwitcher => {
                let was_open = self.overlays.is_open(OverlayLayer::SourceSwitcher);
                self.close_source_switcher_internal();
                if was_open {
                    cx.notify();
                }
                was_open
            }
            // Stage 3: Virtualized Log Table navigation, selection, clipboard, latch, highlights, tabs & reverse pagination
            AppAction::SelectLog(log) => {
                if let Some(session) = self.active_session_mut() {
                    session.set_selected_log(log.as_deref().cloned());
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::NavigateUp => {
                if let Some(session) = self.active_session_mut() {
                    session.navigate_row(true);
                    self.pending_reverse_pagination_check = true;
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::NavigateDown => {
                if let Some(session) = self.active_session_mut() {
                    session.navigate_row(false);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::PageUp => {
                if let Some(session) = self.active_session_mut() {
                    session.navigate_page(true);
                    self.pending_reverse_pagination_check = true;
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::PageDown => {
                if let Some(session) = self.active_session_mut() {
                    session.navigate_page(false);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ScrollToTop => {
                if let Some(session) = self.active_session_mut() {
                    session.scroll_to_top();
                    self.pending_reverse_pagination_check = true;
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ScrollToBottom => {
                if let Some(session) = self.active_session_mut() {
                    session.scroll_to_bottom();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ScrollTableLeft => {
                if self.active_session().is_some() {
                    self.apply_horizontal_scroll_delta(-120.0);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ScrollTableRight => {
                if self.active_session().is_some() {
                    self.apply_horizontal_scroll_delta(120.0);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ScrollTableLeftMost => {
                if self.active_session().is_some() {
                    self.apply_horizontal_scroll_delta(-999_999.0);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::CopySelectedLog => {
                let copied = self.copy_selected_log_to_clipboard(cx);
                if copied {
                    cx.notify();
                }
                copied
            }
            AppAction::SwitchTab(tab) => {
                let handled = self
                    .active_session_mut()
                    .is_some_and(|session| session.handle_action(&AppAction::SwitchTab(tab)));
                if handled {
                    if let Some(session) = self.active_session_mut() {
                        session.view.shared.columns.table_animations.reset();
                    }
                    self.cell_context_menu = None;
                    cx.notify();
                }
                handled
            }
            AppAction::ToggleStreamView => {
                let handled = self
                    .active_session_mut()
                    .is_some_and(|session| session.handle_action(&AppAction::ToggleStreamView));
                if handled {
                    if let Some(session) = self.active_session_mut() {
                        session.view.shared.columns.table_animations.reset();
                    }
                    self.cell_context_menu = None;
                    cx.notify();
                }
                handled
            }
            AppAction::ToggleRowHighlight(id) => {
                if let Some(session) = self.active_session_mut() {
                    session.toggle_row_highlight(id);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ToggleTermHighlight(term) => {
                if let Some(session) = self.active_session_mut() {
                    session.toggle_term_highlight(&term);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ClearAllHighlights => {
                if let Some(session) = self.active_session_mut() {
                    session.clear_all_highlights();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ToggleLatch => {
                let needs_search = if let Some(session) = self.active_session_mut() {
                    session.toggle_active_latch();
                    Some(session.view.search.needs_search)
                } else {
                    None
                };
                if let Some(trigger) = needs_search {
                    if trigger {
                        self.spawn_search(cx);
                    }
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::Unlatch => {
                if let Some(session) = self.active_session_mut() {
                    session.unlatch_active();
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::Latch => {
                let needs_search = if let Some(session) = self.active_session_mut() {
                    session.latch_active();
                    Some(session.view.search.needs_search)
                } else {
                    None
                };
                if let Some(trigger) = needs_search {
                    if trigger {
                        self.spawn_search(cx);
                    }
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::RefreshUnfilteredSnapshot => self.spawn_refresh_unfiltered_snapshot(cx),
            AppAction::OpenUnfilteredStream(target_id) => {
                let handled = self.active_session_mut().is_some_and(|session| {
                    session.handle_action(&AppAction::OpenUnfilteredStream(target_id))
                });
                if handled {
                    self.cell_context_menu = None;
                    cx.notify();
                }
                handled
            }
            AppAction::ViewRawContext => {
                let handled = self
                    .active_session_mut()
                    .is_some_and(|session| session.handle_action(&AppAction::ViewRawContext));
                if handled {
                    self.cell_context_menu = None;
                    cx.notify();
                }
                handled
            }
            AppAction::CloseUnfilteredStream => {
                if let Some(session) = self.active_session_mut() {
                    session.close_unfiltered_stream();
                    self.cell_context_menu = None;
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::FocusInMainAndClearFilter => {
                let handled = if let Some(session) = self.active_session_mut() {
                    session.focus_in_main_and_clear_filter();
                    session.view.search.mark_needs_search();
                    true
                } else {
                    false
                };
                if handled {
                    self.cell_context_menu = None;
                    self.search_input.clear();
                    self.spawn_search(cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::LoadOlderLogs(page_size) => {
                let Some(is_unfiltered) = self
                    .active_session()
                    .map(|s| s.view.active_tab == ActiveTab::Unfiltered)
                else {
                    return false;
                };
                self.spawn_reverse_pagination(is_unfiltered, page_size, cx)
            }
            // Stage 4: Session switching, container log sessions, multi-window & workspace loading
            AppAction::SwitchSession(idx) => {
                if idx >= self.sessions.len() {
                    return false;
                }
                self.close_project_picker_internal();
                self.switch_active_session(idx, cx)
            }
            AppAction::CloseSession(idx) => {
                if idx >= self.sessions.len() {
                    return false;
                }
                if self.overlays.is_open(OverlayLayer::ProjectPicker) {
                    if let Some(target_loc) =
                        self.sessions.get(idx).map(|s| s.session.location.clone())
                    {
                        if matches!(
                            target_loc,
                            WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(_))
                        ) {
                            let indices: Vec<usize> = self
                                .sessions
                                .iter()
                                .enumerate()
                                .filter(|(_, s)| {
                                    s.session.location.is_same_docker_project(&target_loc)
                                        || s.session.location.is_same(&target_loc)
                                })
                                .map(|(i, _)| i)
                                .rev()
                                .collect();
                            for i in indices {
                                let _ = self.close_session_at(i);
                            }
                            self.clamp_project_picker_selection();
                            cx.notify();
                            return true;
                        }
                    }
                }
                let closed = self.close_session_at(idx);
                if closed {
                    self.clamp_project_picker_selection();
                    cx.notify();
                }
                closed
            }
            AppAction::CycleSession(forward) => {
                let n = self.sessions.len();
                if n == 0 {
                    return false;
                }
                let next_idx = if forward {
                    (self.active_session_index + 1) % n
                } else {
                    (self.active_session_index + n - 1) % n
                };
                self.switch_active_session(next_idx, cx)
            }
            AppAction::OpenContainerLogSession(ws) => {
                let target_container = ws.location.display_name().to_string();
                let existing_pos = self.sessions.iter().position(|s| {
                    let same_docker = match &s.session.location {
                        WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(d)) => {
                            d.container_name.eq_ignore_ascii_case(&target_container)
                        }
                        _ => false,
                    };
                    same_docker || s.session.location.is_same(&ws.location)
                });
                if let Some(pos) = existing_pos {
                    self.switch_active_session(pos, cx);
                } else {
                    let mut gui_session = GuiSession::from_workspace(
                        &ws,
                        DEFAULT_WORKSPACE_CAPACITY,
                        DEFAULT_WORKSPACE_DISPLAY_LIMIT,
                    );
                    if let Some(prefs) = self
                        .workspace_store
                        .get_viewer_prefs(&gui_session.viewer_key())
                    {
                        gui_session.apply_viewer_prefs(prefs);
                    }
                    self.sessions.push(gui_session);
                    let new_idx = self.sessions.len().saturating_sub(1);
                    self.switch_active_session(new_idx, cx);
                }
                if let Some(session) = self.active_session_mut() {
                    if session.session.is_following_container_logs()
                        && !session.session.is_source_running
                        && !session.user_stopped_source
                    {
                        session.has_auto_started_source = true;
                        if let Ok(rt) = tokio::runtime::Handle::try_current() {
                            session.session.start_source(&rt);
                        }
                    }
                }
                self.ensure_session_pump(cx);
                self.close_source_switcher_internal();
                cx.notify();
                true
            }
            AppAction::OpenWorkspaceInNewWindow(ws) => {
                let ws_owned = *ws;
                self.workspace_store.add_or_update(ws_owned.clone());
                self.open_workspace_window_async(ws_owned.clone(), cx);
                if let Some(pos) = self.sessions.iter().position(|s| {
                    s.session.id == ws_owned.id || s.session.location.is_same(&ws_owned.location)
                }) {
                    let _ = self.close_session_at(pos);
                }
                self.close_project_picker_internal();
                cx.notify();
                true
            }
            AppAction::OpenSessionInNewWindow(idx) => {
                let Some(ws) = self.sessions.get(idx).map(|s| s.session.to_workspace()) else {
                    return false;
                };
                self.dispatch_action(AppAction::OpenWorkspaceInNewWindow(Box::new(ws)), cx)
            }
            AppAction::LoadWorkspace(ws) => {
                if self.sessions.is_empty() {
                    return self.dispatch_action(AppAction::OpenWorkspace(ws), cx);
                }
                let sid_to_clear = self.active_session().map(|s| s.session.id);
                if let Some(sid) = sid_to_clear {
                    self.incremental_in_flight.remove(&sid);
                }
                if let Some(session) = self.active_session_mut() {
                    session.session.stop_source();
                    session.session.apply_workspace(&ws);
                }
                let prefs_opt = self
                    .workspace_store
                    .get_viewer_prefs(&ws.viewer_key())
                    .cloned();
                if let Some(session) = self.active_session_mut() {
                    session.has_auto_started_source = false;
                    session.user_stopped_source = false;
                    session.view.main_tab_mut().stream.latch();
                    session.view.search.clear();
                    session.view.search.last_query.clear();
                    if let Some(prefs) = prefs_opt {
                        session.apply_viewer_prefs(&prefs);
                    }
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        session.session.spawn_load_environment(&rt);
                    }
                }
                self.workspace_store.add_or_update(*ws);
                self.sync_search_input_from_active_session();
                self.ensure_session_pump(cx);
                cx.notify();
                true
            }
        }
    }

    fn drain_queued_events(&self, max_count: usize) -> Vec<AppEvent> {
        let mut batch = Vec::new();
        let mut rx = match self.event_rx.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        while batch.len() < max_count {
            match rx.try_recv() {
                Ok(event) => batch.push(event),
                Err(
                    tokio_mpsc::error::TryRecvError::Empty
                    | tokio_mpsc::error::TryRecvError::Disconnected,
                ) => break,
            }
        }
        batch
    }

    fn reduce_single_event(&mut self, event: AppEvent) {
        match &event {
            AppEvent::IncrementalLogsReady {
                session_id,
                total_processed,
                ..
            } => {
                let sid = *session_id;
                self.incremental_in_flight.remove(&sid);
                if let Some(session) = self.sessions.iter().find(|s| s.session.id == sid) {
                    let last_processed = session.view.main_tab().last_processed_count();
                    if last_processed > 0 && *total_processed <= last_processed {
                        return;
                    }
                }
            }
            AppEvent::SearchResultsReady { session_id, .. } => {
                self.incremental_in_flight.remove(session_id);
            }
            AppEvent::SearchCountUpdated { .. }
            | AppEvent::IncrementalUnfilteredReady { .. }
            | AppEvent::ReversePaginationReady { .. } => {}
        }
        reduce_sessions(&mut self.sessions, event);
    }

    fn reduce_event_batch(&mut self, first_event: AppEvent, cx: &mut Context<Self>) {
        self.reduce_single_event(first_event);
        let remaining = self.drain_queued_events(MAX_EVENTS_PER_DRAIN.saturating_sub(1));
        for event in remaining {
            self.reduce_single_event(event);
        }
        cx.notify();
    }

    /// Drains queued background [`AppEvent`]s without blocking and reduces them into `self.sessions`.
    pub fn drain_events(&mut self, cx: &mut Context<Self>) -> usize {
        let batch = self.drain_queued_events(MAX_EVENTS_PER_DRAIN);
        let drained = batch.len();
        for event in batch {
            self.reduce_single_event(event);
        }
        if drained > 0 {
            cx.notify();
        }
        drained
    }

    fn active_text_input(&self) -> Option<ActiveTextInput> {
        match self.overlays.top() {
            Some(OverlayLayer::ProjectPicker) => Some(ActiveTextInput::ProjectPicker),
            Some(OverlayLayer::LaunchModal) => self
                .launch_modal_draft
                .as_ref()
                .map(|_| ActiveTextInput::LaunchModal(self.launch_modal_inputs.focused_field)),
            Some(OverlayLayer::ColumnsModal) => Some(ActiveTextInput::ColumnsFilter),
            Some(OverlayLayer::KeymapModal) => {
                let state = self.keymap_modal_state.as_ref()?;
                if state.search_recording {
                    None
                } else if let Some(ref cust) = state.customizer {
                    if !cust.is_recording_keystroke && self.keymap_customizer_context_focused {
                        Some(ActiveTextInput::KeymapCustomizerContext)
                    } else {
                        None
                    }
                } else {
                    Some(ActiveTextInput::KeymapSearch)
                }
            }
            Some(OverlayLayer::RemoteServersModal) => match &self.remote_modal_state.subview {
                RemoteSubView::List => Some(ActiveTextInput::RemoteListSearch),
                RemoteSubView::SshPicker(ssh_state) => match ssh_state.stage {
                    SshPickerStage::Input => Some(ActiveTextInput::RemoteSshHost),
                    SshPickerStage::HostKeyVerification { .. } => {
                        Some(ActiveTextInput::RemoteSshHostKey)
                    }
                    SshPickerStage::PasswordPrompt { .. } => {
                        Some(ActiveTextInput::RemoteSshPassword)
                    }
                    SshPickerStage::Connecting { .. } => None,
                },
                RemoteSubView::FolderPicker(_) => Some(ActiveTextInput::RemoteFolderPath),
                RemoteSubView::ServerOptions(_) => {
                    if self.remote_nickname_editing {
                        Some(ActiveTextInput::RemoteNickname)
                    } else {
                        None
                    }
                }
                RemoteSubView::WslPicker | RemoteSubView::DevContainerPicker(_) => None,
            },
            Some(
                OverlayLayer::MainMenu
                | OverlayLayer::ThemeSubmenu
                | OverlayLayer::AboutModal
                | OverlayLayer::SourceSwitcher,
            ) => None,
            None => {
                if self.search_focused && self.active_session().is_some() {
                    Some(ActiveTextInput::SearchBar)
                } else {
                    None
                }
            }
        }
    }

    fn text_input_ref(&self, target: ActiveTextInput) -> &TextInputState {
        match target {
            ActiveTextInput::ProjectPicker => &self.project_picker_input,
            ActiveTextInput::LaunchModal(field) => self.launch_modal_inputs.field(field),
            ActiveTextInput::ColumnsFilter => &self.columns_filter_input,
            ActiveTextInput::KeymapSearch => &self.keymap_search_input,
            ActiveTextInput::KeymapCustomizerContext => &self.keymap_customizer_context_input,
            ActiveTextInput::RemoteListSearch => &self.remote_list_search_input,
            ActiveTextInput::RemoteSshHost => &self.remote_ssh_host_input,
            ActiveTextInput::RemoteSshHostKey => &self.remote_ssh_hostkey_input,
            ActiveTextInput::RemoteSshPassword => &self.remote_ssh_password_input,
            ActiveTextInput::RemoteFolderPath => &self.remote_folder_path_input,
            ActiveTextInput::RemoteNickname => &self.remote_nickname_input,
            ActiveTextInput::SearchBar => &self.search_input,
        }
    }

    fn text_input_mut(&mut self, target: ActiveTextInput) -> &mut TextInputState {
        match target {
            ActiveTextInput::ProjectPicker => &mut self.project_picker_input,
            ActiveTextInput::LaunchModal(field) => self.launch_modal_inputs.field_mut(field),
            ActiveTextInput::ColumnsFilter => &mut self.columns_filter_input,
            ActiveTextInput::KeymapSearch => &mut self.keymap_search_input,
            ActiveTextInput::KeymapCustomizerContext => &mut self.keymap_customizer_context_input,
            ActiveTextInput::RemoteListSearch => &mut self.remote_list_search_input,
            ActiveTextInput::RemoteSshHost => &mut self.remote_ssh_host_input,
            ActiveTextInput::RemoteSshHostKey => &mut self.remote_ssh_hostkey_input,
            ActiveTextInput::RemoteSshPassword => &mut self.remote_ssh_password_input,
            ActiveTextInput::RemoteFolderPath => &mut self.remote_folder_path_input,
            ActiveTextInput::RemoteNickname => &mut self.remote_nickname_input,
            ActiveTextInput::SearchBar => &mut self.search_input,
        }
    }

    fn text_input_bounds(&self, target: ActiveTextInput) -> Option<Bounds<Pixels>> {
        match target {
            ActiveTextInput::ProjectPicker => self.project_picker_input_bounds.get(),
            ActiveTextInput::LaunchModal(_) => self.launch_modal_input_bounds.get(),
            ActiveTextInput::ColumnsFilter => self.columns_filter_input_bounds.get(),
            ActiveTextInput::KeymapSearch => self.keymap_search_input_bounds.get(),
            ActiveTextInput::KeymapCustomizerContext => self.keymap_customizer_context_bounds.get(),
            ActiveTextInput::RemoteListSearch
            | ActiveTextInput::RemoteSshHost
            | ActiveTextInput::RemoteSshHostKey
            | ActiveTextInput::RemoteSshPassword
            | ActiveTextInput::RemoteFolderPath
            | ActiveTextInput::RemoteNickname => self.remote_active_input_bounds.get(),
            ActiveTextInput::SearchBar => self.search_input_bounds.get(),
        }
    }

    fn sync_after_text_input_edit(&mut self, target: ActiveTextInput, cx: &mut Context<Self>) {
        match target {
            ActiveTextInput::ProjectPicker => {
                self.project_picker_selected_index = 0;
            }
            ActiveTextInput::LaunchModal(field) => {
                let text = self.launch_modal_inputs.field(field).text().to_string();
                if let Some(ref mut draft) = self.launch_modal_draft {
                    match field {
                        LaunchModalField::Command => draft.command_str = text,
                        LaunchModalField::FilePath => draft.file_path = text,
                        LaunchModalField::WorkingDir => draft.working_dir = text,
                        LaunchModalField::Capacity => {
                            draft.capacity = text.trim().parse::<usize>().unwrap_or(0);
                        }
                        LaunchModalField::DisplayLimit => {
                            draft.display_limit = text.trim().parse::<usize>().unwrap_or(0);
                        }
                    }
                    self.launch_modal_error = validate_launch_draft(draft).err();
                }
            }
            ActiveTextInput::ColumnsFilter => {
                let query = self.columns_filter_input.text().to_string();
                if let Some(draft) = self
                    .active_session_mut()
                    .and_then(|s| s.view.shared.columns.draft.as_mut())
                {
                    draft.filter_query = query;
                }
            }
            ActiveTextInput::KeymapSearch => {
                let query = self.keymap_search_input.text().to_string();
                if let Some(ref mut state) = self.keymap_modal_state {
                    state.search_query = query;
                }
            }
            ActiveTextInput::KeymapCustomizerContext => {
                let text = self.keymap_customizer_context_input.text().to_string();
                if let Some(cust) = self
                    .keymap_modal_state
                    .as_mut()
                    .and_then(|s| s.customizer.as_mut())
                {
                    cust.context_text = text;
                }
            }
            ActiveTextInput::RemoteListSearch => {
                self.remote_modal_state.search_query =
                    self.remote_list_search_input.text().to_string();
                self.remote_modal_state.selected_index = 0;
            }
            ActiveTextInput::RemoteSshHost => {
                let text = self.remote_ssh_host_input.text().to_string();
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
                    ssh_state.input_query = text;
                    ssh_state.selected_index = 0;
                    ssh_state.error_message = None;
                }
            }
            ActiveTextInput::RemoteSshHostKey => {
                let text = self.remote_ssh_hostkey_input.text().to_string();
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
                    ssh_state.error_message = None;
                    if let SshPickerStage::HostKeyVerification {
                        ref mut user_input, ..
                    } = ssh_state.stage
                    {
                        *user_input = text;
                    }
                }
            }
            ActiveTextInput::RemoteSshPassword => {
                let text = self.remote_ssh_password_input.text().to_string();
                if let RemoteSubView::SshPicker(ref mut ssh_state) = self.remote_modal_state.subview
                {
                    if let SshPickerStage::PasswordPrompt {
                        ref mut password_input,
                        ..
                    } = ssh_state.stage
                    {
                        *password_input = text;
                    }
                }
            }
            ActiveTextInput::RemoteFolderPath => {
                let query = self.remote_folder_path_input.text().to_string();
                let mut load_request: Option<(ServerConnection, String)> = None;
                if let RemoteSubView::FolderPicker(ref mut fp) = self.remote_modal_state.subview {
                    fp.path_query = query.clone();
                    fp.selected_index = 0;
                    let (dir, _) = get_dir_and_suffix(&query);
                    if dir != fp.current_dir {
                        fp.current_dir = dir.clone();
                        fp.entries.clear();
                        load_request = Some((fp.server.clone(), dir));
                    }
                }
                if let Some((server, dir)) = load_request {
                    self.trigger_folder_dir_load(server, dir, cx);
                }
            }
            ActiveTextInput::RemoteNickname => {}
            ActiveTextInput::SearchBar => {
                self.sync_active_session_from_search_input(cx);
            }
        }
    }

    fn handle_text_input_editing_key(
        &mut self,
        target: ActiveTextInput,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ks = &event.keystroke;
        let shift = ks.modifiers.shift;
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;
        let mut text_modified = false;
        let mut cursor_moved = false;
        let mut handled = false;

        if ctrl_or_cmd && !ks.modifiers.alt {
            if ks.key.eq_ignore_ascii_case("a") {
                self.text_input_mut(target).select_all();
                cursor_moved = true;
                handled = true;
            } else if ks.key.eq_ignore_ascii_case("c") {
                if let Some(selected) = self.text_input_ref(target).selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                }
                handled = true;
            } else if ks.key.eq_ignore_ascii_case("x") {
                if let Some(selected) = self
                    .text_input_ref(target)
                    .selected_text()
                    .map(str::to_string)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    self.text_input_mut(target).delete();
                    text_modified = true;
                }
                handled = true;
            } else if ks.key.eq_ignore_ascii_case("v") {
                if let Some(raw) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let sanitized = sanitize_single_line_text(&raw);
                    if !sanitized.is_empty() {
                        self.text_input_mut(target).insert_str(&sanitized);
                        text_modified = true;
                    }
                }
                handled = true;
            }
        } else if !ctrl_or_cmd && !ks.modifiers.alt {
            match ks.key.as_str() {
                "backspace" => {
                    self.text_input_mut(target).backspace();
                    text_modified = true;
                    handled = true;
                }
                "delete" => {
                    self.text_input_mut(target).delete();
                    text_modified = true;
                    handled = true;
                }
                "left" => {
                    self.text_input_mut(target).move_left(shift);
                    cursor_moved = true;
                    handled = true;
                }
                "right" => {
                    self.text_input_mut(target).move_right(shift);
                    cursor_moved = true;
                    handled = true;
                }
                "home" => {
                    self.text_input_mut(target).move_home(shift);
                    cursor_moved = true;
                    handled = true;
                }
                "end" => {
                    self.text_input_mut(target).move_end(shift);
                    cursor_moved = true;
                    handled = true;
                }
                _ => {}
            }
        }

        if text_modified {
            self.sync_after_text_input_edit(target, cx);
            window.notify_text_input_changed(&self.focus_handle);
            cx.notify();
            cx.stop_propagation();
            true
        } else if cursor_moved {
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
            cx.stop_propagation();
            true
        } else if handled {
            cx.stop_propagation();
            true
        } else {
            false
        }
    }

    fn apply_zoom_delta(&mut self, delta: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom_factor = (self.zoom_factor + delta).clamp(0.6, 2.5);
        window.set_rem_size(px(16.0 * self.zoom_factor * cx.text_scale_factor()));
        cx.notify();
    }

    fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom_factor = 1.0;
        window.set_rem_size(px(16.0 * cx.text_scale_factor()));
        cx.notify();
    }

    fn is_blocking_modal_open(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(
                OverlayLayer::LaunchModal
                    | OverlayLayer::ColumnsModal
                    | OverlayLayer::KeymapModal
                    | OverlayLayer::AboutModal
                    | OverlayLayer::RemoteServersModal
            )
        )
    }

    fn is_project_picker_text_active(&self) -> bool {
        self.overlays.top() == Some(OverlayLayer::ProjectPicker)
    }

    fn handle_keymap_modal_recording_or_customizer_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.overlays.top() != Some(OverlayLayer::KeymapModal) {
            return false;
        }
        let is_active = self
            .keymap_modal_state
            .as_ref()
            .is_some_and(|s| s.customizer.is_some() || s.search_recording);
        if !is_active {
            return false;
        }

        let ks = &event.keystroke;
        let no_mods = !ks.modifiers.control
            && !ks.modifiers.alt
            && !ks.modifiers.shift
            && !ks.modifiers.platform;

        // 1. Search bar keystroke recording mode
        if self
            .keymap_modal_state
            .as_ref()
            .is_some_and(|s| s.search_recording)
        {
            if no_mods && (ks.key == "escape" || ks.key == "enter") {
                if let Some(ref mut state) = self.keymap_modal_state {
                    state.search_recording = false;
                }
                cx.notify();
                cx.stop_propagation();
                return true;
            }
            if let Some(recorded) = Keystroke::from_gpui_keystroke(ks) {
                let formatted = format_keystroke_zed(&recorded);
                if let Some(ref mut state) = self.keymap_modal_state {
                    state.search_query = formatted.clone();
                    state.search_recording = false;
                }
                self.keymap_search_input.set_text(formatted);
                cx.notify();
            }
            cx.stop_propagation();
            return true;
        }

        // 2. Key Customizer popup open
        let is_recording = self
            .keymap_modal_state
            .as_ref()
            .and_then(|s| s.customizer.as_ref())
            .is_some_and(|c| c.is_recording_keystroke);

        if is_recording {
            if no_mods && ks.key == "escape" {
                if let Some(cust) = self
                    .keymap_modal_state
                    .as_mut()
                    .and_then(|s| s.customizer.as_mut())
                {
                    cust.is_recording_keystroke = false;
                }
                cx.notify();
                cx.stop_propagation();
                return true;
            }
            if let Some(recorded) = Keystroke::from_gpui_keystroke(ks) {
                if let Some(cust) = self
                    .keymap_modal_state
                    .as_mut()
                    .and_then(|s| s.customizer.as_mut())
                {
                    cust.pending_keystroke = Some(recorded);
                    cust.is_recording_keystroke = false;
                }
                cx.notify();
            }
            cx.stop_propagation();
            return true;
        }

        // Customizer open, not recording: Escape closes ONLY customizer (parent KeymapModal stays open)
        if no_mods && ks.key == "escape" {
            if let Some(ref mut state) = self.keymap_modal_state {
                state.close_customizer();
            }
            self.keymap_customizer_context_focused = false;
            cx.notify();
            cx.stop_propagation();
            return true;
        }

        if no_mods && ks.key == "enter" {
            if self.keymap_customizer_context_focused {
                let mut saved = false;
                if let Some(ref mut state) = self.keymap_modal_state {
                    if let Some(cust) = state.customizer.clone() {
                        if apply_customizer_binding(&mut state.draft, &cust).is_ok() {
                            state.close_customizer();
                            saved = true;
                        }
                    }
                }
                if saved {
                    self.keymap_customizer_context_focused = false;
                }
            } else if let Some(cust) = self
                .keymap_modal_state
                .as_mut()
                .and_then(|s| s.customizer.as_mut())
            {
                cust.is_recording_keystroke = true;
            }
            cx.notify();
            cx.stop_propagation();
            return true;
        }

        if self.keymap_customizer_context_focused {
            if self.handle_text_input_editing_key(
                ActiveTextInput::KeymapCustomizerContext,
                event,
                window,
                cx,
            ) {
                return true;
            }
            let has_shortcut_mod =
                ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform;
            if has_shortcut_mod {
                cx.stop_propagation();
            }
            // Allow printable keys to flow to EntityInputHandler without firing global keybindings
            return true;
        }

        cx.stop_propagation();
        true
    }

    fn handle_project_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_project_picker_text_active() {
            return false;
        }
        let ks = &event.keystroke;
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;

        if !ctrl_or_cmd && !ks.modifiers.alt {
            if ks.key == "up" {
                let picker_sessions = self.build_project_picker_sessions();
                let (open_list, recent_list) = filter_project_picker_entries(
                    &picker_sessions,
                    &self.workspace_store,
                    self.project_picker_input.text(),
                );
                let total = open_list.len() + recent_list.len();
                if total > 0 {
                    self.project_picker_selected_index = if self.project_picker_selected_index == 0
                    {
                        total - 1
                    } else {
                        self.project_picker_selected_index - 1
                    };
                    cx.notify();
                }
                cx.stop_propagation();
                return true;
            } else if ks.key == "down" {
                let picker_sessions = self.build_project_picker_sessions();
                let (open_list, recent_list) = filter_project_picker_entries(
                    &picker_sessions,
                    &self.workspace_store,
                    self.project_picker_input.text(),
                );
                let total = open_list.len() + recent_list.len();
                if total > 0 {
                    self.project_picker_selected_index =
                        (self.project_picker_selected_index + 1) % total;
                    cx.notify();
                }
                cx.stop_propagation();
                return true;
            } else if ks.key == "enter" {
                let picker_sessions = self.build_project_picker_sessions();
                let (open_list, recent_list) = filter_project_picker_entries(
                    &picker_sessions,
                    &self.workspace_store,
                    self.project_picker_input.text(),
                );
                let idx = self.project_picker_selected_index;
                if let Some(open_item) = open_list.get(idx) {
                    let _ =
                        self.dispatch_action(AppAction::SwitchSession(open_item.session_index), cx);
                } else if let Some(recent_ws) = recent_list.get(idx.saturating_sub(open_list.len()))
                {
                    let _ = self
                        .dispatch_action(AppAction::OpenWorkspace(Box::new(recent_ws.clone())), cx);
                }
                cx.stop_propagation();
                return true;
            }
        }

        self.handle_text_input_editing_key(ActiveTextInput::ProjectPicker, event, window, cx)
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Holdout H5.1: KeymapModal search-recording / KeyCustomizerPopup captures keys exclusively.
        if self.handle_keymap_modal_recording_or_customizer_key_down(event, window, cx) {
            return;
        }

        let active_ctx = self.active_context();

        // Holdout H5.2: Blocking Modal Focus Trap — prevent background table/search/workspace shortcuts from leaking.
        if self.is_blocking_modal_open() {
            if let Some(key_action) = self
                .keymap
                .resolve_gpui_keystroke(&event.keystroke, &active_ctx)
            {
                match key_action {
                    KeyAction::Dismiss | KeyAction::Back => {
                        if self.dispatch_action(AppAction::DismissTopLayer, cx) {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    KeyAction::Quit => {
                        let _ = self.dispatch_action(AppAction::QuitApp, cx);
                        cx.stop_propagation();
                        return;
                    }
                    KeyAction::ZoomIn => {
                        self.apply_zoom_delta(0.1, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    KeyAction::ZoomOut => {
                        self.apply_zoom_delta(-0.1, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    KeyAction::ResetZoom => {
                        self.reset_zoom(window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    KeyAction::ConfirmSelection => match self.overlays.top() {
                        Some(OverlayLayer::LaunchModal) => {
                            let _ = self.dispatch_action(AppAction::ApplyLaunchModal, cx);
                            cx.stop_propagation();
                            return;
                        }
                        Some(OverlayLayer::ColumnsModal) => {
                            let _ = self.dispatch_action(AppAction::ApplyColumnsModal, cx);
                            cx.stop_propagation();
                            return;
                        }
                        Some(OverlayLayer::AboutModal) => {
                            let _ = self.dispatch_action(AppAction::CloseAboutModal, cx);
                            cx.stop_propagation();
                            return;
                        }
                        Some(OverlayLayer::KeymapModal) => {
                            if let Some(draft) = self
                                .keymap_modal_state
                                .as_ref()
                                .filter(|s| s.customizer.is_none())
                                .map(|s| s.draft.clone())
                            {
                                let _ = self.dispatch_action(
                                    AppAction::ApplyKeymapModal(Box::new(draft)),
                                    cx,
                                );
                            }
                            cx.stop_propagation();
                            return;
                        }
                        Some(
                            OverlayLayer::RemoteServersModal
                            | OverlayLayer::MainMenu
                            | OverlayLayer::ThemeSubmenu
                            | OverlayLayer::ProjectPicker
                            | OverlayLayer::SourceSwitcher,
                        )
                        | None => {}
                    },
                    // Explicitly block all background Table / Search / Workspace actions while modal is open.
                    KeyAction::ToggleProjectPicker
                    | KeyAction::PreviousSession
                    | KeyAction::NextSession
                    | KeyAction::ToggleRemoteServers
                    | KeyAction::OpenLaunchModal
                    | KeyAction::OpenColumnsModal
                    | KeyAction::OpenKeymapModal
                    | KeyAction::RestartSource
                    | KeyAction::ToggleLatch
                    | KeyAction::ToggleStreamView
                    | KeyAction::SelectMainView
                    | KeyAction::SelectRawView
                    | KeyAction::ViewRawContext
                    | KeyAction::FocusFilter
                    | KeyAction::ToggleSearchHistory
                    | KeyAction::CommitSearch
                    | KeyAction::ClearSearch
                    | KeyAction::SelectNext
                    | KeyAction::SelectPrev
                    | KeyAction::ScrollLeft
                    | KeyAction::ScrollRight
                    | KeyAction::ScrollToLeft
                    | KeyAction::PageUp
                    | KeyAction::PageDown
                    | KeyAction::ScrollToTop
                    | KeyAction::ScrollToBottom
                    | KeyAction::CopySelection
                    | KeyAction::TabComplete
                    | KeyAction::Unbind => {}
                }
            }

            // Tab cycles focusable inputs inside LaunchModal
            if self.overlays.top() == Some(OverlayLayer::LaunchModal)
                && event.keystroke.key == "tab"
                && !event.keystroke.modifiers.control
                && !event.keystroke.modifiers.alt
                && !event.keystroke.modifiers.platform
            {
                if let Some(ref draft) = self.launch_modal_draft {
                    let order = LaunchModalField::ordered_for(draft.source_type);
                    let cur_idx = order
                        .iter()
                        .position(|f| *f == self.launch_modal_inputs.focused_field)
                        .unwrap_or(0);
                    let next_idx = if event.keystroke.modifiers.shift {
                        if cur_idx == 0 {
                            order.len() - 1
                        } else {
                            cur_idx - 1
                        }
                    } else {
                        (cur_idx + 1) % order.len()
                    };
                    self.launch_modal_inputs.focused_field = order[next_idx];
                    cx.notify();
                }
                cx.stop_propagation();
                return;
            }

            // RemoteServersModal subview navigation (Up/Down/Tab/Enter)
            if self.handle_remote_modal_key_down(event, cx) {
                return;
            }

            // Route editing/clipboard keys to active modal text input; printable keys fall through to EntityInputHandler.
            if let Some(target) = self.active_text_input() {
                if self.handle_text_input_editing_key(target, event, window, cx) {
                    return;
                }
                let has_shortcut_mod = event.keystroke.modifiers.control
                    || event.keystroke.modifiers.alt
                    || event.keystroke.modifiers.platform;
                if has_shortcut_mod {
                    cx.stop_propagation();
                }
                return;
            }

            cx.stop_propagation();
            return;
        }

        if let Some(key_action) = self
            .keymap
            .resolve_gpui_keystroke(&event.keystroke, &active_ctx)
        {
            match key_action {
                KeyAction::ZoomIn => {
                    self.apply_zoom_delta(0.1, window, cx);
                    cx.stop_propagation();
                    return;
                }
                KeyAction::ZoomOut => {
                    self.apply_zoom_delta(-0.1, window, cx);
                    cx.stop_propagation();
                    return;
                }
                KeyAction::ResetZoom => {
                    self.reset_zoom(window, cx);
                    cx.stop_propagation();
                    return;
                }
                other => {
                    if let Some(app_action) = key_action_to_app_action(other, &active_ctx) {
                        if self.dispatch_action(app_action, cx) {
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
            }
        }

        if self.handle_project_picker_key_down(event, window, cx) {
            return;
        }

        // Direct pure-GPUI navigation & clipboard shortcuts when search input is focused and no overlay captures focus.
        // Printable character keystrokes propagate to the registered ElementInputHandler so native OS IME
        // (Vietnamese/CJK composition) and GPUI text input handle them without duplication.
        if self.active_text_input() == Some(ActiveTextInput::SearchBar) {
            let _ =
                self.handle_text_input_editing_key(ActiveTextInput::SearchBar, event, window, cx);
        }
    }
}

impl EntityInputHandler for GpuiShellRoot {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        let input = self.text_input_ref(target);
        let range = input.range_from_utf16(&range_utf16);
        adjusted_range.replace(input.range_to_utf16(&range));
        input.text().get(range).map(str::to_string)
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let target = match self.active_text_input() {
            Some(t) => t,
            None if ignore_disabled_input => ActiveTextInput::SearchBar,
            None => return None,
        };
        let input = self.text_input_ref(target);
        let (utf8_range, reversed) = input.selection_range_utf8();
        Some(UTF16Selection {
            range: input.range_to_utf16(&utf8_range),
            reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        let input = self.text_input_mut(target);
        let range = input.range_from_utf16(&range_utf16);
        input.set_selection_utf8(range);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        let input = self.text_input_ref(target);
        Some(input.text().encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        let input = self.text_input_ref(target);
        input
            .marked_range()
            .as_ref()
            .map(|range| input.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        self.text_input_mut(target).unmark_text();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.active_text_input() else {
            return;
        };
        let sanitized = sanitize_single_line_text(text);
        let utf8_range = range_utf16
            .as_ref()
            .map(|r| self.text_input_ref(target).range_from_utf16(r));
        self.text_input_mut(target)
            .replace_range_utf8(utf8_range, &sanitized);
        self.sync_after_text_input_edit(target, cx);
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.active_text_input() else {
            return;
        };
        let sanitized = sanitize_single_line_text(new_text);
        let utf8_range = range_utf16
            .as_ref()
            .map(|r| self.text_input_ref(target).range_from_utf16(r));
        self.text_input_mut(target).replace_and_mark_range_utf8(
            utf8_range,
            &sanitized,
            new_selected_range,
        );
        self.sync_after_text_input_edit(target, cx);
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        let input = self.text_input_ref(target);
        let range = input.range_from_utf16(&range_utf16);
        let text = input.text();
        let scroll_x = input.scroll_offset_x();
        let start_x = estimate_text_width_px(&text[..range.start]) - scroll_x;
        let end_x = estimate_text_width_px(&text[..range.end]) - scroll_x;
        let left_px = f32::from(element_bounds.left());
        let right_px = f32::from(element_bounds.right());
        let origin_x = match target {
            ActiveTextInput::LaunchModal(_) | ActiveTextInput::KeymapCustomizerContext => 8.0,
            _ => SEARCH_INPUT_TEXT_ORIGIN_X,
        };
        let x1 = (left_px + origin_x + start_x).clamp(left_px, right_px);
        let x2 = (left_px + origin_x + end_x).clamp(x1, right_px);
        Some(Bounds::from_corners(
            point(px(x1), element_bounds.top()),
            point(px(x2.max(x1 + 1.5)), element_bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let target = self
            .active_text_input()
            .unwrap_or(ActiveTextInput::SearchBar);
        let bounds = self.text_input_bounds(target)?;
        let input = self.text_input_ref(target);
        if position.y < bounds.top() {
            return Some(0);
        }
        if position.y > bounds.bottom() {
            return Some(input.text().encode_utf16().count());
        }
        let origin_x = match target {
            ActiveTextInput::LaunchModal(_) | ActiveTextInput::KeymapCustomizerContext => 8.0,
            _ => SEARCH_INPUT_TEXT_ORIGIN_X,
        };
        let rel_x = f32::from(position.x - bounds.left()) - origin_x + input.scroll_offset_x();
        let byte_idx = input.byte_offset_for_x_px(rel_x);
        Some(input.offset_to_utf16(byte_idx))
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        self.active_text_input().is_some()
    }
}

impl Focusable for GpuiShellRoot {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GpuiShellRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count = self.render_count.saturating_add(1);
        // Mirror Zed's `setup_ui_font(window, cx)`: keep window rem size synced with zoom & OS text scale.
        window.set_rem_size(px(16.0 * self.zoom_factor * cx.text_scale_factor()));
        let is_maximized = window.is_maximized();
        let is_window_active = window.is_window_active();
        let vp = window.viewport_size();
        self.last_viewport_width = f32::from(vp.width).max(1.0);
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let inner_search_width = self
            .search_input_bounds
            .get()
            .map(|b| (f32::from(b.size.width) - SEARCH_INPUT_HORIZONTAL_CHROME).max(48.0))
            .unwrap_or_else(|| (f32::from(vp.width) - 560.0).max(80.0));
        self.search_input.ensure_caret_visible(inner_search_width);
        let visible_toasts = self.collect_visible_toasts();

        // Step & prune active column reorder animations and request animation frames while active.
        let now = Instant::now();
        if let Some(session) = self.active_session_mut() {
            session
                .view
                .shared
                .columns
                .table_animations
                .update_step(now);
            if session
                .view
                .shared
                .columns
                .table_animations
                .has_active_animations(now)
            {
                window.request_animation_frame();
            }
        }

        // Drive active middle-mouse autoscroll continuously across animation frames.
        if self.autoscroll.is_some() {
            let already_stepped = std::mem::take(&mut self.autoscroll_stepped_on_move);
            if !already_stepped {
                if let Some((px_x, px_y)) = self.autoscroll_pointer {
                    self.step_autoscroll(px_x, px_y, cx);
                }
            }
            window.request_animation_frame();
        }

        // Consume active session scroll intents & render live virtualized uniform_list table.
        let table_content = if let Some(session_meta) = self.active_session().map(|s| {
            let tab = s.view.active_tab;
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            (
                s.session.id,
                tab,
                s.view.stream(tab).cached_logs.len(),
                total_visible_columns_width(&visible_cols),
                matches!(
                    s.view.stream(tab).pending_scroll,
                    Some(ScrollCommand::MaintainOffset(_))
                ),
            )
        }) {
            let (sid, tab, row_count, total_w, had_maintain_offset) = session_meta;
            let scroll_target = self
                .active_session_mut()
                .and_then(|s| s.consume_scroll_request(tab, row_count));
            let h_delta = self
                .active_session_mut()
                .and_then(|s| s.consume_horizontal_scroll(tab));

            let h_scroll_changed = {
                let scroll_tab = self.table_scrolls.entry(sid).or_default().tab_mut(tab);
                let max_h = scroll_tab.max_horizontal_scroll(total_w, f32::from(vp.width));
                let prev_h = scroll_tab.h_scroll_offset;
                if let Some(delta) = h_delta {
                    scroll_tab.h_scroll_offset =
                        (scroll_tab.h_scroll_offset + delta).clamp(0.0, max_h);
                } else {
                    scroll_tab.h_scroll_offset = scroll_tab.h_scroll_offset.clamp(0.0, max_h);
                }
                let changed = (scroll_tab.h_scroll_offset - prev_h).abs() > 0.01;
                if let Some((target_row, align)) = scroll_target {
                    scroll_tab.scroll_to_row(target_row, align);
                }
                changed
            };

            let (first_vis, synced_h) = {
                let scroll_tab = self.table_scrolls.entry(sid).or_default().tab(tab);
                (
                    scroll_tab.first_visible_row(row_count),
                    scroll_tab.h_scroll_offset,
                )
            };
            if let Some(session) = self.active_session_mut() {
                session.view.stream_mut(tab).first_visible_row = first_vis;
                session.view.tab_or_main_mut(tab).hscroll_offset = synced_h;
                if h_scroll_changed {
                    session.view.shared.columns.table_animations.reset();
                }
            }

            let should_check_reverse_pagination =
                std::mem::take(&mut self.pending_reverse_pagination_check)
                    || (scroll_target.is_some() && !had_maintain_offset);
            if should_check_reverse_pagination && !had_maintain_offset {
                let _ = self.maybe_trigger_reverse_pagination(cx);
            }

            let weak_tbl_action = cx.entity().downgrade();
            let weak_row_click = cx.entity().downgrade();
            let weak_cell_ctx = cx.entity().downgrade();
            let weak_wheel = cx.entity().downgrade();
            let weak_middle = cx.entity().downgrade();
            let weak_vsb = cx.entity().downgrade();
            let weak_hsb = cx.entity().downgrade();
            let weak_hdr_drag = cx.entity().downgrade();
            let weak_hdr_resize = cx.entity().downgrade();

            let tbl_callbacks = TableCallbacks {
                on_action: Some(Rc::new(move |action, _window, cx| {
                    let _ = weak_tbl_action.update(cx, |shell, cx| {
                        shell.dispatch_action(action.clone(), cx);
                    });
                })),
                on_row_click: Some(Rc::new(move |event, _window, cx| {
                    let _ = weak_row_click.update(cx, |shell, cx| {
                        shell.close_cell_context_menu(cx);
                        shell.blur_search(cx);
                        shell.dispatch_action(
                            AppAction::SelectLog(Some(Box::new(event.clone()))),
                            cx,
                        );
                        shell.dispatch_action(AppAction::Unlatch, cx);
                    });
                })),
                on_cell_context_menu: Some(Rc::new(move |menu, _window, cx| {
                    let _ = weak_cell_ctx.update(cx, |shell, cx| {
                        shell.open_cell_context_menu_at(menu.clone(), cx);
                    });
                })),
                on_scroll_wheel: Some(Rc::new(move |ev, _window, cx| {
                    let _ = weak_wheel.update(cx, |shell, cx| {
                        shell.handle_table_scroll_wheel(ev, cx);
                    });
                })),
                on_middle_down: Some(Rc::new(move |ox, oy, _window, cx| {
                    let _ = weak_middle.update(cx, |shell, cx| {
                        shell.toggle_middle_autoscroll(ox, oy, cx);
                    });
                })),
                on_vscrollbar_jump: Some(Rc::new(move |ratio, _window, cx| {
                    let _ = weak_vsb.update(cx, |shell, cx| {
                        shell.begin_vscrollbar_drag(ratio, cx);
                    });
                })),
                on_hscrollbar_jump: Some(Rc::new(move |ratio, _window, cx| {
                    let _ = weak_hsb.update(cx, |shell, cx| {
                        shell.begin_hscrollbar_drag(ratio, cx);
                    });
                })),
                header: TableHeaderCallbacks {
                    on_drag_start: Some(Rc::new(move |name, width, px_x, _window, cx| {
                        let _ = weak_hdr_drag.update(cx, |shell, cx| {
                            shell.begin_header_drag(name.clone(), width, px_x, cx);
                        });
                    })),
                    on_resize_start: Some(Rc::new(move |name, start_w, px_x, _window, cx| {
                        let _ = weak_hdr_resize.update(cx, |shell, cx| {
                            shell.begin_column_resize(name.clone(), start_w, px_x, cx);
                        });
                    })),
                },
            };

            let shell_weak = cx.entity().downgrade();
            self.active_session().zip(self.table_scrolls.get(&sid)).map(
                |(session, session_scroll)| {
                    let table_viewport_size = viewport_size.map(|(vw, vh)| {
                        let table_w = if session.view.shared.inspector.selected_log.is_some() {
                            let detail_w = (vw * session.view.shared.inspector.width_ratio)
                                .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
                            (vw - detail_w).max(240.0)
                        } else {
                            vw
                        };
                        (table_w, vh)
                    });
                    render_log_table_live(
                        shell_weak,
                        sid,
                        session,
                        tab,
                        session_scroll.tab(tab),
                        table_viewport_size,
                        self.header_drag_pointer_x,
                        self.autoscroll,
                        &self.theme,
                        tbl_callbacks,
                    )
                },
            )
        } else {
            None
        };

        let cell_context_menu = self.cell_context_menu.as_ref().map(|menu| {
            let ctx_items = build_cell_menu_items(&CellMenuContext {
                col_name: &menu.col_name,
                raw_cell_val: &menu.raw_cell_val,
                selected_text: None,
                is_row_highlighted: menu.is_row_highlighted,
                event_id: menu.event_id,
                is_raw_tab: menu.is_raw_tab,
            });
            let raw_val_for_copy = menu.raw_cell_val.clone();
            let weak_menu_action = cx.entity().downgrade();
            let weak_menu_dismiss = cx.entity().downgrade();
            render_cell_context_menu_interactive(
                &ctx_items,
                menu.anchor_x,
                menu.anchor_y,
                viewport_size,
                &self.theme,
                Some(Rc::new(move |action, _window, cx| {
                    let raw_copy = raw_val_for_copy.clone();
                    let _ = weak_menu_action.update(cx, |shell, cx| {
                        shell.close_cell_context_menu(cx);
                        if matches!(action, AppAction::CopySelectedLog) {
                            cx.write_to_clipboard(ClipboardItem::new_string(raw_copy));
                            cx.notify();
                        } else {
                            shell.dispatch_action(action.clone(), cx);
                        }
                    });
                })),
                Some(Rc::new(move |_window, cx| {
                    let _ = weak_menu_dismiss.update(cx, |shell, cx| {
                        shell.close_cell_context_menu(cx);
                    });
                })),
            )
        });

        let detail_content = self.active_session().and_then(|session| {
            let panel_width = (self.last_viewport_width
                * session.view.shared.inspector.width_ratio)
                .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
            let weak_detail_act = cx.entity().downgrade();
            let weak_detail_ctx = cx.entity().downgrade();
            let weak_detail_beauty = cx.entity().downgrade();
            let weak_detail_copy = cx.entity().downgrade();
            let weak_detail_resize = cx.entity().downgrade();

            render_detail_interactive(
                session,
                panel_width,
                &self.theme,
                DetailCallbacks {
                    on_action: Some(Rc::new(move |action, _window, cx| {
                        let _ = weak_detail_act.update(cx, |shell, cx| {
                            shell.dispatch_action(action.clone(), cx);
                        });
                    })),
                    on_field_context_menu: Some(Rc::new(move |menu, _window, cx| {
                        let _ = weak_detail_ctx.update(cx, |shell, cx| {
                            shell.open_field_context_menu_at(menu.clone(), cx);
                        });
                    })),
                    on_toggle_beauty: Some(Rc::new(move |beauty, _window, cx| {
                        let _ = weak_detail_beauty.update(cx, |shell, cx| {
                            if let Some(s) = shell.active_session_mut() {
                                s.view.shared.inspector.is_beauty_payload = beauty;
                                cx.notify();
                            }
                        });
                    })),
                    on_copy_payload: Some(Rc::new(move |payload, _window, cx| {
                        let _ = weak_detail_copy.update(cx, |_shell, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(payload.clone()));
                            cx.notify();
                        });
                    })),
                    on_resize_start: Some(Rc::new(move |px_x, _window, cx| {
                        let _ = weak_detail_resize.update(cx, |shell, cx| {
                            shell.begin_detail_resize(px_x, cx);
                        });
                    })),
                },
            )
        });

        let field_context_menu = self.field_context_menu.as_ref().map(|menu| {
            let weak_f_act = cx.entity().downgrade();
            let weak_f_copy = cx.entity().downgrade();
            let weak_f_dismiss = cx.entity().downgrade();
            render_field_context_menu_interactive(
                menu,
                viewport_size,
                &self.theme,
                Some(Rc::new(move |action, _window, cx| {
                    let _ = weak_f_act.update(cx, |shell, cx| {
                        shell.close_field_context_menu(cx);
                        shell.dispatch_action(action.clone(), cx);
                    });
                })),
                Some(Rc::new(move |val, _window, cx| {
                    let _ = weak_f_copy.update(cx, |shell, cx| {
                        shell.close_field_context_menu(cx);
                        cx.write_to_clipboard(ClipboardItem::new_string(val.clone()));
                        cx.notify();
                    });
                })),
                Some(Rc::new(move |_window, cx| {
                    let _ = weak_f_dismiss.update(cx, |shell, cx| {
                        shell.close_field_context_menu(cx);
                    });
                })),
            )
        });

        let overlay_content = match self.overlays.top() {
            Some(OverlayLayer::MainMenu) | Some(OverlayLayer::ThemeSubmenu) => {
                let weak_menu_act = cx.entity().downgrade();
                let weak_sub_toggle = cx.entity().downgrade();
                let weak_theme_hover = cx.entity().downgrade();
                let weak_theme_commit = cx.entity().downgrade();
                let weak_menu_dismiss = cx.entity().downgrade();
                let committed_id = self
                    .theme_preview
                    .original_theme_id
                    .as_deref()
                    .unwrap_or(self.theme.id.as_str());
                Some(render_main_menu_popup_interactive(
                    &self.overlays,
                    !self.sessions.is_empty(),
                    Some(committed_id),
                    viewport_size,
                    &self.theme,
                    MainMenuCallbacks {
                        on_action: Some(Rc::new(move |action, _window, cx| {
                            let _ = weak_menu_act.update(cx, |shell, cx| {
                                shell.close_main_menu_and_restore(cx);
                                shell.dispatch_action(action.clone(), cx);
                            });
                        })),
                        on_theme_submenu_toggle: Some(Rc::new(move |open, _window, cx| {
                            let _ = weak_sub_toggle.update(cx, |shell, cx| {
                                if open {
                                    shell.overlays.push(OverlayLayer::ThemeSubmenu);
                                } else {
                                    shell.overlays.close(OverlayLayer::ThemeSubmenu);
                                    shell.restore_uncommitted_theme_preview(cx);
                                }
                                cx.notify();
                            });
                        })),
                        on_theme_hover: Some(Rc::new(move |tid, _window, cx| {
                            let _ = weak_theme_hover.update(cx, |shell, cx| {
                                shell.begin_theme_hover_preview(&tid, cx);
                            });
                        })),
                        on_theme_commit: Some(Rc::new(move |tid, _window, cx| {
                            let _ = weak_theme_commit.update(cx, |shell, cx| {
                                shell.commit_theme_selection(&tid, cx);
                            });
                        })),
                        on_dismiss: Some(Rc::new(move |_window, cx| {
                            let _ = weak_menu_dismiss.update(cx, |shell, cx| {
                                shell.dispatch_action(AppAction::CloseMainMenu, cx);
                            });
                        })),
                    },
                ))
            }
            Some(OverlayLayer::ProjectPicker) => {
                let picker_sessions = self.build_project_picker_sessions();
                let weak_pk_act = cx.entity().downgrade();
                let weak_pk_dismiss = cx.entity().downgrade();
                let picker_bounds_cell = Rc::clone(&self.project_picker_input_bounds);
                let focus_for_picker = self.focus_handle.clone();
                let entity_for_picker = cx.entity().clone();
                Some(render_project_picker_popup_interactive(
                    &picker_sessions,
                    &self.workspace_store,
                    &self.project_picker_input,
                    self.project_picker_selected_index,
                    viewport_size,
                    &self.theme,
                    ProjectPickerCallbacks {
                        on_action: Some(Rc::new(move |action, _window, cx| {
                            let _ = weak_pk_act.update(cx, |shell, cx| {
                                shell.dispatch_action(action.clone(), cx);
                            });
                        })),
                        on_dismiss: Some(Rc::new(move |_window, cx| {
                            let _ = weak_pk_dismiss.update(cx, |shell, cx| {
                                shell.dispatch_action(AppAction::CloseProjectPicker, cx);
                            });
                        })),
                        on_search_paint: Some(Box::new(move |bounds, window, cx| {
                            picker_bounds_cell.set(Some(bounds));
                            window.handle_input(
                                &focus_for_picker,
                                ElementInputHandler::new(bounds, entity_for_picker),
                                cx,
                            );
                        })),
                    },
                ))
            }
            Some(OverlayLayer::SourceSwitcher) => self.active_session().map(|session| {
                let active_containers = self.build_active_container_sessions();
                let weak_sw_act = cx.entity().downgrade();
                let weak_sw_dismiss = cx.entity().downgrade();
                render_source_switcher_popup_interactive(
                    session,
                    &active_containers,
                    &self.source_switcher_state,
                    viewport_size,
                    &self.theme,
                    Some(Rc::new(move |action, _window, cx| {
                        let _ = weak_sw_act.update(cx, |shell, cx| {
                            shell.dispatch_action(action.clone(), cx);
                        });
                    })),
                    Some(Rc::new(move |_window, cx| {
                        let _ = weak_sw_dismiss.update(cx, |shell, cx| {
                            shell.dispatch_action(AppAction::CloseSourceSwitcher, cx);
                        });
                    })),
                )
            }),
            Some(OverlayLayer::AboutModal) => {
                let weak_about_close = cx.entity().downgrade();
                Some(render_about_modal_interactive(
                    &self.keymap,
                    viewport_size,
                    &self.theme,
                    Some(Rc::new(move |_window, cx| {
                        let _ = weak_about_close.update(cx, |shell, cx| {
                            shell.dispatch_action(AppAction::CloseAboutModal, cx);
                        });
                    })),
                ))
            }
            Some(OverlayLayer::LaunchModal) => {
                if let Some(ref draft) = self.launch_modal_draft {
                    if self.launch_modal_inputs.command.text() != draft.command_str {
                        self.launch_modal_inputs
                            .command
                            .set_text(draft.command_str.clone());
                    }
                    if self.launch_modal_inputs.file_path.text() != draft.file_path {
                        self.launch_modal_inputs
                            .file_path
                            .set_text(draft.file_path.clone());
                    }
                    if self.launch_modal_inputs.working_dir.text() != draft.working_dir {
                        self.launch_modal_inputs
                            .working_dir
                            .set_text(draft.working_dir.clone());
                    }
                }
                self.launch_modal_draft.as_ref().map(|draft| {
                    let weak_src_type = cx.entity().downgrade();
                    let weak_focus = cx.entity().downgrade();
                    let weak_cap = cx.entity().downgrade();
                    let weak_limit = cx.entity().downgrade();
                    let weak_apply = cx.entity().downgrade();
                    let weak_cancel = cx.entity().downgrade();
                    let bounds_cell = Rc::clone(&self.launch_modal_input_bounds);
                    let focus_for_launch = self.focus_handle.clone();
                    let entity_for_launch = cx.entity().clone();

                    render_launch_modal_interactive(
                        draft,
                        &self.launch_modal_inputs,
                        self.launch_modal_error.as_deref(),
                        &self.keymap,
                        viewport_size,
                        &self.theme,
                        LaunchModalCallbacks {
                            on_select_source_type: Some(Rc::new(move |src_type, _window, cx| {
                                let _ = weak_src_type.update(cx, |shell, cx| {
                                    if let Some(ref mut d) = shell.launch_modal_draft {
                                        d.source_type = src_type;
                                        shell.launch_modal_inputs.focused_field = match src_type {
                                            SourceType::Process => LaunchModalField::Command,
                                            SourceType::File => LaunchModalField::FilePath,
                                        };
                                        shell.launch_modal_error = validate_launch_draft(d).err();
                                        cx.notify();
                                    }
                                });
                            })),
                            on_focus_field: Some(Rc::new(move |field, _window, cx| {
                                let _ = weak_focus.update(cx, |shell, cx| {
                                    shell.launch_modal_inputs.focused_field = field;
                                    cx.notify();
                                });
                            })),
                            on_adjust_capacity: Some(Rc::new(move |delta, _window, cx| {
                                let _ = weak_cap.update(cx, |shell, cx| {
                                    if let Some(ref mut d) = shell.launch_modal_draft {
                                        let next = if delta >= 0 {
                                            d.capacity.saturating_add(delta as usize)
                                        } else {
                                            d.capacity.saturating_sub(delta.unsigned_abs())
                                        }
                                        .clamp(MIN_CAPACITY, MAX_CAPACITY);
                                        d.capacity = next;
                                        shell
                                            .launch_modal_inputs
                                            .capacity
                                            .set_text(next.to_string());
                                        shell.launch_modal_error = validate_launch_draft(d).err();
                                        cx.notify();
                                    }
                                });
                            })),
                            on_adjust_display_limit: Some(Rc::new(move |delta, _window, cx| {
                                let _ = weak_limit.update(cx, |shell, cx| {
                                    if let Some(ref mut d) = shell.launch_modal_draft {
                                        let next = if delta >= 0 {
                                            d.display_limit.saturating_add(delta as usize)
                                        } else {
                                            d.display_limit.saturating_sub(delta.unsigned_abs())
                                        }
                                        .clamp(MIN_DISPLAY_LIMIT, MAX_DISPLAY_LIMIT);
                                        d.display_limit = next;
                                        shell
                                            .launch_modal_inputs
                                            .display_limit
                                            .set_text(next.to_string());
                                        shell.launch_modal_error = validate_launch_draft(d).err();
                                        cx.notify();
                                    }
                                });
                            })),
                            on_input_paint: Some(Rc::new(move |_field, bounds, window, cx| {
                                bounds_cell.set(Some(bounds));
                                window.handle_input(
                                    &focus_for_launch,
                                    ElementInputHandler::new(bounds, entity_for_launch.clone()),
                                    cx,
                                );
                            })),
                            on_apply: Some(Rc::new(move |_window, cx| {
                                let _ = weak_apply.update(cx, |shell, cx| {
                                    shell.dispatch_action(AppAction::ApplyLaunchModal, cx);
                                });
                            })),
                            on_cancel: Some(Rc::new(move |_window, cx| {
                                let _ = weak_cancel.update(cx, |shell, cx| {
                                    shell.dispatch_action(AppAction::CloseLaunchModal, cx);
                                });
                            })),
                        },
                    )
                })
            }
            Some(OverlayLayer::ColumnsModal) => {
                if let Some(draft_query) = self
                    .active_session()
                    .and_then(|s| s.view.shared.columns.draft.as_ref())
                    .map(|d| d.filter_query.clone())
                {
                    if self.columns_filter_input.text() != draft_query {
                        self.columns_filter_input.set_text(draft_query);
                    }
                }
                self.active_session()
                    .and_then(|s| s.view.shared.columns.draft.as_ref())
                    .map(|draft| {
                        let weak_clear = cx.entity().downgrade();
                        let weak_toggle = cx.entity().downgrade();
                        let weak_bulk = cx.entity().downgrade();
                        let weak_reorder = cx.entity().downgrade();
                        let weak_drag = cx.entity().downgrade();
                        let weak_reset = cx.entity().downgrade();
                        let weak_apply = cx.entity().downgrade();
                        let weak_cancel = cx.entity().downgrade();
                        let bounds_cell = Rc::clone(&self.columns_filter_input_bounds);
                        let focus_for_cols = self.focus_handle.clone();
                        let entity_for_cols = cx.entity().clone();

                        render_columns_modal_interactive(
                            draft,
                            &self.columns_filter_input,
                            &self.keymap,
                            viewport_size,
                            &self.theme,
                            ColumnsModalCallbacks {
                                on_filter_paint: Some(Box::new(move |bounds, window, cx| {
                                    bounds_cell.set(Some(bounds));
                                    window.handle_input(
                                        &focus_for_cols,
                                        ElementInputHandler::new(bounds, entity_for_cols),
                                        cx,
                                    );
                                })),
                                on_clear_filter: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_clear.update(cx, |shell, cx| {
                                        shell.columns_filter_input.clear();
                                        if let Some(d) = shell
                                            .active_session_mut()
                                            .and_then(|s| s.view.shared.columns.draft.as_mut())
                                        {
                                            d.filter_query.clear();
                                        }
                                        cx.notify();
                                    });
                                })),
                                on_toggle_column: Some(Rc::new(move |idx, _window, cx| {
                                    let _ = weak_toggle.update(cx, |shell, cx| {
                                        if let Some(col) = shell
                                            .active_session_mut()
                                            .and_then(|s| s.view.shared.columns.draft.as_mut())
                                            .and_then(|d| d.columns.get_mut(idx))
                                        {
                                            col.visible = !col.visible;
                                            cx.notify();
                                        }
                                    });
                                })),
                                on_set_filtered_visibility: Some(Rc::new(
                                    move |visible, _window, cx| {
                                        let _ = weak_bulk.update(cx, |shell, cx| {
                                            if let Some(d) = shell
                                                .active_session_mut()
                                                .and_then(|s| s.view.shared.columns.draft.as_mut())
                                            {
                                                let matching = filter_column_draft_indices(d);
                                                for idx in matching {
                                                    if let Some(col) = d.columns.get_mut(idx) {
                                                        col.visible = visible;
                                                    }
                                                }
                                                cx.notify();
                                            }
                                        });
                                    },
                                )),
                                on_reorder: Some(Rc::new(move |from_idx, to_idx, _window, cx| {
                                    let _ = weak_reorder.update(cx, |shell, cx| {
                                        if let Some(d) = shell
                                            .active_session_mut()
                                            .and_then(|s| s.view.shared.columns.draft.as_mut())
                                        {
                                            if from_idx < d.columns.len()
                                                && to_idx < d.columns.len()
                                            {
                                                d.columns.swap(from_idx, to_idx);
                                                cx.notify();
                                            }
                                        }
                                    });
                                })),
                                on_drag_start: Some(Rc::new(move |idx, _window, cx| {
                                    let _ = weak_drag.update(cx, |shell, cx| {
                                        if let Some(d) = shell
                                            .active_session_mut()
                                            .and_then(|s| s.view.shared.columns.draft.as_mut())
                                        {
                                            d.dragged_index = Some(idx);
                                            cx.notify();
                                        }
                                    });
                                })),
                                row_y_spans: Some(Rc::clone(&self.columns_modal_row_spans)),
                                on_reset_defaults: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_reset.update(cx, |shell, cx| {
                                        if let Some(s) = shell.active_session_mut() {
                                            s.view.shared.columns.reset_draft_to_defaults();
                                            cx.notify();
                                        }
                                    });
                                })),
                                on_apply: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_apply.update(cx, |shell, cx| {
                                        shell.dispatch_action(AppAction::ApplyColumnsModal, cx);
                                    });
                                })),
                                on_cancel: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_cancel.update(cx, |shell, cx| {
                                        shell.dispatch_action(AppAction::CloseColumnsModal, cx);
                                    });
                                })),
                            },
                        )
                    })
            }
            Some(OverlayLayer::KeymapModal) => {
                if let Some(ref state) = self.keymap_modal_state {
                    if self.keymap_search_input.text() != state.search_query {
                        self.keymap_search_input
                            .set_text(state.search_query.clone());
                    }
                    if let Some(ref cust) = state.customizer {
                        if self.keymap_customizer_context_input.text() != cust.context_text {
                            self.keymap_customizer_context_input
                                .set_text(cust.context_text.clone());
                        }
                    }
                }
                self.keymap_modal_state.as_ref().map(|state| {
                    let weak_km_focus = cx.entity().downgrade();
                    let weak_km_clear = cx.entity().downgrade();
                    let weak_km_rec = cx.entity().downgrade();
                    let weak_km_ctx = cx.entity().downgrade();
                    let weak_km_edit = cx.entity().downgrade();
                    let weak_km_reset_row = cx.entity().downgrade();
                    let weak_km_remove_row = cx.entity().downgrade();
                    let weak_km_reset_all = cx.entity().downgrade();
                    let weak_km_save = cx.entity().downgrade();
                    let weak_km_cancel = cx.entity().downgrade();
                    let search_bounds_cell = Rc::clone(&self.keymap_search_input_bounds);
                    let focus_for_km_search = self.focus_handle.clone();
                    let entity_for_km_search = cx.entity().clone();
                    let search_ime_active = !state.search_recording && state.customizer.is_none();

                    let keymap_modal_el = render_keymap_modal_interactive(
                        state,
                        &self.keymap_search_input,
                        search_ime_active,
                        viewport_size,
                        &self.theme,
                        KeymapModalCallbacks {
                            on_search_paint: Some(Box::new(move |bounds, window, cx| {
                                search_bounds_cell.set(Some(bounds));
                                if search_ime_active {
                                    window.handle_input(
                                        &focus_for_km_search,
                                        ElementInputHandler::new(bounds, entity_for_km_search),
                                        cx,
                                    );
                                }
                            })),
                            on_focus_search: Some(Rc::new(move |_window, cx| {
                                let _ = weak_km_focus.update(cx, |shell, cx| {
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        s.search_recording = false;
                                    }
                                    shell.keymap_customizer_context_focused = false;
                                    cx.notify();
                                });
                            })),
                            on_clear_search: Some(Rc::new(move |_window, cx| {
                                let _ = weak_km_clear.update(cx, |shell, cx| {
                                    shell.keymap_search_input.clear();
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        s.search_query.clear();
                                        s.search_recording = false;
                                    }
                                    cx.notify();
                                });
                            })),
                            on_toggle_record_search: Some(Rc::new(move |_window, cx| {
                                let _ = weak_km_rec.update(cx, |shell, cx| {
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        s.search_recording = !s.search_recording;
                                        if s.search_recording {
                                            s.search_query.clear();
                                            shell.keymap_search_input.clear();
                                        }
                                        s.close_customizer();
                                    }
                                    shell.keymap_customizer_context_focused = false;
                                    cx.notify();
                                });
                            })),
                            on_select_context_filter: Some(Rc::new(move |ctx_opt, _window, cx| {
                                let _ = weak_km_ctx.update(cx, |shell, cx| {
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        s.selected_context = ctx_opt.clone();
                                    }
                                    cx.notify();
                                });
                            })),
                            on_edit_row: Some(Rc::new(move |action, context, ks, _window, cx| {
                                let _ = weak_km_edit.update(cx, |shell, cx| {
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        s.open_customizer(action.clone(), context.clone(), ks);
                                        shell
                                            .keymap_customizer_context_input
                                            .set_text(context.display_path().to_string());
                                        shell.keymap_customizer_context_focused = false;
                                    }
                                    cx.notify();
                                });
                            })),
                            on_reset_row: Some(Rc::new(move |action, context, _window, cx| {
                                let _ = weak_km_reset_row.update(cx, |shell, cx| {
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        let def_keys = KeymapManager::new()
                                            .keystrokes_for_action(&action, &context);
                                        s.draft.remove_action_binding(&action, &context);
                                        for def_ks in def_keys {
                                            s.draft.bind_keystroke(
                                                def_ks,
                                                action.clone(),
                                                context.clone(),
                                            );
                                        }
                                    }
                                    cx.notify();
                                });
                            })),
                            on_remove_row: Some(Rc::new(
                                move |action, context, ks_opt, _window, cx| {
                                    let _ = weak_km_remove_row.update(cx, |shell, cx| {
                                        if let Some(ref mut s) = shell.keymap_modal_state {
                                            if let Some(ks) = ks_opt {
                                                s.draft.remove_keystroke(&ks, &context);
                                            } else {
                                                s.draft.remove_action_binding(&action, &context);
                                            }
                                        }
                                        cx.notify();
                                    });
                                },
                            )),
                            on_reset_all: Some(Rc::new(move |_window, cx| {
                                let _ = weak_km_reset_all.update(cx, |shell, cx| {
                                    if let Some(ref mut s) = shell.keymap_modal_state {
                                        s.draft.clear();
                                        s.draft.register_defaults();
                                    }
                                    cx.notify();
                                });
                            })),
                            on_save: Some(Rc::new(move |_window, cx| {
                                let _ = weak_km_save.update(cx, |shell, cx| {
                                    if let Some(draft) =
                                        shell.keymap_modal_state.as_ref().map(|s| s.draft.clone())
                                    {
                                        shell.dispatch_action(
                                            AppAction::ApplyKeymapModal(Box::new(draft)),
                                            cx,
                                        );
                                    }
                                });
                            })),
                            on_cancel: Some(Rc::new(move |_window, cx| {
                                let _ = weak_km_cancel.update(cx, |shell, cx| {
                                    shell.dispatch_action(AppAction::CloseKeymapModal, cx);
                                });
                            })),
                        },
                    );

                    if state.customizer.is_some() {
                        let weak_c_rec = cx.entity().downgrade();
                        let weak_c_clear = cx.entity().downgrade();
                        let weak_c_focus = cx.entity().downgrade();
                        let weak_c_select_ctx = cx.entity().downgrade();
                        let weak_c_filter = cx.entity().downgrade();
                        let weak_c_save = cx.entity().downgrade();
                        let weak_c_cancel = cx.entity().downgrade();
                        let ctx_bounds_cell = Rc::clone(&self.keymap_customizer_context_bounds);
                        let focus_for_cust = self.focus_handle.clone();
                        let entity_for_cust = cx.entity().clone();

                        let customizer_el = render_key_customizer_popup_interactive(
                            state,
                            &self.keymap_customizer_context_input,
                            self.keymap_customizer_context_focused,
                            viewport_size,
                            &self.theme,
                            KeyCustomizerCallbacks {
                                on_toggle_recording: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_c_rec.update(cx, |shell, cx| {
                                        if let Some(cust) = shell
                                            .keymap_modal_state
                                            .as_mut()
                                            .and_then(|s| s.customizer.as_mut())
                                        {
                                            cust.is_recording_keystroke =
                                                !cust.is_recording_keystroke;
                                            if cust.is_recording_keystroke {
                                                shell.keymap_customizer_context_focused = false;
                                            }
                                        }
                                        cx.notify();
                                    });
                                })),
                                on_clear_keystroke: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_c_clear.update(cx, |shell, cx| {
                                        if let Some(cust) = shell
                                            .keymap_modal_state
                                            .as_mut()
                                            .and_then(|s| s.customizer.as_mut())
                                        {
                                            cust.pending_keystroke = None;
                                            cust.is_recording_keystroke = false;
                                        }
                                        cx.notify();
                                    });
                                })),
                                on_focus_context: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_c_focus.update(cx, |shell, cx| {
                                        if let Some(cust) = shell
                                            .keymap_modal_state
                                            .as_mut()
                                            .and_then(|s| s.customizer.as_mut())
                                        {
                                            cust.is_recording_keystroke = false;
                                        }
                                        shell.keymap_customizer_context_focused = true;
                                        cx.notify();
                                    });
                                })),
                                on_context_paint: Some(Box::new(move |bounds, window, cx| {
                                    ctx_bounds_cell.set(Some(bounds));
                                    window.handle_input(
                                        &focus_for_cust,
                                        ElementInputHandler::new(bounds, entity_for_cust),
                                        cx,
                                    );
                                })),
                                on_select_context: Some(Rc::new(move |path, _window, cx| {
                                    let _ = weak_c_select_ctx.update(cx, |shell, cx| {
                                        if let Some(cust) = shell
                                            .keymap_modal_state
                                            .as_mut()
                                            .and_then(|s| s.customizer.as_mut())
                                        {
                                            cust.context_text = path.clone();
                                            cust.is_recording_keystroke = false;
                                        }
                                        shell.keymap_customizer_context_input.set_text(path);
                                        cx.notify();
                                    });
                                })),
                                on_filter_conflict_shortcut: Some(Rc::new(
                                    move |shortcut, _window, cx| {
                                        let _ = weak_c_filter.update(cx, |shell, cx| {
                                            if let Some(ref mut s) = shell.keymap_modal_state {
                                                s.search_query = shortcut.clone();
                                                s.close_customizer();
                                            }
                                            shell.keymap_search_input.set_text(shortcut);
                                            shell.keymap_customizer_context_focused = false;
                                            cx.notify();
                                        });
                                    },
                                )),
                                on_save: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_c_save.update(cx, |shell, cx| {
                                        if let Some(ref mut s) = shell.keymap_modal_state {
                                            if let Some(cust) = s.customizer.clone() {
                                                if apply_customizer_binding(&mut s.draft, &cust)
                                                    .is_ok()
                                                {
                                                    s.close_customizer();
                                                    shell.keymap_customizer_context_focused = false;
                                                }
                                            }
                                        }
                                        cx.notify();
                                    });
                                })),
                                on_cancel: Some(Rc::new(move |_window, cx| {
                                    let _ = weak_c_cancel.update(cx, |shell, cx| {
                                        if let Some(ref mut s) = shell.keymap_modal_state {
                                            s.close_customizer();
                                        }
                                        shell.keymap_customizer_context_focused = false;
                                        cx.notify();
                                    });
                                })),
                            },
                        );

                        div()
                            .absolute()
                            .inset_0()
                            .child(keymap_modal_el)
                            .child(customizer_el)
                            .into_any_element()
                    } else {
                        keymap_modal_el
                    }
                })
            }
            Some(OverlayLayer::RemoteServersModal) => {
                self.sync_remote_inputs_from_state();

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

                let bounds_cell = Rc::clone(&self.remote_active_input_bounds);
                let focus_for_remote = self.focus_handle.clone();
                let entity_for_remote = cx.entity().clone();
                let has_active_remote_input = self.active_text_input().is_some();

                Some(render_remote_servers_modal_interactive(
                    RemoteModalViewProps {
                        state: &self.remote_modal_state,
                        placement: self.remote_placement,
                        store: &self.workspace_store,
                        list_search_input: &self.remote_list_search_input,
                        ssh_host_input: &self.remote_ssh_host_input,
                        ssh_hostkey_input: &self.remote_ssh_hostkey_input,
                        ssh_password_input: &self.remote_ssh_password_input,
                        folder_path_input: &self.remote_folder_path_input,
                        nickname_input: self
                            .remote_nickname_editing
                            .then_some(&self.remote_nickname_input),
                        wsl_discovery: &self.remote_wsl_state,
                        wsl_selected_index: self.remote_wsl_selected_index,
                        folder_loading: self.remote_folder_loading,
                        can_retry_devcontainer: self.remote_last_devcontainer_folder.is_some(),
                        viewport_size,
                    },
                    &self.theme,
                    RemoteModalCallbacks {
                        on_dismiss: Some(Rc::new(move |_window, cx| {
                            let _ = weak_dismiss.update(cx, |shell, cx| {
                                shell.dispatch_action(AppAction::CloseRemoteServersModal, cx);
                            });
                        })),
                        on_back: Some(Rc::new(move |_window, cx| {
                            let _ = weak_back.update(cx, |shell, cx| {
                                if !shell.step_back_remote_modal(cx) {
                                    shell.dispatch_action(AppAction::CloseRemoteServersModal, cx);
                                }
                            });
                        })),
                        on_list_select: Some(Rc::new(move |action, _window, cx| {
                            let _ = weak_list.update(cx, |shell, cx| {
                                shell.handle_remote_list_action(action, cx);
                            });
                        })),
                        on_wsl_select: Some(Rc::new(move |distro, _window, cx| {
                            let _ = weak_wsl.update(cx, |shell, cx| {
                                shell.handle_wsl_select_distro(distro, cx);
                            });
                        })),
                        on_ssh_select_target: Some(Rc::new(move |target, _window, cx| {
                            let _ = weak_ssh_target.update(cx, |shell, cx| {
                                shell.start_ssh_interactive_connect(target, cx);
                            });
                        })),
                        on_ssh_submit_hostkey: Some(Rc::new(move |_window, cx| {
                            let _ = weak_ssh_hostkey.update(cx, |shell, cx| {
                                shell.handle_ssh_submit_hostkey(cx);
                            });
                        })),
                        on_ssh_cancel_stage: Some(Rc::new(move |_window, cx| {
                            let _ = weak_ssh_cancel.update(cx, |shell, cx| {
                                shell.handle_ssh_cancel_stage(cx);
                            });
                        })),
                        on_ssh_submit_password: Some(Rc::new(move |_window, cx| {
                            let _ = weak_ssh_pw.update(cx, |shell, cx| {
                                shell.handle_ssh_submit_password(cx);
                            });
                        })),
                        on_ssh_toggle_mask: Some(Rc::new(move |_window, cx| {
                            let _ = weak_ssh_mask.update(cx, |shell, cx| {
                                shell.handle_ssh_toggle_password_mask(cx);
                            });
                        })),
                        on_devcontainer_retry: Some(Rc::new(move |_window, cx| {
                            let _ = weak_dc_retry.update(cx, |shell, cx| {
                                shell.handle_devcontainer_retry(cx);
                            });
                        })),
                        on_folder_open_dir: Some(Rc::new(move |dir, _window, cx| {
                            let _ = weak_folder_open.update(cx, |shell, cx| {
                                shell.handle_folder_open_dir(dir, cx);
                            });
                        })),
                        on_server_option: Some(Rc::new(move |opt_action, _window, cx| {
                            let _ = weak_srv_opt.update(cx, |shell, cx| {
                                shell.handle_server_option_action(opt_action, cx);
                            });
                        })),
                        on_save_nickname: Some(Rc::new(move |_window, cx| {
                            let _ = weak_nick_save.update(cx, |shell, cx| {
                                shell.handle_save_server_nickname(cx);
                            });
                        })),
                        on_cancel_nickname: Some(Rc::new(move |_window, cx| {
                            let _ = weak_nick_cancel.update(cx, |shell, cx| {
                                shell.remote_nickname_editing = false;
                                shell.remote_nickname_input.clear();
                                cx.notify();
                            });
                        })),
                        on_active_input_paint: Some(Box::new(move |bounds, window, cx| {
                            bounds_cell.set(Some(bounds));
                            if has_active_remote_input {
                                window.handle_input(
                                    &focus_for_remote,
                                    ElementInputHandler::new(bounds, entity_for_remote),
                                    cx,
                                );
                            }
                        })),
                    },
                ))
            }
            None => None,
        };

        let weak_close = cx.entity().downgrade();
        let weak_welcome = cx.entity().downgrade();
        let weak_header = cx.entity().downgrade();
        let weak_body_click = cx.entity().downgrade();
        let weak_ac_select = cx.entity().downgrade();
        let weak_hist_select = cx.entity().downgrade();
        let weak_hist_clear = cx.entity().downgrade();
        let weak_popup_dismiss = cx.entity().downgrade();
        let weak_overlay = cx.entity().downgrade();
        let weak_toast_action = cx.entity().downgrade();
        let weak_toast_dismiss = cx.entity().downgrade();

        let ime_active =
            self.search_focused && self.overlays.is_empty() && self.active_session().is_some();
        let focus_for_ime = self.focus_handle.clone();
        let entity_for_ime = cx.entity().clone();
        let bounds_cell = Rc::clone(&self.search_input_bounds);

        let callbacks = ShellCallbacks {
            on_window_close: Some(Rc::new(move |window, cx| {
                let handled = weak_close
                    .update(cx, |shell, cx| {
                        shell.handle_window_close_request(window, cx);
                        true
                    })
                    .unwrap_or(false);
                if !handled {
                    window.remove_window();
                }
            })),
            on_welcome_action: Some(Rc::new(move |action, _window, cx| {
                let _ = weak_welcome.update(cx, |shell, cx| {
                    shell.dispatch_action(action.clone(), cx);
                });
            })),
            on_header_action: Some(Rc::new(move |action, _window, cx| {
                let _ = weak_header.update(cx, |shell, cx| {
                    shell.dispatch_action(action.clone(), cx);
                });
            })),
            on_search_input_paint: Some(Box::new(move |bounds, window, cx| {
                bounds_cell.set(Some(bounds));
                if ime_active {
                    window.handle_input(
                        &focus_for_ime,
                        ElementInputHandler::new(bounds, entity_for_ime),
                        cx,
                    );
                }
            })),
            on_body_click: Some(Rc::new(move |_window, cx| {
                let _ = weak_body_click.update(cx, |shell, cx| {
                    shell.blur_search(cx);
                });
            })),
            on_autocomplete_select: Some(Rc::new(move |idx, _item, _window, cx| {
                let _ = weak_ac_select.update(cx, |shell, cx| {
                    shell.apply_autocomplete_selection(idx, cx);
                });
            })),
            on_history_select: Some(Rc::new(move |query, _window, cx| {
                let _ = weak_hist_select.update(cx, |shell, cx| {
                    shell.apply_history_selection(query.clone(), cx);
                });
            })),
            on_history_clear: Some(Rc::new(move |_window, cx| {
                let _ = weak_hist_clear.update(cx, |shell, cx| {
                    shell.clear_search_history(cx);
                });
            })),
            on_search_popup_dismiss: Some(Rc::new(move |_window, cx| {
                let _ = weak_popup_dismiss.update(cx, |shell, cx| {
                    shell.dismiss_search_popups(cx);
                    shell.blur_search(cx);
                });
            })),
            on_overlay_dismiss: Some(Rc::new(move |_window, cx| {
                let _ = weak_overlay.update(cx, |shell, cx| {
                    shell.dispatch_action(AppAction::DismissTopLayer, cx);
                });
            })),
            on_toast_action: Some(Rc::new(move |action, _window, cx| {
                let _ = weak_toast_action.update(cx, |shell, cx| {
                    shell.dispatch_action(action.clone(), cx);
                });
            })),
            on_toast_dismiss: Some(Rc::new(move |id, dismiss, _window, cx| {
                let _ = weak_toast_dismiss.update(cx, |shell, cx| {
                    shell.dismiss_toast(id, dismiss.clone(), cx);
                });
            })),
            table_content,
            detail_content,
            cell_context_menu,
            field_context_menu,
            overlay_content,
        };

        let search_view = ShellSearchView {
            active_session_index: self.active_session_index,
            search_input: &self.search_input,
            search_focused: self.search_focused,
            is_columns_open: self.overlays.is_open(OverlayLayer::ColumnsModal),
            is_source_switcher_open: self.overlays.is_open(OverlayLayer::SourceSwitcher),
            is_remote_servers_open: self.overlays.is_open(OverlayLayer::RemoteServersModal),
        };

        div()
            .id("uwu-gpui-shell-root")
            .key_context(self.active_context().gpui_context_name())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                if this.autoscroll.is_some()
                    && matches!(event.button, MouseButton::Left | MouseButton::Right)
                {
                    this.cancel_autoscroll(cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                let columns_modal_dragging = this.overlays.top()
                    == Some(OverlayLayer::ColumnsModal)
                    && this
                        .active_session()
                        .and_then(|s| s.view.shared.columns.draft.as_ref())
                        .is_some_and(|d| d.dragged_index.is_some());
                if columns_modal_dragging
                    || this.vscrollbar_dragging
                    || this.hscrollbar_dragging
                    || this.column_resize_drag.is_some()
                    || this.detail_resize_drag.is_some()
                    || this.autoscroll.is_some()
                    || this
                        .active_session()
                        .is_some_and(|s| s.view.shared.columns.header_drag.is_some())
                {
                    this.update_pointer_drag(
                        f32::from(event.position.x),
                        f32::from(event.position.y),
                        cx,
                    );
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.end_pointer_drag(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.end_pointer_drag(cx);
                }),
            )
            .size_full()
            .font_ui()
            .font_weight(gpui::FontWeight::NORMAL)
            .child(render_shell_body_interactive(
                self.platform,
                is_maximized,
                is_window_active,
                viewport_size,
                &self.sessions,
                &self.workspace_store,
                search_view,
                self.overlays.top(),
                &visible_toasts,
                &self.theme,
                callbacks,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::ToastTone;
    use gpui::{px, size, AppContext, TestAppContext, VisualContext};
    use uwu_core_schema::{LogColor, LogEvent, LogFields};
    use uwu_core_workspace::{
        SourceConfig, SourceType, Workspace, WorkspaceLocation, WorkspaceSession,
    };
    use uwu_icons::IconName;

    fn sample_session() -> GuiSession {
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: String::new(),
            file_path: String::new(),
            working_dir: String::new(),
            capacity: 100,
            display_limit: 50,
        };
        let ws = WorkspaceSession::new("ShellTest".to_string(), WorkspaceLocation::local(""), cfg);
        GuiSession::new(ws)
    }

    fn sample_log(id: u64, msg: &str) -> LogEvent {
        LogEvent {
            id,
            timestamp: "2026-12-11 12:00:00".to_string(),
            timestamp_secs: Some(1_765_454_400.0),
            message: msg.to_string(),
            color: LogColor::Default,
            fields: LogFields::default(),
        }
    }

    #[gpui::test]
    fn shell_rejects_unknown_theme_and_syncs_global_theme_registry(cx: &mut TestAppContext) {
        let _theme_guard = uwu_ui_core::theme::THEME_TEST_MUTEX
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        let handled = view.update(cx, |shell, cx| {
            shell.dispatch_action(AppAction::SwitchTheme("unknown-preset".to_string()), cx)
        });
        assert!(!handled);

        let switched = view.update(cx, |shell, cx| shell.set_theme("tokyo-night", cx));
        assert!(switched);
        assert_eq!(active_gpui_theme().id, "tokyo-night");
        let bg_theme_id = std::thread::spawn(|| uwu_ui_core::theme::active().id.clone())
            .join()
            .expect("background thread must see updated THEME_REGISTRY");
        assert_eq!(bg_theme_id, "tokyo-night");

        let restored = view.update(cx, |shell, cx| shell.set_theme("nord-dimmed", cx));
        assert!(restored);
        assert_eq!(active_gpui_theme().id, "nord-dimmed");

        let drained = view.update(cx, |shell, cx| shell.drain_events(cx));
        assert_eq!(drained, 0);
    }

    #[gpui::test]
    fn shell_live_escape_and_quit_keystrokes_dispatch_via_keymap(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.run_until_parked();

        view.update(cx, |shell, cx| {
            shell.overlays_mut().push(OverlayLayer::MainMenu);
            shell.overlays_mut().push(OverlayLayer::AboutModal);
            shell
                .keymap_mut()
                .bind("ctrl-q", KeyAction::Quit, KeyContext::Global);
            cx.notify();
        });
        cx.run_until_parked();

        // First Escape dismisses top layer (AboutModal)
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.overlays().top(), Some(OverlayLayer::MainMenu));
        });

        // Second Escape dismisses MainMenu
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.overlays().is_empty());
            assert!(!shell.should_quit());
        });

        // Ctrl+Q dispatches KeyAction::Quit -> AppAction::QuitApp
        cx.simulate_keystrokes("ctrl-q");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.should_quit());
        });
    }

    #[gpui::test]
    fn shell_reactive_tokio_bridge_wakes_and_reduces_without_manual_drain(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio current-thread runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.run_until_parked();

        let session = sample_session();
        let sid = session.session.id;
        let qid = session.view.search.active_query_id;

        let tx = view.update(cx, |shell, _cx| {
            shell.sessions_mut().push(session);
            shell.event_tx()
        });

        // Send from a Tokio async task without calling drain_events manually
        rt.block_on(async move {
            let _ = tx.send(AppEvent::SearchResultsReady {
                session_id: sid,
                query_id: qid,
                total_matched: 2,
                logs: vec![sample_log(10, "live-1"), sample_log(11, "live-2")],
                is_count_exact: true,
            });
        });

        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let cached = &shell.sessions()[0]
                .view
                .stream(ActiveTab::Filtered)
                .cached_logs;
            assert_eq!(cached.len(), 2);
            assert_eq!(cached[0].message, "live-1");
            assert_eq!(cached[1].message, "live-2");
        });
    }

    #[gpui::test]
    fn shell_surfaces_and_dismisses_session_and_stacked_toasts_and_welcome_scrolls_at_800x500(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        // Populate 10 recent workspaces on Welcome view at minimum 800x500 size
        view.update(cx, |shell, cx| {
            for i in 0..10 {
                shell
                    .workspace_store_mut()
                    .recent_workspaces
                    .push(Workspace::new(
                        format!("Project {i}"),
                        WorkspaceLocation::local(format!("/tmp/proj-{i}")),
                        SourceType::Process,
                    ));
            }
            cx.notify();
        });
        cx.run_until_parked();

        // Deleting a recent workspace via AppAction removes it
        let target_id = view.read_with(cx, |shell, _cx| {
            shell.workspace_store().recent_workspaces[0].id
        });
        let deleted = view.update(cx, |shell, cx| {
            shell.dispatch_action(AppAction::DeleteWorkspace(target_id), cx)
        });
        assert!(deleted);
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.workspace_store().recent_workspaces.len(), 9);
        });

        // Opening a recent workspace creates an active GuiSession
        let ws_to_open = view.read_with(cx, |shell, _cx| {
            shell.workspace_store().recent_workspaces[0].clone()
        });
        let opened = view.update(cx, |shell, cx| {
            shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_to_open)), cx)
        });
        assert!(opened);
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.sessions().len(), 1);
            assert_eq!(shell.sessions()[0].session.name, "Project 1");
        });

        // Session-derived field collision toast + stacked toast both surface and dismiss cleanly
        let stacked_id = view.update(cx, |shell, cx| {
            shell.sessions_mut()[0]
                .view
                .warnings
                .sync(1, vec![("payload".to_string(), 3)]);
            let id = shell.toasts_mut().push(
                IconName::Check,
                ToastTone::Success,
                "Saved",
                "Very long toast subtitle that must remain constrained within TOAST_MAX_WIDTH on narrow viewports",
                None,
                ToastDismiss::Custom(1),
            );
            cx.notify();
            id
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let visible = shell.collect_visible_toasts();
            assert_eq!(visible.len(), 2);
            assert_eq!(visible[0].title, "JSON key path collision");
            assert_eq!(visible[1].title, "Saved");
        });

        // Dismiss session warning toast and stacked toast
        let d1 = view.update(cx, |shell, cx| {
            shell.dismiss_toast(
                crate::views::toasts::FIELD_COLLISION_TOAST_ID,
                ToastDismiss::Action("DismissFieldWarnings".to_string()),
                cx,
            )
        });
        let d2 = view.update(cx, |shell, cx| {
            shell.dismiss_toast(stacked_id, ToastDismiss::Custom(1), cx)
        });
        assert!(d1 && d2);
        view.read_with(cx, |shell, _cx| {
            assert!(shell.collect_visible_toasts().is_empty());
        });
    }

    #[gpui::test]
    fn shell_live_clicks_trigger_window_close_and_modal_backdrop_dismiss(cx: &mut TestAppContext) {
        use gpui::{point, Modifiers};

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));
        cx.run_until_parked();

        // Open AboutModal, click modal backdrop at top-left (outside centered 420px dialog), verify dismissal
        view.update(cx, |shell, cx| {
            shell.dispatch_action(AppAction::OpenAboutModal, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.overlays().top(), Some(OverlayLayer::AboutModal));
        });

        cx.simulate_click(point(px(24.0), px(60.0)), Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell.overlays().is_empty(),
                "Clicking modal backdrop must dismiss top overlay"
            );
        });

        // Click Close caption button in the titlebar according to active platform geometry
        let close_pos = view.read_with(cx, |shell, _cx| match shell.platform() {
            WindowControlsPlatform::MacOs => point(px(18.0), px(16.0)),
            WindowControlsPlatform::Windows => point(px(777.0), px(16.0)),
            WindowControlsPlatform::Linux => point(px(780.0), px(16.0)),
        });
        cx.simulate_click(close_pos, Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                shell.should_quit(),
                "Clicking platform Close window control must dispatch AppAction::QuitApp"
            );
        });
    }

    #[gpui::test]
    fn shell_long_workspace_title_does_not_clip_window_controls_at_800x500(
        cx: &mut TestAppContext,
    ) {
        use gpui::{point, Modifiers};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let long_name = "very-long-production-kubernetes-cluster-workspace-name-".repeat(5);
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: String::new(),
            file_path: String::new(),
            working_dir: String::new(),
            capacity: 100,
            display_limit: 50,
        };
        let ws = WorkspaceSession::new(long_name, WorkspaceLocation::local(""), cfg);
        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(GuiSession::new(ws));
            cx.notify();
        });
        cx.run_until_parked();

        let close_pos = view.read_with(cx, |shell, _cx| match shell.platform() {
            WindowControlsPlatform::MacOs => point(px(18.0), px(16.0)),
            WindowControlsPlatform::Windows => point(px(777.0), px(16.0)),
            WindowControlsPlatform::Linux => point(px(780.0), px(16.0)),
        });
        cx.simulate_click(close_pos, Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                shell.should_quit(),
                "Long title on 800x500 window must not push or clip Close window control"
            );
        });
    }

    #[gpui::test]
    fn shell_live_search_typing_autocomplete_history_and_escape_priority(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        view.update(cx, |shell, cx| {
            let mut session = sample_session();
            session.view.search.sync_schema([
                ("level".to_string(), uwu_core_schema::FieldType::Text),
                ("latency".to_string(), uwu_core_schema::FieldType::Number),
            ]);
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Ctrl+F focuses search bar
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.is_search_focused());
            assert_eq!(shell.active_context(), KeyContext::SearchInput);
        });

        // Typing "l" opens schema autocomplete and promotes context to Autocomplete
        cx.simulate_keystrokes("l");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.search_input().text(), "l");
            assert_eq!(shell.active_context(), KeyContext::Autocomplete);
            let ac = &shell
                .active_session()
                .expect("session")
                .view
                .search
                .autocomplete;
            assert!(ac.is_open);
            assert_eq!(ac.suggestions.len(), 2);
        });

        // Down arrow moves selection, Tab confirms "level:" (or "latency:") and stays synced
        cx.simulate_keystrokes("down tab");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let q = &shell.active_session().expect("session").view.search.query;
            assert!(
                q.ends_with(':'),
                "Expected confirmed key ending with ':', got '{q}'"
            );
            assert_eq!(shell.search_input().text(), q.as_str());
        });

        // Push an overlay behind open autocomplete; Escape must close autocomplete first, preserving overlay
        view.update(cx, |shell, cx| {
            shell.overlays_mut().push(OverlayLayer::AboutModal);
            cx.notify();
        });
        cx.run_until_parked();

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert!(!s.view.search.autocomplete.is_open);
            assert_eq!(shell.overlays().top(), Some(OverlayLayer::AboutModal));
            assert!(!shell.should_quit());
        });

        // Second Escape dismisses the AboutModal overlay
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.overlays().is_empty());
            assert!(!shell.should_quit());
        });

        // Ctrl+H toggles history popup; applying history entry syncs query & input
        view.update(cx, |shell, cx| {
            shell
                .active_session_mut()
                .expect("session")
                .view
                .search
                .history
                .record("level:error");
            cx.notify();
        });
        cx.simulate_keystrokes("ctrl-h");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .history
                    .is_open
            );
        });

        // Escape closes history popup without quitting
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .history
                    .is_open
            );
            assert!(!shell.should_quit());
        });

        // Apply history selection & clear history helpers work end-to-end
        let applied = view.update(cx, |shell, cx| {
            shell.apply_history_selection("level:error".to_string(), cx)
        });
        assert!(applied);
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.search_input().text(), "level:error");
            assert_eq!(
                shell.active_session().expect("session").view.search.query,
                "level:error"
            );
        });

        let cleared = view.update(cx, |shell, cx| shell.clear_search_history(cx));
        assert!(cleared);
        view.read_with(cx, |shell, _cx| {
            assert!(shell
                .active_session()
                .expect("session")
                .view
                .search
                .history
                .entries
                .is_empty());
        });
    }

    #[gpui::test]
    fn shell_live_background_spawn_search_updates_results_and_counter_via_arrow_storage(
        cx: &mut TestAppContext,
    ) {
        use crate::views::header::counter::build_log_counter_model;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let session = sample_session();
        let make_evt = |id: u64, msg: &str| LogEvent {
            id,
            timestamp: "2026-12-11 12:00:00".to_string(),
            timestamp_secs: Some(1_765_454_400.0 + id as f64),
            message: msg.to_string(),
            color: LogColor::Default,
            fields: LogFields::default(),
        };
        session.session.engine.push_events(vec![
            make_evt(1, "error auth token expired"),
            make_evt(2, "info auth login ok"),
            make_evt(3, "error billing card declined"),
            make_evt(4, "warn billing retry scheduled"),
        ]);

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // ApplyFilterTerm triggers real background ArrowStorage search without manual drain_events
        view.update(cx, |shell, cx| {
            assert!(
                shell.dispatch_action(AppAction::ApplyFilterTerm("message:error".to_string()), cx)
            );
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert_eq!(s.view.main_tab().total_matched(), 2);
            assert_eq!(s.view.stream(ActiveTab::Filtered).cached_logs.len(), 2);
            let counter = build_log_counter_model(s);
            assert!(counter.is_filtering);
            assert_eq!(counter.text, "2");
        });

        // ExcludeFilterTerm narrows live ArrowStorage results to 1
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(
                AppAction::ExcludeFilterTerm("message:billing".to_string()),
                cx,
            ));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert_eq!(s.view.main_tab().total_matched(), 1);
            assert_eq!(
                s.view.stream(ActiveTab::Filtered).cached_logs[0].message,
                "error auth token expired"
            );
        });

        // ClearQuery spawns unfiltered search returning all 4 logs
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ClearQuery, cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert_eq!(s.view.main_tab().total_matched(), 4);
            assert_eq!(s.view.stream(ActiveTab::Filtered).cached_logs.len(), 4);
            let counter = build_log_counter_model(s);
            assert!(!counter.is_filtering);
            assert_eq!(counter.text, "4");
        });
    }

    #[gpui::test]
    fn shell_clipboard_copy_cut_paste_and_entity_input_handler_ime(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(sample_session());
            cx.notify();
        });
        cx.run_until_parked();

        // FocusSearch focuses search input, selects existing text, and clears focus_requested
        view.update(cx, |shell, cx| {
            let s = shell.active_session_mut().expect("session");
            s.view.search.query = "level:error".to_string();
            s.view.search.focus_requested = true;
            assert!(shell.dispatch_action(AppAction::FocusSearch, cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(shell.is_search_focused());
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .focus_requested,
                "FocusSearch must consume/clear focus_requested"
            );
            assert_eq!(
                shell.search_input().selected_text(),
                Some("level:error"),
                "FocusSearch must select existing query text"
            );
        });

        // Ctrl+C copies selection to GPUI clipboard
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()),
            Some("level:error".to_string())
        );

        // Ctrl+X cuts selection to clipboard and empties input/query
        cx.simulate_keystrokes("ctrl-x");
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()),
            Some("level:error".to_string())
        );
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.search_input().text(), "");
            assert_eq!(
                shell.active_session().expect("session").view.search.query,
                ""
            );
        });

        // Ctrl+V pastes sanitized single-line clipboard content
        cx.write_to_clipboard(ClipboardItem::new_string(
            "service:api\nAND level:warn".to_string(),
        ));
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.search_input().text(), "service:api AND level:warn");
            assert_eq!(
                shell.active_session().expect("session").view.search.query,
                "service:api AND level:warn"
            );
        });

        // Direct EntityInputHandler IME Vietnamese composition & commit
        view.update_in(cx, |shell, window, cx| {
            assert!(shell.accepts_text_input(window, cx));
            shell.search_input_mut().set_text("message:");
            shell.replace_and_mark_text_in_range(None, "loix", None, window, cx);
            assert_eq!(shell.search_input().text(), "message:loix");
            assert_eq!(shell.marked_text_range(window, cx), Some(8..12));

            let mut adjusted = None;
            let sub = shell.text_for_range(8..12, &mut adjusted, window, cx);
            assert_eq!(sub.as_deref(), Some("loix"));
            assert_eq!(adjusted, Some(8..12));

            shell.replace_text_in_range(None, "lỗi", window, cx);
            assert_eq!(shell.search_input().text(), "message:lỗi");
            assert_eq!(shell.marked_text_range(window, cx), None);
            assert_eq!(
                shell.active_session().expect("session").view.search.query,
                "message:lỗi"
            );

            let sel = shell
                .selected_text_range(false, window, cx)
                .expect("UTF16Selection");
            assert_eq!(sel.range, 11..11);

            let bounds = shell
                .search_input_bounds()
                .expect("search input bounds recorded during paint");
            let caret_rect = shell
                .bounds_for_range(8..11, bounds, window, cx)
                .expect("bounds_for_range");
            assert!(caret_rect.size.width > px(0.0));

            let idx_at_left = shell
                .character_index_for_point(
                    point(bounds.left() + px(26.0), bounds.center().y),
                    window,
                    cx,
                )
                .expect("char index");
            assert_eq!(idx_at_left, 0);
        });
    }

    #[gpui::test]
    fn shell_header_800x500_with_active_filter_and_env_status_never_clips_window_controls(
        cx: &mut TestAppContext,
    ) {
        use gpui::{point, Modifiers};
        use uwu_core_workspace::EnvLoadStatus;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        for (platform, close_pt) in [
            (WindowControlsPlatform::Windows, point(px(777.0), px(16.0))),
            (WindowControlsPlatform::Linux, point(px(780.0), px(16.0))),
        ] {
            let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
            cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

            view.update(cx, |shell, cx| {
                shell.set_platform(platform);
                let mut session = sample_session();
                session.session.name =
                    "very-long-production-cluster-name-overflow-check".to_string();
                session.session.env_status = EnvLoadStatus::Loading {
                    started_at: Instant::now(),
                };
                session.view.search.query = "level:error".to_string();
                let qid = session.view.search.active_query_id;
                session.apply_search_results(
                    qid,
                    1500,
                    vec![sample_log(1, "err1"), sample_log(2, "err2")],
                    false,
                );
                shell.sessions_mut().push(session);
                shell.search_input_mut().set_text("level:error");
                cx.notify();
            });
            cx.run_until_parked();

            // Verify search input still has positive visible width and fits inside 800px
            view.read_with(cx, |shell, _cx| {
                let bounds = shell
                    .search_input_bounds()
                    .expect("search input must be painted at 800x500");
                assert!(
                    bounds.size.width >= px(24.0),
                    "Search input should remain usable on {platform:?} at 800x500, got {:?}",
                    bounds.size.width
                );
                assert!(
                    bounds.right() < px(800.0 - platform.controls_total_width()),
                    "Search input right edge ({:?}) must not intrude on window controls",
                    bounds.right()
                );
            });

            // Clicking the Close caption button at exact platform coordinate must trigger QuitApp
            cx.simulate_click(close_pt, Modifiers::default());
            cx.run_until_parked();
            view.read_with(cx, |shell, _cx| {
                assert!(
                    shell.should_quit(),
                    "Close button must remain unclipped & clickable at 800x500 on {platform:?}"
                );
            });
            cx.update(|window, _| window.remove_window());
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn shell_autocomplete_backdrop_does_not_block_header_and_body_click_blurs_search(
        cx: &mut TestAppContext,
    ) {
        use gpui::{point, Modifiers};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        view.update(cx, |shell, cx| {
            let mut session = sample_session();
            session.view.search.sync_schema([
                ("level".to_string(), uwu_core_schema::FieldType::Text),
                ("latency".to_string(), uwu_core_schema::FieldType::Number),
            ]);
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Focus search and type "l" so autocomplete popup opens
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        cx.simulate_keystrokes("l");
        cx.run_until_parked();

        let search_bounds = view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open,
                "Autocomplete must be open after typing 'l'"
            );
            shell
                .search_input_bounds()
                .expect("search input bounds must be recorded")
        });

        // Clicking the Clear button (immediately right of search input) while autocomplete is open
        // must work directly (NOT blocked by autocomplete backdrop!)
        let clear_btn_pt = point(search_bounds.right() + px(13.0), search_bounds.center().y);
        cx.simulate_click(clear_btn_pt, Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                shell.search_input().text().is_empty(),
                "Clear button in header must remain directly clickable while autocomplete popup is open"
            );
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .query
                    .is_empty()
            );
        });

        // Type "l" again to reopen autocomplete, then click the History toggle button (right of Clear)
        cx.simulate_keystrokes("l");
        cx.run_until_parked();
        let search_bounds_2 = view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open
            );
            shell.search_input_bounds().expect("search bounds")
        });
        let history_btn_pt = point(
            search_bounds_2.right() + px(37.0),
            search_bounds_2.center().y,
        );
        cx.simulate_click(history_btn_pt, Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .history
                    .is_open,
                "History button in header must remain clickable while autocomplete popup is open"
            );
        });

        // Clicking workspace body below header dismisses popup AND blurs search focus
        cx.simulate_click(point(px(60.0), px(220.0)), Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert!(!s.view.search.history.is_open);
            assert!(!s.view.search.autocomplete.is_open);
            assert!(
                !shell.is_search_focused(),
                "Clicking workspace body must blur search_focused"
            );
        });

        // Clicking directly inside search input focuses it without blurring, and body click blurs it again
        cx.simulate_click(search_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.is_search_focused());
        });

        cx.simulate_click(point(px(120.0), px(260.0)), Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(!shell.is_search_focused());
        });
    }

    fn make_stage3_log(id: u64, level: &str, msg: &str) -> uwu_core_schema::LogEvent {
        let mut fields = uwu_core_schema::LogFields::default();
        fields.insert("level".to_string(), serde_json::json!(level));
        fields.insert("service".to_string(), serde_json::json!("payments"));
        uwu_core_schema::LogEvent {
            id,
            timestamp: format!("2026-12-11 14:00:{:02}", id % 60),
            timestamp_secs: Some(1_765_461_600.0 + id as f64),
            message: msg.to_string(),
            color: if level == "ERROR" {
                uwu_core_schema::LogColor::Red
            } else {
                uwu_core_schema::LogColor::Default
            },
            fields,
        }
    }

    #[gpui::test]
    fn stage3_100k_ansi_virtualization_renders_only_visible_window_within_frame_budget(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let long_ansi = format!("\x1b[33mWARN\x1b[0m {}", "ansi_chunk_".repeat(40));
        let mut session = sample_session();
        let sid = session.session.id;
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=100_000)
            .map(|id| make_stage3_log(id, "WARN", &long_ansi))
            .collect();
        session.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = false;

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Trigger a subsequent frame and verify uniform_list only materialized visible rows
        let start = Instant::now();
        view.update(cx, |shell, cx| {
            let _ = shell.dispatch_action(AppAction::PageDown, cx);
        });
        cx.run_until_parked();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

        view.read_with(cx, |shell, _cx| {
            let scroll = shell
                .table_scroll_state(sid)
                .expect("table scroll state must exist for active session");
            let range = scroll
                .tab(ActiveTab::Filtered)
                .last_visible_range
                .get()
                .expect("uniform_list must have recorded visible range");
            let rendered_count = range.1.saturating_sub(range.0);
            assert!(
                rendered_count > 0 && rendered_count < 100,
                "Expected O(visible) rows (< 100), got {rendered_count} for 100k dataset"
            );
            assert!(
                elapsed_ms < 250.0,
                "100k virtualized table re-render took {elapsed_ms:.2}ms"
            );
        });
    }

    #[gpui::test]
    fn stage3_per_session_scroll_and_column_isolation_h3_4(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let mut session_a = sample_session();
        session_a.session.name = "SessionA".to_string();
        let sid_a = session_a.session.id;
        session_a
            .view
            .shared
            .columns
            .set_column_width("message", 1200.0);
        session_a.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=200)
            .map(|id| make_stage3_log(id, "INFO", &format!("session A row {id}")))
            .collect();

        let mut session_b = sample_session();
        session_b.session.name = "SessionB".to_string();
        let sid_b = session_b.session.id;
        session_b.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=200)
            .map(|id| make_stage3_log(id, "ERROR", &format!("session B row {id}")))
            .collect();

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session_a);
            shell.sessions_mut().push(session_b);
            cx.notify();
        });
        cx.run_until_parked();

        // Mutate SessionA: horizontal scroll, unlatch, scroll to top, resize & reorder columns
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::Unlatch, cx));
            assert!(shell.dispatch_action(AppAction::ScrollToTop, cx));
            assert!(shell.dispatch_action(AppAction::ScrollTableRight, cx));
            assert!(shell.dispatch_action(AppAction::ScrollTableRight, cx));
            let s = shell.active_session_mut().expect("session A");
            s.view.shared.columns.set_column_width("timestamp", 260.0);
            s.view.shared.columns.move_column("level", "timestamp");
            cx.notify();
        });
        cx.run_until_parked();

        // Switch to SessionB -> must remain completely isolated from SessionA mutations
        view.update(cx, |shell, cx| {
            assert!(shell.switch_active_session(1, cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let b = shell.active_session().expect("session B");
            assert_eq!(b.session.id, sid_b);
            assert!(b.view.stream(ActiveTab::Filtered).is_auto_scroll);
            assert_eq!(b.view.tab_or_main(ActiveTab::Filtered).hscroll_offset, 0.0);
            let b_cols: Vec<(&str, f32)> = b
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .map(|c| (c.name.as_str(), c.width))
                .collect();
            assert_eq!(b_cols[0].0, "timestamp");
            assert_eq!(b_cols[0].1, 150.0);
            assert_eq!(b_cols[1].0, "level");
        });

        // Switch back to SessionA -> must preserve all SessionA scroll & column state
        view.update(cx, |shell, cx| {
            assert!(shell.switch_active_session(0, cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let a = shell.active_session().expect("session A");
            assert_eq!(a.session.id, sid_a);
            assert!(!a.view.stream(ActiveTab::Filtered).is_auto_scroll);
            assert!(
                a.view.tab_or_main(ActiveTab::Filtered).hscroll_offset > 0.0,
                "SessionA horizontal scroll offset must survive session switch"
            );
            let a_cols: Vec<(&str, f32)> = a
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .map(|c| (c.name.as_str(), c.width))
                .collect();
            assert_eq!(a_cols[0].0, "level");
            assert_eq!(a_cols[1].0, "timestamp");
            assert_eq!(a_cols[1].1, 260.0);
        });
    }

    #[gpui::test]
    fn stage3_interactive_row_click_right_click_context_menu_and_wheel_unlatch(
        cx: &mut TestAppContext,
    ) {
        use gpui::{Modifiers, ScrollDelta};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        // First test non-overflowing table (3 rows): wheel-up must NOT unlatch
        let mut small_session = sample_session();
        small_session
            .view
            .stream_mut(ActiveTab::Filtered)
            .cached_logs = (1..=3)
            .map(|id| make_stage3_log(id, "INFO", &format!("small row {id}")))
            .collect();
        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(small_session);
            cx.notify();
        });
        cx.run_until_parked();

        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(
                &ScrollEvent {
                    position: point(px(200.0), px(120.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(40.0))),
                    modifiers: Modifiers::default(),
                    ..Default::default()
                },
                cx,
            );
        });
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel-up without vertical overflow must NOT unlatch live stream"
            );
        });

        // Now populate 120 rows (overflowing 500px viewport)
        view.update(cx, |shell, cx| {
            let s = shell.active_session_mut().expect("session");
            s.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=120)
                .map(|id| make_stage3_log(id, "INFO", &format!("overflow row {id}")))
                .collect();
            s.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = true;
            cx.notify();
        });
        cx.run_until_parked();

        // Wheel-up on overflowing table MUST unlatch
        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(
                &ScrollEvent {
                    position: point(px(200.0), px(150.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(44.0))),
                    modifiers: Modifiers::default(),
                    ..Default::default()
                },
                cx,
            );
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel-up on overflowing table must unlatch live stream"
            );
        });

        // Left-click a rendered row inside the table body -> selects log
        let row_pt = point(px(220.0), px(100.0));
        cx.simulate_click(row_pt, Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let selected = shell
                .active_session()
                .expect("session")
                .view
                .stream(ActiveTab::Filtered)
                .selected_log
                .as_ref();
            assert!(
                selected.is_some(),
                "Left-clicking a rendered table row must select that LogEvent"
            );
        });

        // Right-click a rendered cell -> opens cell context menu, then Escape dismisses it
        cx.simulate_mouse_down(row_pt, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(row_pt, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let menu = shell
                .open_cell_context_menu()
                .expect("Right-clicking a table cell must open cell context menu");
            assert!(!menu.col_name.is_empty());
            assert!(menu.event_id >= 1);
        });

        assert!(view.update(cx, |shell, cx| {
            shell.dispatch_action(AppAction::DismissTopLayer, cx)
        }));
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell.open_cell_context_menu().is_none(),
                "DismissTopLayer must close open cell context menu"
            );
        });
    }

    #[gpui::test]
    fn stage3_real_off_thread_reverse_pagination_prepends_from_arrow_storage(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let mut session = sample_session();
        let all_logs: Vec<_> = (1..=100)
            .map(|id| make_stage3_log(id, "INFO", &format!("stored log {id}")))
            .collect();
        session.session.engine.push_events(all_logs.clone());

        // Seed viewport with newest 20 logs (id 81..=100), paused
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = all_logs[80..].to_vec();
        session.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = false;

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Trigger off-thread LoadOlderLogs(30) and assert duplicate in-flight guard returns false
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::LoadOlderLogs(30), cx));
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_loading_older
            );
            assert!(
                !shell.dispatch_action(AppAction::LoadOlderLogs(30), cx),
                "Duplicate in-flight LoadOlderLogs must be ignored while is_loading_older == true"
            );
        });

        // Allow GPUI background executor + Tokio event bridge to complete real ArrowStorage query
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let stream = shell
                .active_session()
                .expect("session")
                .view
                .stream(ActiveTab::Filtered);
            assert!(!stream.is_loading_older);
            assert!(!stream.reached_oldest);
            assert_eq!(stream.cached_logs.len(), 50);
            assert_eq!(stream.cached_logs.first().map(|e| e.id), Some(51));
            assert_eq!(stream.cached_logs.last().map(|e| e.id), Some(100));
            // Verify strict monotonic ordering with zero duplicate IDs
            assert!(stream.cached_logs.windows(2).all(|w| w[0].id < w[1].id));
        });
    }

    #[gpui::test]
    fn stage3_interactive_column_resize_and_drag_reorder_updates_state_and_animation(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let mut session = sample_session();
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = vec![
            make_stage3_log(1, "INFO", "hello resize"),
            make_stage3_log(2, "ERROR", "hello reorder"),
        ];
        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // 1. Resize "timestamp" narrower than min -> clamped to 130.0, then wider -> 220.0
        view.update(cx, |shell, cx| {
            shell.begin_column_resize("timestamp".to_string(), 150.0, 150.0, cx);
            shell.update_pointer_drag(50.0, 45.0, cx);
        });
        view.read_with(cx, |shell, _cx| {
            let ts_w = shell
                .active_session()
                .expect("s")
                .view
                .shared
                .columns
                .columns
                .iter()
                .find(|c| c.name == "timestamp")
                .map(|c| c.width);
            assert_eq!(ts_w, Some(130.0));
        });

        view.update(cx, |shell, cx| {
            shell.update_pointer_drag(220.0, 45.0, cx);
            shell.end_pointer_drag(cx);
        });
        view.read_with(cx, |shell, _cx| {
            let ts_w = shell
                .active_session()
                .expect("s")
                .view
                .shared
                .columns
                .columns
                .iter()
                .find(|c| c.name == "timestamp")
                .map(|c| c.width);
            assert_eq!(ts_w, Some(220.0));
        });

        // 2. Drag-reorder "level" onto "timestamp" (pointer_x = 40.0 inside timestamp span 0..220)
        view.update(cx, |shell, cx| {
            shell.begin_header_drag("level".to_string(), 60.0, 240.0, cx);
            shell.update_pointer_drag(40.0, 45.0, cx);
            shell.end_pointer_drag(cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let cols = &shell.active_session().expect("s").view.shared.columns;
            let names: Vec<&str> = cols
                .columns
                .iter()
                .filter(|c| c.visible)
                .map(|c| c.name.as_str())
                .collect();
            assert_eq!(names, vec!["level", "timestamp", "message"]);
            assert!(cols.layout_version >= 1);
        });
    }

    #[gpui::test]
    fn stage3_modal_context_menu_and_search_popup_occlude_table_scroll_wheel(
        cx: &mut TestAppContext,
    ) {
        use gpui::{Modifiers, ScrollDelta};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let mut session = sample_session();
        let sid = session.session.id;
        session
            .view
            .shared
            .columns
            .set_column_width("message", 1200.0);
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=150)
            .map(|id| make_stage3_log(id, "INFO", &format!("occlude row {id}")))
            .collect();
        session.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = true;

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        let wheel_up = ScrollEvent {
            position: point(px(300.0), px(220.0)),
            delta: ScrollDelta::Pixels(point(px(-40.0), px(66.0))),
            modifiers: Modifiers::default(),
            ..Default::default()
        };

        // 1. Open modal overlay -> neither GPUI simulated wheel nor direct handler may unlatch or scroll
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
        });
        cx.run_until_parked();

        let baseline_v = view.read_with(cx, |shell, _cx| {
            shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered)
                .vertical_offset_px()
        });

        cx.simulate_event(wheel_up.clone());
        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(&wheel_up, cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert!(
                s.view.stream(ActiveTab::Filtered).is_auto_scroll,
                "Wheel over open modal overlay must NOT unlatch live stream"
            );
            let st = shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered);
            assert_eq!(st.h_scroll_offset, 0.0);
            assert!((st.vertical_offset_px() - baseline_v).abs() < 0.5);
        });

        // Close modal
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
        });
        cx.run_until_parked();

        // 2. Open cell context menu -> wheel must NOT unlatch or scroll
        view.update(cx, |shell, cx| {
            shell.open_cell_context_menu_at(
                OpenCellContextMenu {
                    event_id: 100,
                    col_name: "message".to_string(),
                    raw_cell_val: "occlude row 100".to_string(),
                    is_row_highlighted: false,
                    is_raw_tab: false,
                    anchor_x: 240.0,
                    anchor_y: 180.0,
                },
                cx,
            );
        });
        cx.run_until_parked();

        cx.simulate_event(wheel_up.clone());
        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(&wheel_up, cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("session");
            assert!(
                s.view.stream(ActiveTab::Filtered).is_auto_scroll,
                "Wheel over open cell context menu must NOT unlatch live stream"
            );
            let st = shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered);
            assert_eq!(st.h_scroll_offset, 0.0);
            assert!((st.vertical_offset_px() - baseline_v).abs() < 0.5);
        });

        // Close cell context menu
        view.update(cx, |shell, cx| {
            assert!(shell.close_cell_context_menu(cx));
        });
        cx.run_until_parked();

        // 3. Open search history popup -> wheel must NOT unlatch or scroll
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleSearchHistory, cx));
        });
        cx.run_until_parked();

        cx.simulate_event(wheel_up.clone());
        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(&wheel_up, cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel while search history popup is open must NOT unlatch live stream"
            );
        });

        // Dismiss history popup -> now wheel-up MUST unlatch the overflowing table
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
        });
        cx.run_until_parked();

        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(&wheel_up, cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel-up after closing all overlays/popups must unlatch overflowing table"
            );
        });
    }

    #[gpui::test]
    fn stage3_column_reorder_animation_prunes_and_stays_aligned_after_hscroll_and_resize(
        cx: &mut TestAppContext,
    ) {
        use crate::views::table::header::compute_header_anim_offset_x;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        let handle = cx.window_handle();
        cx.simulate_window_resize(handle, size(px(800.0), px(500.0)));

        let mut session = sample_session();
        session
            .view
            .shared
            .columns
            .set_column_width("message", 1200.0);
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=10)
            .map(|id| make_stage3_log(id, "INFO", &format!("anim align row {id}")))
            .collect();

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // 1. Trigger column reorder ("level" -> before "timestamp")
        view.update(cx, |shell, cx| {
            shell.begin_header_drag("level".to_string(), 60.0, 170.0, cx);
            shell.update_pointer_drag(30.0, 45.0, cx);
            shell.end_pointer_drag(cx);
        });
        cx.run_until_parked();

        // Animation must be active immediately after reorder and have scheduled a frame callback
        view.read_with(cx, |shell, _cx| {
            let cols = &shell.active_session().expect("s").view.shared.columns;
            assert!(
                cols.table_animations.has_active_animations(Instant::now()),
                "Column reorder must start active MoveAnimationManager transitions"
            );
        });

        // Wait past the 180ms default animation duration and drive the scheduled animation frame
        std::thread::sleep(std::time::Duration::from_millis(210));
        let ran = cx
            .update_window(handle, |_, window, cx| window.simulate_next_frame(cx))
            .expect("simulate_next_frame");
        assert!(
            ran >= 1,
            "Active column reorder animation must schedule window.request_animation_frame()"
        );
        cx.run_until_parked();

        // Finished animations must be pruned by update_step(now) and yield 0.0 offset after h-scroll
        view.update(cx, |shell, cx| {
            let cols = &mut shell.active_session_mut().expect("s").view.shared.columns;
            let now = Instant::now();
            assert!(
                !cols.table_animations.has_active_animations(now),
                "Finished column reorder animations must be pruned on render"
            );
            assert!(
                !cols.table_animations.update_step(now),
                "No stale finished entries should remain in table_animations"
            );
            assert!(shell.dispatch_action(AppAction::ScrollTableRight, cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("s");
            let h = s.view.tab_or_main(ActiveTab::Filtered).hscroll_offset;
            assert!(h > 0.0);
            let cols = &s.view.shared.columns;
            let now = Instant::now();
            assert_eq!(
                compute_header_anim_offset_x(cols, "level", -h, 60.0, now),
                0.0,
                "Reordered header must never freeze at stale anim.to after horizontal scroll"
            );
            assert_eq!(
                compute_header_anim_offset_x(cols, "timestamp", 60.0 - h, 150.0, now),
                0.0
            );
        });

        // 2. Reorder again and immediately h-scroll + resize while animation is still in-flight ->
        //    must reset table_animations so headers stay 100% aligned with body cells.
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ScrollTableLeftMost, cx));
        });
        cx.run_until_parked();

        view.update(cx, |shell, cx| {
            shell.begin_header_drag("timestamp".to_string(), 150.0, 120.0, cx);
            shell.update_pointer_drag(10.0, 45.0, cx);
            shell.end_pointer_drag(cx);
        });
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("s")
                    .view
                    .shared
                    .columns
                    .table_animations
                    .has_active_animations(Instant::now()),
                "Second reorder must start active animations"
            );
        });

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ScrollTableRight, cx));
        });
        view.read_with(cx, |shell, _cx| {
            let cols = &shell.active_session().expect("s").view.shared.columns;
            assert!(
                !cols.table_animations.has_active_animations(Instant::now()),
                "Horizontal scroll must reset active reorder animations to preserve header/body alignment"
            );
        });

        // Start reorder again and immediately resize a column -> must also reset animations
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ScrollTableLeftMost, cx));
            shell.begin_header_drag("level".to_string(), 60.0, 180.0, cx);
            shell.update_pointer_drag(10.0, 45.0, cx);
            shell.end_pointer_drag(cx);
            shell.begin_column_resize("timestamp".to_string(), 150.0, 210.0, cx);
            shell.update_pointer_drag(260.0, 45.0, cx);
            shell.end_pointer_drag(cx);
        });
        view.read_with(cx, |shell, _cx| {
            let cols = &shell.active_session().expect("s").view.shared.columns;
            assert!(
                !cols.table_animations.has_active_animations(Instant::now()),
                "Column resize must reset active reorder animations to keep header aligned"
            );
        });
    }

    #[gpui::test]
    fn stage3_reverse_pagination_triggers_via_scroll_to_top_page_up_navigate_up_scrollbar_and_autoscroll(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let all_logs: Vec<_> = (1..=100)
            .map(|id| make_stage3_log(id, "INFO", &format!("paginated row {id}")))
            .collect();

        let mut session = sample_session();
        let sid = session.session.id;
        session.session.engine.push_events(all_logs.clone());
        // Seed viewport with newest 20 logs (id 81..=100), live at bottom
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = all_logs[80..].to_vec();
        session.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = true;

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // 1. ScrollToTop -> reaches row 0 (<= 2), unlatches, and triggers off-thread reverse pagination
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ScrollToTop, cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert!(!st.is_auto_scroll);
            assert!(!st.is_loading_older);
            assert!(st.reached_oldest);
            assert_eq!(st.cached_logs.len(), 100);
            assert_eq!(st.cached_logs.first().map(|e| e.id), Some(1));
        });

        // Guard: calling ScrollToTop again when reached_oldest == true must NOT re-trigger
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ScrollToTop, cx));
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert_eq!(st.cached_logs.len(), 100);
            assert!(!st.is_loading_older);
        });

        // Helper to reset viewport to newest 20 logs (id 81..=100)
        let reset_viewport = |shell: &mut GpuiShellRoot, first_vis: Option<usize>, live: bool| {
            let s = shell.active_session_mut().expect("s");
            let st = s.view.stream_mut(ActiveTab::Filtered);
            st.cached_logs = all_logs[80..].to_vec();
            st.reached_oldest = false;
            st.is_loading_older = false;
            st.is_auto_scroll = live;
            st.first_visible_row = first_vis;
            st.pending_scroll = None;
            st.selected_log = None;
            s.view.shared.inspector.selected_log = None;
        };

        // 2. PageUp from row 12 -> lands at row 0 (<= 2) -> triggers reverse pagination
        view.update(cx, |shell, cx| {
            reset_viewport(shell, Some(12), false);
            assert!(shell.dispatch_action(AppAction::PageUp, cx));
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert_eq!(
                st.cached_logs.len(),
                100,
                "PageUp reaching row <= 2 must trigger reverse pagination"
            );
        });

        // 3. NavigateUp from row 4 -> lands at row 0 (<= 2) -> triggers reverse pagination
        view.update(cx, |shell, cx| {
            reset_viewport(shell, Some(4), false);
            assert!(shell.dispatch_action(AppAction::NavigateUp, cx));
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert_eq!(
                st.cached_logs.len(),
                100,
                "NavigateUp reaching row <= 2 must trigger reverse pagination"
            );
        });

        // 4. Vertical scrollbar jump to top (ratio 0.0) -> triggers reverse pagination
        view.update(cx, |shell, cx| {
            reset_viewport(shell, Some(15), true);
            shell.jump_vertical_scrollbar(0.0, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert_eq!(
                st.cached_logs.len(),
                100,
                "Vertical scrollbar jump to top must trigger reverse pagination"
            );
        });

        // 5. Upward autoscroll reaching top (row <= 2) -> triggers reverse pagination
        view.update(cx, |shell, cx| {
            reset_viewport(shell, Some(10), true);
            if let Some(st) = shell.table_scroll_state(sid) {
                let base = st
                    .tab(ActiveTab::Filtered)
                    .list_handle
                    .0
                    .borrow()
                    .base_handle
                    .clone();
                base.set_offset(point(px(0.0), px(-44.0)));
            }
            shell.toggle_middle_autoscroll(300.0, 300.0, cx);
            // Move pointer far upward so autoscroll scrolls to offset 0 (row 0)
            shell.update_pointer_drag(300.0, 50.0, cx);
            shell.cancel_autoscroll(cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert_eq!(
                st.cached_logs.len(),
                100,
                "Upward autoscroll reaching row <= 2 must trigger reverse pagination"
            );
        });
    }

    #[gpui::test]
    fn stage3_scrollbar_origin_offset_hscroll_clamp_and_continuous_autoscroll_cancellation(
        cx: &mut TestAppContext,
    ) {
        use crate::views::table::autoscroll_local_origin;
        use gpui::{Modifiers, ScrollDelta};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        let handle = cx.window_handle();
        cx.simulate_window_resize(handle, size(px(800.0), px(500.0)));

        let mut session = sample_session();
        let sid = session.session.id;
        session
            .view
            .shared
            .columns
            .set_column_width("message", 1200.0);
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=200)
            .map(|id| make_stage3_log(id, "INFO", &format!("scroll clamp row {id}")))
            .collect();
        session.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = true;

        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // 1. Verify painted vertical scrollbar track & body bounds include the >=58px header offset
        let (vsb_bounds, body_bounds, expected_max_h) = view.read_with(cx, |shell, _cx| {
            let s = shell.active_session().expect("s");
            let visible_cols: Vec<_> = s
                .view
                .shared
                .columns
                .columns
                .iter()
                .filter(|c| c.visible)
                .cloned()
                .collect();
            let total_w = total_visible_columns_width(&visible_cols);
            let st = shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered);
            let vsb = st
                .vscrollbar_bounds
                .get()
                .expect("vscrollbar_bounds must be captured via on_children_prepainted");
            let body = st
                .body_bounds
                .get()
                .expect("body_bounds must be captured via on_children_prepainted");
            let vw = st.viewport_width_px(800.0);
            (vsb, body, (total_w - vw).max(0.0))
        });
        assert!(
            f32::from(vsb_bounds.origin.y) >= 50.0,
            "vscrollbar origin.y ({:?}) must reflect header + column header offset",
            vsb_bounds.origin.y
        );
        assert!(
            f32::from(body_bounds.origin.y) >= 50.0,
            "body_bounds origin.y ({:?}) must reflect header + column header offset",
            body_bounds.origin.y
        );

        // Verify autoscroll local origin subtracts body_bounds.origin
        let (local_x, local_y) = autoscroll_local_origin(300.0, 260.0, Some(body_bounds));
        assert!((local_x - (300.0 - f32::from(body_bounds.origin.x))).abs() < 0.01);
        assert!((local_y - (260.0 - f32::from(body_bounds.origin.y))).abs() < 0.01);

        // Click at the very top of the vertical scrollbar track -> must jump to row 0 (NOT offset by 58-84px!)
        let top_track_pt = point(vsb_bounds.origin.x + px(3.0), vsb_bounds.origin.y + px(1.0));
        cx.simulate_click(top_track_pt, Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let st = shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered);
            assert!(
                !st.is_auto_scroll,
                "Clicking top of vertical scrollbar must unlatch"
            );
            assert!(
                st.first_visible_row.unwrap_or(99) <= 1,
                "Clicking top of vertical scrollbar (y={:?}) must land near row 0, got {:?}",
                top_track_pt.y,
                st.first_visible_row
            );
        });

        // 2. Horizontal scroll must clamp strictly to (total_w - viewport_w).max(0.0), NOT total_w
        view.update(cx, |shell, cx| {
            for _ in 0..30 {
                assert!(shell.dispatch_action(AppAction::ScrollTableRight, cx));
            }
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            let h = shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered)
                .h_scroll_offset;
            assert!(
                (h - expected_max_h).abs() < 1.0,
                "h_scroll_offset ({h}) must clamp to (total_w - viewport_w) = {expected_max_h}"
            );
        });

        // 3. Continuous click-toggled autoscroll advances across animation frames WITHOUT MouseMoveEvent
        view.update(cx, |shell, cx| {
            shell.jump_vertical_scrollbar(0.0, cx);
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            // Release middle button with 0 displacement -> stays active in click-toggle mode
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active());
            // Move pointer below anchor once so velocity > 0 downward
            shell.update_pointer_drag(300.0, 280.0, cx);
        });
        cx.run_until_parked();

        let v_after_move = view.read_with(cx, |shell, _cx| {
            shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered)
                .vertical_offset_px()
        });
        assert!(
            v_after_move > 0.0,
            "Initial autoscroll pointer displacement must scroll downward"
        );

        // Advance two animation frames WITHOUT any new MouseMoveEvent -> must keep scrolling!
        let frames_1 = cx
            .update_window(handle, |_, window, cx| window.simulate_next_frame(cx))
            .expect("frame 1");
        assert!(frames_1 >= 1);
        cx.run_until_parked();
        let v_after_frame1 = view.read_with(cx, |shell, _cx| {
            shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered)
                .vertical_offset_px()
        });
        assert!(
            v_after_frame1 > v_after_move,
            "Active autoscroll must continue scrolling on animation frame 1 ({v_after_frame1} > {v_after_move})"
        );

        let frames_2 = cx
            .update_window(handle, |_, window, cx| window.simulate_next_frame(cx))
            .expect("frame 2");
        assert!(frames_2 >= 1);
        cx.run_until_parked();
        let v_after_frame2 = view.read_with(cx, |shell, _cx| {
            shell
                .table_scroll_state(sid)
                .expect("scroll")
                .tab(ActiveTab::Filtered)
                .vertical_offset_px()
        });
        assert!(
            v_after_frame2 > v_after_frame1,
            "Active autoscroll must continue scrolling on animation frame 2 ({v_after_frame2} > {v_after_frame1})"
        );

        // 4. Click-toggled autoscroll cancels on Escape (DismissTopLayer)
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert!(
                !shell.is_autoscroll_active(),
                "DismissTopLayer (Escape) must cancel click-toggled autoscroll"
            );
        });

        // 5. Click-toggled autoscroll cancels on scroll wheel
        view.update(cx, |shell, cx| {
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active());
            shell.handle_table_scroll_wheel(
                &ScrollEvent {
                    position: point(px(300.0), px(200.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(22.0))),
                    modifiers: Modifiers::default(),
                    ..Default::default()
                },
                cx,
            );
            assert!(
                !shell.is_autoscroll_active(),
                "Scroll wheel must cancel click-toggled autoscroll"
            );
        });

        // 6. Click-toggled autoscroll cancels on left-click
        view.update(cx, |shell, cx| {
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active());
        });
        cx.run_until_parked();
        cx.simulate_mouse_down(
            point(px(220.0), px(150.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(220.0), px(150.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell.is_autoscroll_active(),
                "Left-click must cancel click-toggled autoscroll"
            );
        });

        // 7. Click-toggled autoscroll cancels on right-click
        view.update(cx, |shell, cx| {
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active());
        });
        cx.run_until_parked();
        cx.simulate_mouse_down(
            point(px(220.0), px(150.0)),
            MouseButton::Right,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(220.0), px(150.0)),
            MouseButton::Right,
            Modifiers::default(),
        );
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell.is_autoscroll_active(),
                "Right-click must cancel click-toggled autoscroll"
            );
        });
    }

    #[gpui::test]
    fn stage4_theme_submenu_hover_preview_restores_on_escape_and_commits_on_click(
        cx: &mut gpui::TestAppContext,
    ) {
        let _guard = uwu_ui_core::theme::THEME_TEST_MUTEX
            .lock()
            .expect("theme mutex");
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx));
            assert!(shell.dispatch_action(AppAction::ToggleMainMenu, cx));
            shell.overlays_mut().push(OverlayLayer::ThemeSubmenu);

            assert!(shell.begin_theme_hover_preview("one-dark", cx));
            assert_eq!(shell.theme().id, "one-dark");
            assert!(shell.begin_theme_hover_preview("tokyo-night", cx));
            assert_eq!(shell.theme().id, "tokyo-night");
            assert_eq!(
                shell.theme_preview().original_theme_id.as_deref(),
                Some("nord-dimmed")
            );
        });
        cx.run_until_parked();

        // First Escape pops ThemeSubmenu and restores original theme
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert_eq!(shell.overlays().top(), Some(OverlayLayer::MainMenu));
            assert_eq!(shell.theme().id, "nord-dimmed");
            assert!(shell.theme_preview().original_theme_id.is_none());

            // Hover & click commit persists the new theme and closes both menus
            shell.overlays_mut().push(OverlayLayer::ThemeSubmenu);
            assert!(shell.begin_theme_hover_preview("catppuccin-mocha", cx));
            assert!(shell.commit_theme_selection("catppuccin-mocha", cx));
            assert_eq!(shell.theme().id, "catppuccin-mocha");
            assert!(shell.overlays().is_empty());
            assert_eq!(
                shell.workspace_store().active_theme.as_deref(),
                Some("catppuccin-mocha")
            );
            // Restore default theme for subsequent tests
            assert!(shell.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx));
        });
    }

    #[gpui::test]
    fn stage4_detail_inspector_field_menu_escape_priority_and_rendering(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "detail-ws",
            WorkspaceLocation::local("/tmp/stage4-detail-ws"),
            uwu_core_workspace::SourceType::Process,
        );
        let mut fields = uwu_core_schema::LogFields::new();
        fields.insert("timestamp", serde_json::json!("2026-04-01T12:00:00Z"));
        fields.insert("level", serde_json::json!("ERROR"));
        fields.insert("message", serde_json::json!("\x1b[31mboom\x1b[0m"));
        fields.insert("service", serde_json::json!("billing"));
        fields.insert("nullable", serde_json::Value::Null);
        let mut ev = uwu_core_schema::LogEvent::new(
            "2026-04-01T12:00:00Z",
            uwu_core_schema::LogColor::Red,
            "\x1b[31mboom\x1b[0m",
            fields,
        );
        ev.id = 88;

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::SelectLog(Some(Box::new(ev))), cx));
            shell.open_field_context_menu_at(
                OpenFieldContextMenu {
                    key: "service".to_string(),
                    value: "billing".to_string(),
                    anchor_x: 720.0,
                    anchor_y: 260.0,
                },
                cx,
            );
        });
        cx.run_until_parked();

        // First Escape closes field context menu only; selected log remains open
        view.update(cx, |shell, cx| {
            assert!(shell.open_field_context_menu().is_some());
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert!(shell.open_field_context_menu().is_none());
            assert_eq!(
                shell
                    .active_session()
                    .and_then(|s| s.view.shared.inspector.selected_log.as_ref())
                    .map(|e| e.id),
                Some(88)
            );

            // Second Escape closes selected log when no overlay/popup/search focus is active
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert!(shell
                .active_session()
                .and_then(|s| s.view.shared.inspector.selected_log.as_ref())
                .is_none());
        });
    }

    #[gpui::test]
    fn stage4_project_picker_search_and_docker_project_group_close(cx: &mut gpui::TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let local_ws = Workspace::new(
            "standalone",
            WorkspaceLocation::local("/tmp/stage4-standalone"),
            uwu_core_workspace::SourceType::Process,
        );
        let mut web_opts =
            uwu_core_workspace::DockerConnectionOptions::new("stack-web", "/workspaces/stack")
                .with_compose_project("stack-proj")
                .with_compose_service("web");
        web_opts.is_devcontainer = true;
        let web_ws = Workspace::new(
            "stack",
            WorkspaceLocation::remote(web_opts),
            uwu_core_workspace::SourceType::Process,
        );
        let mut db_opts =
            uwu_core_workspace::DockerConnectionOptions::new("stack-db", "/workspaces/stack")
                .with_compose_project("stack-proj")
                .with_compose_service("db")
                .with_follow_container_logs(true);
        db_opts.is_devcontainer = true;
        let db_ws = Workspace::new(
            "stack",
            WorkspaceLocation::remote(db_opts),
            uwu_core_workspace::SourceType::Process,
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(local_ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(web_ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenContainerLogSession(Box::new(db_ws)), cx));
            assert_eq!(shell.sessions().len(), 3);

            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
            shell.set_project_picker_query("stack", cx);
            assert_eq!(shell.project_picker_query(), "stack");
        });
        cx.run_until_parked();

        // Closing one Docker container session while ProjectPicker is open closes entire Docker project group
        view.update(cx, |shell, cx| {
            let docker_idx = shell
                .sessions()
                .iter()
                .position(|s| s.session.name == "stack")
                .expect("docker session index");
            assert!(shell.dispatch_action(AppAction::CloseSession(docker_idx), cx));
            assert_eq!(shell.sessions().len(), 1);
            assert_eq!(
                shell.active_session().map(|s| s.session.name.as_str()),
                Some("standalone")
            );

            // Dismissing ProjectPicker clears search query
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert!(!shell.overlays().is_open(OverlayLayer::ProjectPicker));
            assert!(shell.project_picker_query().is_empty());
        });
    }

    #[gpui::test]
    fn stage4_source_switcher_docker_pill_and_popup_rendering(cx: &mut gpui::TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let web_opts =
            uwu_core_workspace::DockerConnectionOptions::new("demo-web", "/workspaces/demo")
                .with_compose_project("demo-proj")
                .with_compose_service("web");
        let web_ws = Workspace::new(
            "demo",
            WorkspaceLocation::remote(web_opts),
            uwu_core_workspace::SourceType::Process,
        );
        let db_opts =
            uwu_core_workspace::DockerConnectionOptions::new("demo-db", "/workspaces/demo")
                .with_compose_project("demo-proj")
                .with_compose_service("db")
                .with_follow_container_logs(true);
        let db_ws = Workspace::new(
            "demo",
            WorkspaceLocation::remote(db_opts),
            uwu_core_workspace::SourceType::Process,
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(web_ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenContainerLogSession(Box::new(db_ws)), cx));
            // Pre-seed scan state so headless test renders switcher deterministically
            shell.source_switcher_state.loaded = Some(Vec::new());
            assert!(shell.dispatch_action(AppAction::ToggleSourceSwitcher, cx));
            assert!(shell.overlays().is_open(OverlayLayer::SourceSwitcher));
            assert_eq!(shell.build_active_container_sessions().len(), 2);
        });
        cx.run_until_parked();

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::CloseSourceSwitcher, cx));
            assert!(!shell.overlays().is_open(OverlayLayer::SourceSwitcher));
            assert!(shell.source_switcher_state().loaded.is_none());
        });
    }

    #[gpui::test]
    fn stage4_project_picker_trailing_buttons_fire_exact_actions_via_simulated_click(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::Modifiers;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1024.0), px(720.0)));

        let ws_alpha = Workspace::new(
            "alpha",
            WorkspaceLocation::local("/tmp/stage4-click-alpha"),
            uwu_core_workspace::SourceType::Process,
        );
        let ws_beta = Workspace::new(
            "beta",
            WorkspaceLocation::local("/tmp/stage4-click-beta"),
            uwu_core_workspace::SourceType::Process,
        );
        let ws_gamma = Workspace::new(
            "gamma",
            WorkspaceLocation::local("/tmp/stage4-click-gamma"),
            uwu_core_workspace::SourceType::Process,
        );
        let ws_delta = Workspace::new(
            "delta",
            WorkspaceLocation::local("/tmp/stage4-click-delta"),
            uwu_core_workspace::SourceType::Process,
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_alpha)), cx));
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_beta)), cx));
            shell.workspace_store_mut().add_or_update(ws_gamma.clone());
            shell.workspace_store_mut().add_or_update(ws_delta.clone());
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
        });
        cx.run_until_parked();

        // 1. Click trailing Close button on open session index 1 ("alpha") -> closes alpha without switching
        let close_open_bounds = cx
            .debug_bounds("picker-open-1-close")
            .expect("picker-open-1-close button bounds");
        cx.simulate_click(close_open_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.sessions().len(), 1);
            assert_eq!(
                shell.active_session().map(|s| s.session.name.as_str()),
                Some("beta"),
                "Clicking Close on alpha must not switch to alpha"
            );
            assert!(
                shell.overlays().is_open(OverlayLayer::ProjectPicker),
                "Clicking Close on alpha must not hijack row click to dismiss picker"
            );
        });

        // 2. Click trailing Delete button on first recent project -> removes from store without opening
        let recent_before = view.read_with(cx, |shell, _| {
            shell.workspace_store().recent_workspaces.len()
        });
        let delete_recent_bounds = cx
            .debug_bounds("picker-recent-0-close")
            .expect("picker-recent-0-close button bounds");
        cx.simulate_click(delete_recent_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell.sessions().len(),
                1,
                "Clicking Delete on recent workspace must not open it"
            );
            assert_eq!(
                shell.workspace_store().recent_workspaces.len(),
                recent_before - 1,
                "Clicking Delete on recent workspace must remove it from store"
            );
            assert!(shell.overlays().is_open(OverlayLayer::ProjectPicker));
        });

        // 3. Click trailing Open-in-New-Window button on open session 0 ("beta")
        let open_sess_win_bounds = cx
            .debug_bounds("picker-open-0-new-win")
            .expect("picker-open-0-new-win button bounds");
        cx.simulate_click(open_sess_win_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell.sessions().len(),
                0,
                "Clicking OpenSessionInNewWindow must move beta out of current window"
            );
            assert!(!shell.overlays().is_open(OverlayLayer::ProjectPicker));
        });

        // 4. Re-open ProjectPicker on Welcome state & click OpenWorkspaceInNewWindow on recent row 0
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
        });
        cx.run_until_parked();

        let open_ws_win_bounds = cx
            .debug_bounds("picker-recent-0-new-win")
            .expect("picker-recent-0-new-win button bounds");
        cx.simulate_click(open_ws_win_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell.sessions().len(),
                0,
                "Clicking OpenWorkspaceInNewWindow must not open workspace inside current window"
            );
            assert!(!shell.overlays().is_open(OverlayLayer::ProjectPicker));
        });
    }

    #[gpui::test]
    fn stage4_source_switcher_active_container_close_button_via_simulated_click(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::Modifiers;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1024.0), px(720.0)));

        let web_opts =
            uwu_core_workspace::DockerConnectionOptions::new("click-web", "/workspaces/click")
                .with_compose_project("click-proj")
                .with_compose_service("web");
        let web_ws = Workspace::new(
            "click",
            WorkspaceLocation::remote(web_opts),
            uwu_core_workspace::SourceType::Process,
        );
        let db_opts =
            uwu_core_workspace::DockerConnectionOptions::new("click-db", "/workspaces/click")
                .with_compose_project("click-proj")
                .with_compose_service("db")
                .with_follow_container_logs(true);
        let db_ws = Workspace::new(
            "click",
            WorkspaceLocation::remote(db_opts),
            uwu_core_workspace::SourceType::Process,
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(web_ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenContainerLogSession(Box::new(db_ws)), cx));
            shell.source_switcher_state.loaded = Some(Vec::new());
            assert!(shell.dispatch_action(AppAction::ToggleSourceSwitcher, cx));
            assert_eq!(shell.sessions().len(), 2);
            assert_eq!(shell.active_session_index(), 1);
        });
        cx.run_until_parked();

        // Click Close (X) on inactive container session 0 ("click-web") -> closes it instead of switching
        let close_bounds = cx
            .debug_bounds("switcher-close-session-0")
            .expect("switcher-close-session-0 button bounds");
        cx.simulate_click(close_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell.sessions().len(),
                1,
                "Clicking active container Close button must close that container session"
            );
            assert_eq!(
                shell.active_session().map(|s| s.session.location.display_name()),
                Some("click-db")
            );
            assert!(
                shell.overlays().is_open(OverlayLayer::SourceSwitcher),
                "Closing a container session must not be hijacked by parent SwitchSession+CloseSourceSwitcher"
            );
        });
    }

    #[gpui::test]
    fn stage4_welcome_empty_header_opens_main_menu_and_project_picker_via_click(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::Modifiers;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(900.0), px(600.0)));
        cx.run_until_parked();

        let menu_bounds = cx
            .debug_bounds("header-menu-btn")
            .expect("empty header must render Main Menu button");
        cx.simulate_click(menu_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(shell.overlays().is_open(OverlayLayer::MainMenu));
        });

        let proj_bounds = cx
            .debug_bounds("header-project-btn")
            .expect("empty header must render No Project Open button");
        cx.simulate_click(proj_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(shell.overlays().is_open(OverlayLayer::ProjectPicker));
            assert!(!shell.overlays().is_open(OverlayLayer::MainMenu));
        });
    }

    #[gpui::test]
    fn stage4_project_picker_deduplicates_multi_container_docker_projects(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let local_ws = Workspace::new(
            "other",
            WorkspaceLocation::local("/tmp/stage4-dedup-other"),
            uwu_core_workspace::SourceType::Process,
        );
        let web_opts =
            uwu_core_workspace::DockerConnectionOptions::new("dedup-web", "/workspaces/dedup")
                .with_compose_project("dedup-proj")
                .with_compose_service("web");
        let web_ws = Workspace::new(
            "dedup",
            WorkspaceLocation::remote(web_opts),
            uwu_core_workspace::SourceType::Process,
        );
        let db_opts =
            uwu_core_workspace::DockerConnectionOptions::new("dedup-db", "/workspaces/dedup")
                .with_compose_project("dedup-proj")
                .with_compose_service("db")
                .with_follow_container_logs(true);
        let db_ws = Workspace::new(
            "dedup",
            WorkspaceLocation::remote(db_opts),
            uwu_core_workspace::SourceType::Process,
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(local_ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(web_ws)), cx));
            assert!(
                shell.dispatch_action(AppAction::OpenContainerLogSession(Box::new(db_ws)), cx)
            );
            // Active is db (index 2)
            assert_eq!(shell.sessions().len(), 3);
            let entries = shell.build_project_picker_sessions();
            assert_eq!(
                entries.len(),
                2,
                "Multi-container Docker project must collapse into a single Project Picker row"
            );
            let docker_entry = entries
                .iter()
                .find(|e| e.name == "dedup")
                .expect("docker project entry");
            assert!(docker_entry.is_active);
            assert_eq!(
                docker_entry.session_index, 2,
                "When a container in the Docker project is active, picker must prefer that active session"
            );

            // Switch to local "other" (index 1) -> picker must prefer primary non-follow_container_logs session (index 0)
            assert!(shell.dispatch_action(AppAction::SwitchSession(1), cx));
            let entries2 = shell.build_project_picker_sessions();
            assert_eq!(entries2.len(), 2);
            let docker_entry2 = entries2
                .iter()
                .find(|e| e.name == "dedup")
                .expect("docker project entry");
            assert!(!docker_entry2.is_active);
            assert_eq!(
                docker_entry2.session_index, 0,
                "When Docker project is inactive, picker must prefer primary non-follow_container_logs session"
            );
        });
    }

    #[gpui::test]
    fn stage4_overlay_clears_stale_context_menus_and_session_close_resets_state(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let local_ws = Workspace::new(
            "local-s",
            WorkspaceLocation::local("/tmp/stage4-stale-local"),
            uwu_core_workspace::SourceType::Process,
        );
        let docker_opts =
            uwu_core_workspace::DockerConnectionOptions::new("stale-web", "/workspaces/stale")
                .with_compose_project("stale-proj")
                .with_compose_service("web");
        let docker_ws = Workspace::new(
            "stale-docker",
            WorkspaceLocation::remote(docker_opts),
            uwu_core_workspace::SourceType::Process,
        );
        let recent_a = Workspace::new(
            "recent-a",
            WorkspaceLocation::local("/tmp/stage4-stale-ra"),
            uwu_core_workspace::SourceType::Process,
        );
        let recent_b = Workspace::new(
            "recent-b",
            WorkspaceLocation::local("/tmp/stage4-stale-rb"),
            uwu_core_workspace::SourceType::Process,
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(local_ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(docker_ws)), cx));
            shell.workspace_store_mut().add_or_update(recent_a.clone());
            shell.workspace_store_mut().add_or_update(recent_b.clone());

            // 5(a): Opening overlays clears both cell and field context menus
            shell.open_cell_context_menu_at(
                OpenCellContextMenu {
                    event_id: 1,
                    col_name: "message".to_string(),
                    raw_cell_val: "hello".to_string(),
                    is_row_highlighted: false,
                    is_raw_tab: false,
                    anchor_x: 100.0,
                    anchor_y: 100.0,
                },
                cx,
            );
            shell.open_field_context_menu_at(
                OpenFieldContextMenu {
                    key: "service".to_string(),
                    value: "api".to_string(),
                    anchor_x: 200.0,
                    anchor_y: 200.0,
                },
                cx,
            );
            assert!(shell.dispatch_action(AppAction::ToggleMainMenu, cx));
            assert!(shell.open_cell_context_menu().is_none());
            assert!(shell.open_field_context_menu().is_none());
            // First Escape must close MainMenu directly
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert!(shell.overlays().is_empty());

            // 5(b): Switching from Docker to non-Docker closes SourceSwitcher
            shell.source_switcher_state.loaded = Some(Vec::new());
            assert!(shell.dispatch_action(AppAction::ToggleSourceSwitcher, cx));
            assert!(shell.overlays().is_open(OverlayLayer::SourceSwitcher));
            assert!(shell.dispatch_action(AppAction::SwitchSession(1), cx));
            assert!(
                !shell.overlays().is_open(OverlayLayer::SourceSwitcher),
                "Switching to a non-Docker session must close SourceSwitcher"
            );

            // 5(c): Clamp project_picker_selected_index after DeleteWorkspace and CloseSession
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
            shell.project_picker_selected_index = 3; // 2 open + 2 recent = 4 items (last idx 3)
            assert!(shell.dispatch_action(AppAction::DeleteWorkspace(recent_b.id), cx));
            assert_eq!(shell.project_picker_selected_index, 2);
            // Remove docker_ws from recent store so closing session 0 reduces total filtered entries to 2 (1 open + 1 recent)
            let docker_id = shell.sessions()[0].session.id;
            shell.workspace_store_mut().remove(docker_id);
            shell.project_picker_selected_index = 5;
            assert!(shell.dispatch_action(AppAction::CloseSession(0), cx));
            assert_eq!(shell.project_picker_selected_index, 1);

            // 5(b) continued: Closing final session clears search_input, search_focused, and SourceSwitcher
            assert!(shell.dispatch_action(AppAction::CloseProjectPicker, cx));
            assert!(shell.dispatch_action(AppAction::FocusSearch, cx));
            shell.search_input.set_text("level:error");
            assert!(shell.search_focused);
            assert!(shell.dispatch_action(AppAction::CloseSession(0), cx));
            assert!(shell.sessions().is_empty());
            assert!(shell.search_input.text().is_empty());
            assert!(!shell.search_focused);
            assert!(!shell.overlays().is_open(OverlayLayer::SourceSwitcher));
        });
    }

    #[gpui::test]
    fn stage5_live_about_and_launch_modal_clicks_typing_validation_and_apply(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let mut ws = Workspace::new(
            "stage5-launch",
            WorkspaceLocation::local("/tmp/stage5-launch"),
            SourceType::Process,
        );
        ws.command_str = "echo initial".to_string();

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenAboutModal, cx));
        });

        cx.refresh().expect("refresh about modal");
        let about_close = cx
            .debug_bounds("about-modal-close-btn")
            .expect("about close button bounds");
        cx.simulate_click(about_close.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::AboutModal));
        });

        // Open LaunchModal, switch to File tab, verify empty file path fails validation
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenLaunchModal, cx));
        });
        cx.refresh().expect("refresh launch modal");

        let file_tab = cx.debug_bounds("launch-tab-file").expect("file tab bounds");
        cx.simulate_click(file_tab.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh after file tab click");

        let apply_btn = cx
            .debug_bounds("launch-modal-apply-btn")
            .expect("apply button bounds");
        cx.simulate_click(apply_btn.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            assert!(
                shell.overlays().is_open(OverlayLayer::LaunchModal),
                "Invalid empty file path must keep LaunchModal open"
            );
            assert!(
                shell.launch_modal_error.is_some(),
                "Inline validation error must be set on invalid apply"
            );
        });

        // Type file path via live GPUI input, adjust capacity & display limit via steppers, then Apply
        cx.simulate_input("/var/log/stage5.log");
        cx.refresh().expect("refresh after typing file path");

        let initial_cap = view.read_with(cx, |shell, _| {
            shell.launch_modal_draft().map(|d| d.capacity).unwrap_or(0)
        });
        let initial_limit = view.read_with(cx, |shell, _| {
            shell
                .launch_modal_draft()
                .map(|d| d.display_limit)
                .unwrap_or(0)
        });

        let cap_plus = cx
            .debug_bounds("launch-cap-plus")
            .expect("capacity plus bounds");
        cx.simulate_click(cap_plus.center(), gpui::Modifiers::default());
        let limit_minus = cx
            .debug_bounds("launch-limit-minus")
            .expect("display limit minus bounds");
        cx.simulate_click(limit_minus.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh before final apply");

        let apply_btn2 = cx
            .debug_bounds("launch-modal-apply-btn")
            .expect("apply button bounds 2");
        cx.simulate_click(apply_btn2.center(), gpui::Modifiers::default());

        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::LaunchModal));
            assert!(shell.launch_modal_draft().is_none());
            let cfg = &shell
                .active_session()
                .expect("active session")
                .session
                .source_config;
            assert_eq!(cfg.source_type, SourceType::File);
            assert_eq!(cfg.file_path, "/var/log/stage5.log");
            assert_eq!(cfg.capacity, initial_cap + 10_000);
            assert_eq!(cfg.display_limit, initial_limit - 1_000);
        });
    }

    #[gpui::test]
    fn stage5_live_columns_modal_filter_toggle_reorder_reset_and_apply(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "stage5-cols",
            WorkspaceLocation::local("/tmp/stage5-cols"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
        });
        cx.refresh().expect("refresh columns modal");

        // Type into filter input and clear it via Clear button
        cx.simulate_input("lev");
        view.read_with(cx, |shell, _| {
            let q = shell
                .active_session()
                .and_then(|s| s.view.shared.columns.draft.as_ref())
                .map(|d| d.filter_query.as_str());
            assert_eq!(q, Some("lev"));
        });
        cx.refresh().expect("refresh after columns filter input");

        let clear_btn = cx
            .debug_bounds("columns-modal-clear-filter")
            .expect("clear filter button");
        cx.simulate_click(clear_btn.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh after clear filter");

        // Hide all then Show all
        let hide_all = cx
            .debug_bounds("columns-modal-hide-all")
            .expect("hide all button");
        cx.simulate_click(hide_all.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            let all_hidden = shell
                .active_session()
                .and_then(|s| s.view.shared.columns.draft.as_ref())
                .is_some_and(|d| d.columns.iter().all(|c| !c.visible));
            assert!(all_hidden);
        });

        let show_all = cx
            .debug_bounds("columns-modal-show-all")
            .expect("show all button");
        cx.simulate_click(show_all.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh after show all");

        // Click child reorder-down button on row 0: must swap row 0 <-> row 1 WITHOUT hijacking row visibility toggle!
        let down_btn = cx
            .debug_bounds("col-row-down-0")
            .expect("row 0 down reorder button");
        cx.simulate_click(down_btn.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            let draft = shell
                .active_session()
                .and_then(|s| s.view.shared.columns.draft.as_ref())
                .expect("columns draft");
            assert_eq!(draft.columns[0].name, "level");
            assert_eq!(draft.columns[1].name, "timestamp");
            assert!(
                draft.columns[0].visible && draft.columns[1].visible,
                "Clicking child reorder button must NOT toggle row visibility"
            );
        });

        // Apply & Done commits the reordered columns
        let apply_btn = cx
            .debug_bounds("columns-modal-apply-btn")
            .expect("columns apply button");
        cx.simulate_click(apply_btn.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::ColumnsModal));
            let cols = &shell
                .active_session()
                .expect("active session")
                .view
                .shared
                .columns
                .columns;
            assert_eq!(cols[0].name, "level");
            assert_eq!(cols[1].name, "timestamp");
        });

        // Reopen, click Reset Defaults, then Cancel -> applied order must remain preserved
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
        });
        cx.refresh().expect("refresh reopened columns modal");
        let reset_btn = cx
            .debug_bounds("columns-modal-reset-btn")
            .expect("reset defaults button");
        cx.simulate_click(reset_btn.center(), gpui::Modifiers::default());
        let cancel_btn = cx
            .debug_bounds("columns-modal-cancel-btn")
            .expect("cancel button");
        cx.simulate_click(cancel_btn.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::ColumnsModal));
            let cols = &shell
                .active_session()
                .expect("active session")
                .view
                .shared
                .columns
                .columns;
            assert_eq!(cols[0].name, "level");
        });
    }

    #[gpui::test]
    fn stage5_live_keymap_modal_customizer_chord_recording_conflict_and_escape_isolation(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "stage5-km",
            WorkspaceLocation::local("/tmp/stage5-km"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenKeymapModal, cx));
        });
        cx.refresh().expect("refresh keymap modal");

        // Record Keys filter toggle captures Ctrl-F without focusing background search bar
        let rec_search_btn = cx
            .debug_bounds("keymap-modal-record-search")
            .expect("record search button");
        cx.simulate_click(rec_search_btn.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            assert!(shell
                .keymap_modal_state()
                .is_some_and(|s| s.search_recording));
        });

        cx.simulate_keystrokes("ctrl-f");
        view.read_with(cx, |shell, _| {
            let state = shell.keymap_modal_state().expect("keymap modal state");
            assert!(!state.search_recording);
            assert_eq!(state.search_query, "Ctrl-F");
            assert!(!shell.is_search_focused());
        });

        // Open customizer for OpenColumnsModal (Global)
        view.update(cx, |shell, cx| {
            if let Some(state) = shell.keymap_modal_state_mut() {
                state.search_query.clear();
                state.open_customizer(KeyAction::OpenColumnsModal, KeyContext::Global, None);
            }
            cx.notify();
        });
        cx.refresh().expect("refresh key customizer");

        // Click Record Keystroke and record Ctrl-F (conflicts with FocusFilter)
        let rec_btn = cx
            .debug_bounds("key-customizer-record-btn")
            .expect("customizer record button");
        cx.simulate_click(rec_btn.center(), gpui::Modifiers::default());
        cx.simulate_keystrokes("ctrl-f");
        cx.refresh().expect("refresh conflict banner");

        view.read_with(cx, |shell, _| {
            let state = shell.keymap_modal_state().expect("keymap state");
            let cust = state.customizer.as_ref().expect("customizer open");
            assert_eq!(
                cust.pending_keystroke,
                Some(Keystroke::ctrl(uwu_core_keymap::Key::F))
            );
            assert!(!cust.is_recording_keystroke);
            let conflicts = crate::views::modals::key_customizer::find_keybinding_conflicts(
                &state.draft,
                &cust.action,
                &cust.original_context,
                &Keystroke::ctrl(uwu_core_keymap::Key::F),
            );
            assert!(conflicts.iter().any(|c| c.action == KeyAction::FocusFilter));
        });

        // Start recording again, press Escape -> stops recording ONLY (customizer + KeymapModal stay open)
        let rec_btn2 = cx
            .debug_bounds("key-customizer-record-btn")
            .expect("customizer record button 2");
        cx.simulate_click(rec_btn2.center(), gpui::Modifiers::default());
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |shell, _| {
            let state = shell.keymap_modal_state().expect("keymap state");
            let cust = state
                .customizer
                .as_ref()
                .expect("customizer must remain open after Escape stops recording");
            assert!(!cust.is_recording_keystroke);
            assert!(shell.overlays().is_open(OverlayLayer::KeymapModal));
        });

        // Record multi-modifier chord Ctrl-Shift-K and click Save
        let rec_btn3 = cx
            .debug_bounds("key-customizer-record-btn")
            .expect("customizer record button 3");
        cx.simulate_click(rec_btn3.center(), gpui::Modifiers::default());
        cx.simulate_keystrokes("ctrl-shift-k");
        cx.refresh().expect("refresh after chord capture");

        let save_cust_btn = cx
            .debug_bounds("key-customizer-save-btn")
            .expect("customizer save button");
        cx.simulate_click(save_cust_btn.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh after customizer save");

        let expected_chord = Keystroke {
            key: uwu_core_keymap::Key::K,
            ctrl: true,
            alt: false,
            shift: true,
            mac_cmd: false,
        };
        view.read_with(cx, |shell, _| {
            let state = shell.keymap_modal_state().expect("keymap state");
            assert!(state.customizer.is_none());
            assert!(shell.overlays().is_open(OverlayLayer::KeymapModal));
            assert!(state
                .draft
                .keystrokes_for_action(&KeyAction::OpenColumnsModal, &KeyContext::Global)
                .contains(&expected_chord));
        });

        // Open customizer again and press live Escape -> closes ONLY customizer; Save & Apply persists chord
        view.update(cx, |shell, cx| {
            if let Some(state) = shell.keymap_modal_state_mut() {
                state.open_customizer(KeyAction::OpenKeymapModal, KeyContext::Global, None);
            }
            cx.notify();
        });
        cx.refresh().expect("refresh reopened customizer");

        cx.simulate_keystrokes("escape");
        view.read_with(cx, |shell, _| {
            assert!(shell
                .keymap_modal_state()
                .is_some_and(|s| s.customizer.is_none()));
            assert!(
                shell.overlays().is_open(OverlayLayer::KeymapModal),
                "First live Escape must close KeyCustomizerPopup without closing KeymapModal"
            );
        });
        cx.refresh().expect("refresh keymap modal before save");

        let save_km_btn = cx
            .debug_bounds("keymap-modal-save")
            .expect("keymap modal save button");
        cx.simulate_click(save_km_btn.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::KeymapModal));
            assert!(shell.keymap_modal_state().is_none());
            assert_eq!(
                shell
                    .keymap()
                    .resolve_keystroke(&expected_chord, &KeyContext::Global),
                Some(&KeyAction::OpenColumnsModal)
            );
        });
    }

    #[gpui::test]
    fn stage5_modal_focus_trap_blocks_global_and_table_shortcuts_and_all_36_key_actions_covered(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "stage5-trap",
            WorkspaceLocation::local("/tmp/stage5-trap"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            if let Some(session) = shell.active_session_mut() {
                session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=10)
                    .map(|i| {
                        let mut ev = uwu_core_schema::LogEvent::new(
                            "2026-04-01T10:00:00Z",
                            uwu_core_schema::LogColor::Green,
                            format!("line {i}"),
                            uwu_core_schema::LogFields::new(),
                        );
                        ev.id = i;
                        ev
                    })
                    .collect();
                session.latch_active();
            }
            let first = uwu_core_schema::LogEvent {
                id: 1,
                ..uwu_core_schema::LogEvent::new(
                    "2026-04-01T10:00:00Z",
                    uwu_core_schema::LogColor::Green,
                    "line 1",
                    uwu_core_schema::LogFields::new(),
                )
            };
            assert!(shell.dispatch_action(AppAction::SelectLog(Some(Box::new(first))), cx));
        });

        // Verify Modal Focus Trap across LaunchModal, ColumnsModal, KeymapModal, and AboutModal
        for open_action in [
            AppAction::OpenLaunchModal,
            AppAction::OpenColumnsModal,
            AppAction::OpenKeymapModal,
            AppAction::OpenAboutModal,
        ] {
            view.update(cx, |shell, cx| {
                assert!(shell.dispatch_action(open_action.clone(), cx));
                assert_eq!(shell.active_context(), KeyContext::Modal);
            });
            cx.refresh().expect("refresh modal for focus trap check");

            for ks in [
                "ctrl-f", "ctrl-l", "down", "up", "pagedown", "pageup", "j", "k",
            ] {
                cx.simulate_keystrokes(ks);
            }

            view.read_with(cx, |shell, _| {
                assert!(
                    !shell.is_search_focused(),
                    "Ctrl-F must not focus search behind modal"
                );
                let session = shell.active_session().expect("active session");
                assert_eq!(
                    session
                        .view
                        .shared
                        .inspector
                        .selected_log
                        .as_ref()
                        .map(|e| e.id),
                    Some(1),
                    "Table navigation must not leak behind modal"
                );
                assert!(
                    session.view.main_tab().stream.is_auto_scroll,
                    "Ctrl-L must not toggle latch behind modal"
                );
            });

            cx.simulate_keystrokes("escape");
            view.read_with(cx, |shell, _| {
                assert!(
                    shell.overlays().is_empty(),
                    "Escape must dismiss modal cleanly"
                );
            });
        }

        // Verify all 35 bindable actions + sentinel KeyAction::Unbind = 36 total enum variants
        assert_eq!(KeyAction::all().len(), 35);
        for action in KeyAction::all() {
            let mapped_global = key_action_to_app_action(action.clone(), &KeyContext::Global);
            let mapped_ac = key_action_to_app_action(action.clone(), &KeyContext::Autocomplete);
            let mapped_modal = key_action_to_app_action(action.clone(), &KeyContext::Modal);
            let is_zoom = matches!(
                action,
                KeyAction::ZoomIn | KeyAction::ZoomOut | KeyAction::ResetZoom
            );
            assert!(
                is_zoom || mapped_global.is_some() || mapped_ac.is_some() || mapped_modal.is_some(),
                "KeyAction::{action:?} must be handled either via Zoom or AppAction mapping"
            );
        }
        assert!(key_action_to_app_action(KeyAction::Unbind, &KeyContext::Global).is_none());
    }

    #[gpui::test]
    fn stage5_audit_open_columns_modal_noop_on_welcome_screen(cx: &mut gpui::TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        // With no active session (Welcome screen), OpenColumnsModal must be a no-op
        view.update(cx, |shell, cx| {
            assert!(shell.sessions().is_empty());
            assert!(
                !shell.dispatch_action(AppAction::OpenColumnsModal, cx),
                "OpenColumnsModal with no active session must return false"
            );
            assert!(
                !shell.overlays().is_open(OverlayLayer::ColumnsModal),
                "OpenColumnsModal with no active session must not push ColumnsModal overlay"
            );
        });

        // Shortcut Alt+C on Welcome screen must also not open a zombie ColumnsModal
        cx.simulate_keystrokes("alt-c");
        view.read_with(cx, |shell, _| {
            assert!(
                !shell.overlays().is_open(OverlayLayer::ColumnsModal),
                "Alt+C with no active session must not open ColumnsModal"
            );
        });
    }

    #[gpui::test]
    fn stage5_audit_apply_launch_modal_welcome_starts_source_and_active_syncs_location(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        // 1. Launching from Welcome screen must auto-start the source and sync location
        view.update(cx, |shell, cx| {
            assert!(shell.sessions().is_empty());
            assert!(shell.dispatch_action(AppAction::OpenLaunchModal, cx));
            if let Some(draft) = shell.launch_modal_draft_mut() {
                draft.source_type = SourceType::Process;
                draft.command_str = "echo welcome-launch".to_string();
                draft.working_dir = "/tmp/stage5-welcome-launch".to_string();
            }
            assert!(shell.dispatch_action(AppAction::ApplyLaunchModal, cx));
            assert!(!shell.overlays().is_open(OverlayLayer::LaunchModal));
            assert_eq!(shell.sessions().len(), 1);
            let session = shell.active_session().expect("new active session");
            assert!(
                session.has_auto_started_source,
                "Welcome launch must mark has_auto_started_source = true"
            );
            assert!(!session.user_stopped_source);
            assert_eq!(
                session.session.location.working_dir(),
                "/tmp/stage5-welcome-launch"
            );
        });

        // 2. Updating working_dir on an active session must call sync_location() before to_workspace()
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenLaunchModal, cx));
            if let Some(draft) = shell.launch_modal_draft_mut() {
                draft.command_str = "echo updated-launch".to_string();
                draft.working_dir = "/tmp/stage5-synced-dir".to_string();
            }
            assert!(shell.dispatch_action(AppAction::ApplyLaunchModal, cx));
            let session = shell.active_session().expect("active session");
            assert_eq!(
                session.session.location.working_dir(),
                "/tmp/stage5-synced-dir",
                "ApplyLaunchModal must sync session.location with updated working_dir"
            );
            assert!(
                shell
                    .workspace_store()
                    .recent_workspaces
                    .iter()
                    .any(|w| w.location.working_dir() == "/tmp/stage5-synced-dir"),
                "workspace_store must persist synced workspace location"
            );
        });
    }

    #[gpui::test]
    fn stage5_audit_apply_columns_persists_viewer_prefs_and_invalid_launch_enter_stops_propagation(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let mut ws = Workspace::new(
            "stage5-prefs",
            WorkspaceLocation::local("/tmp/stage5-prefs"),
            SourceType::Process,
        );
        ws.command_str = "echo hello".to_string();

        // 1. ApplyColumnsModal must persist column order & visibility into workspace_store.viewer_prefs
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
            if let Some(draft) = shell
                .active_session_mut()
                .and_then(|s| s.view.shared.columns.draft.as_mut())
            {
                draft.columns.swap(0, 1);
                draft.columns[0].visible = false;
            }
            assert!(shell.dispatch_action(AppAction::ApplyColumnsModal, cx));
            let session = shell.active_session().expect("active session");
            let viewer_key = session.viewer_key();
            let saved_prefs = shell
                .workspace_store()
                .get_viewer_prefs(&viewer_key)
                .expect("ApplyColumnsModal must upsert viewer_prefs into workspace_store");
            assert!(
                saved_prefs.columns.len() >= 2,
                "Saved viewer_prefs must record applied column layout"
            );
            assert_eq!(saved_prefs.columns[0].name, "level");
            assert!(!saved_prefs.columns[0].visible);
            assert_eq!(saved_prefs.columns[1].name, "timestamp");
        });

        // 2. Pressing Enter in LaunchModal when validation fails must stop propagation and never leak text
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenLaunchModal, cx));
            if let Some(draft) = shell.launch_modal_draft_mut() {
                draft.source_type = SourceType::Process;
                draft.command_str.clear();
            }
            shell.launch_modal_inputs.command.clear();
            shell.launch_modal_inputs.focused_field = LaunchModalField::Command;
        });
        cx.refresh().expect("refresh invalid launch modal");

        cx.simulate_keystrokes("enter");
        view.read_with(cx, |shell, _| {
            assert!(
                shell.overlays().is_open(OverlayLayer::LaunchModal),
                "Invalid LaunchModal must stay open on Enter"
            );
            assert!(shell.launch_modal_error.is_some());
            assert_eq!(
                shell.launch_modal_inputs.command.text(),
                "",
                "Enter on invalid LaunchModal must not leak newline/space into focused command input"
            );
        });
    }

    #[gpui::test]
    fn stage5_audit_zoom_scales_rendered_ui_bounds_and_reset_restores_baseline(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let ws = Workspace::new(
            "stage5-zoom",
            WorkspaceLocation::local("/tmp/stage5-zoom"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        });
        cx.refresh().expect("refresh baseline zoom");

        let base_btn = cx
            .debug_bounds("header-menu-btn")
            .expect("header-menu-btn baseline bounds");
        let base_h = f32::from(base_btn.size.height);
        let base_w = f32::from(base_btn.size.width);

        // Zoom in twice (1.0 -> 1.2)
        cx.simulate_keystrokes("ctrl-= ctrl-=");
        cx.refresh().expect("refresh zoomed in");

        let zoomed_btn = cx
            .debug_bounds("header-menu-btn")
            .expect("header-menu-btn zoomed bounds");
        let zoomed_h = f32::from(zoomed_btn.size.height);
        let zoomed_w = f32::from(zoomed_btn.size.width);
        assert!(
            zoomed_h > base_h * 1.15 && zoomed_w > base_w * 1.15,
            "ZoomIn must genuinely scale rendered UI bounds (base={base_w}x{base_h}, zoomed={zoomed_w}x{zoomed_h})"
        );

        // Reset zoom (1.2 -> 1.0)
        cx.simulate_keystrokes("ctrl-0");
        cx.refresh().expect("refresh after reset zoom");

        let reset_btn = cx
            .debug_bounds("header-menu-btn")
            .expect("header-menu-btn reset bounds");
        let reset_h = f32::from(reset_btn.size.height);
        let reset_w = f32::from(reset_btn.size.width);
        assert!(
            (reset_h - base_h).abs() < 0.5 && (reset_w - base_w).abs() < 0.5,
            "ResetZoom must restore baseline bounds (base={base_w}x{base_h}, reset={reset_w}x{reset_h})"
        );
    }

    #[gpui::test]
    fn stage5_audit_modal_height_clamping_keeps_footers_visible_at_800x500(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

        let ws = Workspace::new(
            "stage5-800x500",
            WorkspaceLocation::local("/tmp/stage5-800x500"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            // Populate 25 columns so ColumnsModal list must scroll instead of clipping footer
            if let Some(session) = shell.active_session_mut() {
                for i in 0..22 {
                    session
                        .view
                        .shared
                        .columns
                        .columns
                        .push(uwu_ui_core::state::ColumnItem {
                            name: format!("extra_field_{i}"),
                            visible: true,
                            width: 120.0,
                        });
                }
            }
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
        });
        cx.refresh().expect("refresh columns modal at 800x500");

        let col_apply = cx
            .debug_bounds("columns-modal-apply-btn")
            .expect("columns apply button bounds at 800x500");
        assert!(
            f32::from(col_apply.bottom()) <= 500.0 && f32::from(col_apply.top()) >= 0.0,
            "ColumnsModal footer button must stay inside 800x500 viewport (bounds={col_apply:?})"
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::CloseColumnsModal, cx));
            assert!(shell.dispatch_action(AppAction::OpenKeymapModal, cx));
        });
        cx.refresh().expect("refresh keymap modal at 800x500");

        let km_save = cx
            .debug_bounds("keymap-modal-save")
            .expect("keymap save button bounds at 800x500");
        assert!(
            f32::from(km_save.bottom()) <= 500.0 && f32::from(km_save.top()) >= 0.0,
            "KeymapModal footer button must stay inside 800x500 viewport (bounds={km_save:?})"
        );
    }

    // =========================================================================
    // Stage 6: Remote Servers Ecosystem Headless GPUI Interaction Tests
    // =========================================================================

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

        view.read_with(cx, |shell, _| {
            assert_eq!(shell.remote_modal_state.search_query, "staging");
            let items = collect_server_list_items(
                &shell.remote_modal_state.search_query,
                &shell.workspace_store,
            );
            assert_eq!(
                items.len(),
                3,
                "Expected /srv/payments, Open Folder, View Server Options"
            );
            assert_eq!(shell.remote_modal_state.selected_index, 0);
        });

        // Arrow Down wraps through filtered items and Enter opens saved project workspace
        cx.simulate_keystrokes("down down down");
        view.read_with(cx, |shell, _| {
            assert_eq!(
                shell.remote_modal_state.selected_index, 0,
                "3 downs over 3 items must wrap back to index 0"
            );
        });

        // Click row 2 ("View Server Options")
        let opts_bounds = cx
            .debug_bounds("remote-list-item-2")
            .expect("View Server Options row bounds");
        cx.simulate_click(opts_bounds.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after clicking server options");

        view.read_with(cx, |shell, _| {
            assert!(matches!(
                shell.remote_modal_state.subview,
                RemoteSubView::ServerOptions(_)
            ));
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
            shell.navigate_remote_subview(
                RemoteSubView::SshPicker(SshPickerState::new(vec!["prod-box".to_string()])),
                cx,
            );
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
            let mut active =
                ActiveSshSession::new(cancel_flag_clone, cx.spawn(async move |_, _| {}));
            active.pending_response = Some(resp_tx);
            shell.remote_ssh_session = Some(active);
            if let RemoteSubView::SshPicker(ref mut ssh) = shell.remote_modal_state.subview {
                ssh.parsed_options = Some(SshConnectionOptions::new("prod-box", "/"));
                ssh.stage = SshPickerStage::HostKeyVerification {
                    prompt_message: "ED25519 key fingerprint is SHA256:abc123. Continue?"
                        .to_string(),
                    user_input: String::new(),
                };
            }
            cx.notify();
        });
        cx.refresh().expect("refresh hostkey stage");

        cx.simulate_input("yes");
        let confirm_btn = cx
            .debug_bounds("ssh-hostkey-confirm-btn")
            .expect("hostkey confirm button bounds");
        cx.simulate_click(confirm_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after hostkey confirm");

        assert_eq!(resp_rx.try_recv().ok().as_deref(), Some("yes"));
        view.read_with(cx, |shell, _| {
            assert!(matches!(
                shell.remote_modal_state.subview,
                RemoteSubView::SshPicker(SshPickerState {
                    stage: SshPickerStage::Connecting { .. },
                    ..
                })
            ));
        });

        // Simulate PasswordPrompt with inline error banner from failed attempt
        let (pw_tx, pw_rx) = std::sync::mpsc::channel::<String>();
        view.update(cx, |shell, cx| {
            if let Some(ref mut active) = shell.remote_ssh_session {
                active.pending_response = Some(pw_tx);
            }
            if let RemoteSubView::SshPicker(ref mut ssh) = shell.remote_modal_state.subview {
                ssh.stage = SshPickerStage::PasswordPrompt {
                    prompt_message: "deploy@prod-box's password:".to_string(),
                    password_input: String::new(),
                    is_masked: true,
                    error_message: Some("Permission denied, please try again.".to_string()),
                };
            }
            cx.notify();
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
        view.read_with(cx, |shell, _| {
            assert!(matches!(
                shell.remote_modal_state.subview,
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
        view.update(cx, |shell, cx| {
            if let RemoteSubView::SshPicker(ref mut ssh) = shell.remote_modal_state.subview {
                ssh.stage = SshPickerStage::PasswordPrompt {
                    prompt_message: "deploy@prod-box's password:".to_string(),
                    password_input: String::new(),
                    is_masked: true,
                    error_message: None,
                };
            }
            cx.notify();
        });
        cx.refresh().expect("refresh password stage before cancel");
        let cancel_btn = cx
            .debug_bounds("ssh-password-cancel-btn")
            .expect("password cancel button bounds");
        cx.simulate_click(cancel_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after password cancel");

        assert!(
            cancel_flag.load(Ordering::SeqCst),
            "Canceling SSH AskPass stage must flip cancel_flag to prevent leaked child processes"
        );
        view.read_with(cx, |shell, _| {
            assert!(shell.remote_ssh_session.is_none());
            assert!(matches!(
                shell.remote_modal_state.subview,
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
            shell.handle_remote_list_action(ServerListAction::ConnectDevContainer, cx);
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

        view.read_with(cx, |shell, _| {
            assert_eq!(shell.remote_modal_state.subview, RemoteSubView::List);
            assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
        });

        // Retry flow when a local folder was previously probed
        view.update(cx, |shell, cx| {
            shell.remote_last_devcontainer_folder =
                Some("/tmp/nonexistent-devcontainer".to_string());
            shell.navigate_remote_subview(
                RemoteSubView::DevContainerPicker(DevContainerPickerState::error(
                    "Docker daemon unreachable",
                )),
                cx,
            );
        });
        cx.refresh().expect("refresh devcontainer error with retry");

        let retry_btn = cx
            .debug_bounds("devcontainer-error-retry-btn")
            .expect("devcontainer retry button bounds");
        cx.simulate_click(retry_btn.center(), gpui::Modifiers::none());
        cx.refresh().expect("refresh after clicking retry");

        view.update(cx, |shell, cx| {
            assert!(matches!(
                shell.remote_modal_state.subview,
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
            shell.navigate_remote_subview(
                RemoteSubView::FolderPicker(FolderPickerState::new(
                    server.clone(),
                    "/srv",
                    vec!["auth-api".to_string(), "billing-api".to_string()],
                )),
                cx,
            );
        });
        cx.refresh().expect("refresh folder picker");

        // Tab drills down into the first subfolder ("/srv/auth-api/") and loads cached children
        cx.simulate_keystrokes("tab");
        cx.refresh().expect("refresh after tab drill-down");

        view.read_with(cx, |shell, _| {
            if let RemoteSubView::FolderPicker(ref fp) = shell.remote_modal_state.subview {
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
            shell.navigate_remote_subview(
                RemoteSubView::ServerOptions(ServerOptionsState {
                    server: server.clone(),
                    selected_index: 0,
                    copied_flash_time: None,
                }),
                cx,
            );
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
        view.read_with(cx, |shell, _| {
            if let RemoteSubView::ServerOptions(ref opts) = shell.remote_modal_state.subview {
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

        view.read_with(cx, |shell, _| {
            assert!(!shell.remote_nickname_editing);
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

        view.read_with(cx, |shell, _| {
            assert!(shell
                .workspace_store
                .find_ssh_connection("10.1.2.3")
                .is_none());
            assert_eq!(shell.remote_modal_state.subview, RemoteSubView::List);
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
            for i in 0..20 {
                shell
                    .workspace_store
                    .ssh_connections
                    .push(uwu_core_workspace::SshConnection::new(format!(
                        "node-{i}.internal"
                    )));
            }
            cx.notify();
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
            assert_eq!(shell.remote_modal_state.subview, RemoteSubView::List);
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
                let mut ssh = SshPickerState::new(vec!["prod".to_string()]);
                ssh.stage = stage;
                shell.navigate_remote_subview(RemoteSubView::SshPicker(ssh), cx);
                shell.remote_ssh_session = Some(ActiveSshSession::new(
                    flag_clone,
                    cx.spawn(async move |_, _| {}),
                ));
            });
            cx.refresh().expect("refresh active ssh stage");

            // First Escape cancels SSH stage and returns to SshPickerStage::Input (stays in SshPicker)
            cx.simulate_keystrokes("escape");
            assert!(
                cancel_flag.load(Ordering::SeqCst),
                "Escape on active SSH stage must set cancel_flag"
            );
            view.read_with(cx, |shell, _| {
                assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
                assert!(shell.remote_ssh_session.is_none());
                assert!(matches!(
                    shell.remote_modal_state.subview,
                    RemoteSubView::SshPicker(SshPickerState {
                        stage: SshPickerStage::Input,
                        ..
                    })
                ));
            });

            // Second Escape on Input pops back to List
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |shell, _| {
                assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
                assert_eq!(shell.remote_modal_state.subview, RemoteSubView::List);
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
            let mut ssh = SshPickerState::new(vec!["prod-api.internal".to_string()]);
            ssh.parsed_options = Some(opts.clone());
            ssh.error_message = Some("stale error".to_string());
            ssh.stage = SshPickerStage::Connecting {
                status_message: "Connecting...".to_string(),
            };
            shell.navigate_remote_subview(RemoteSubView::SshPicker(ssh), cx);

            let keep_running = shell.handle_ssh_interactive_event(
                SshInteractiveEvent::Connected(uwu_driver_transport::SshConnectionSuccess {
                    initial_dir: "/srv".to_string(),
                    entries: vec!["api".to_string()],
                }),
                &opts,
                cx,
            );
            assert!(!keep_running);
            assert!(matches!(
                shell.remote_modal_state.subview,
                RemoteSubView::FolderPicker(_)
            ));
        });
        cx.refresh()
            .expect("refresh folder picker after ssh connect");

        // Escape from FolderPicker must restore SshPicker in clean Input stage (NOT dead Connecting)
        cx.simulate_keystrokes("escape");
        cx.refresh().expect("refresh back to ssh picker");
        view.read_with(cx, |shell, _| {
            assert!(shell.overlays.is_open(OverlayLayer::RemoteServersModal));
            match &shell.remote_modal_state.subview {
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
            let mut ssh = SshPickerState::new(Vec::new());
            ssh.parsed_options = Some(opts.clone());
            ssh.stage = SshPickerStage::Connecting {
                status_message: "Connecting...".to_string(),
            };
            shell.navigate_remote_subview(RemoteSubView::SshPicker(ssh), cx);
            shell.attach_ssh_event_stream(opts, cancel_flag, rx, cx);
        });

        // Drop sender unexpectedly without emitting Connected/Failed
        drop(tx);
        cx.run_until_parked();
        cx.refresh()
            .expect("refresh after unexpected ssh disconnect");

        view.read_with(cx, |shell, _| {
            assert!(shell.remote_ssh_session.is_none());
            assert!(shell.collect_visible_toasts().is_empty());
            match &shell.remote_modal_state.subview {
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
            let mut ssh = SshPickerState::new(Vec::new());
            ssh.parsed_options = Some(SshConnectionOptions::new("hostkey-test", "/"));
            ssh.stage = SshPickerStage::HostKeyVerification {
                prompt_message: "Fingerprint SHA256:testkey. Continue?".to_string(),
                user_input: String::new(),
            };
            shell.navigate_remote_subview(RemoteSubView::SshPicker(ssh), cx);
            let mut active = ActiveSshSession::new(cancel_flag, cx.spawn(async move |_, _| {}));
            active.pending_response = Some(resp_tx);
            shell.remote_ssh_session = Some(active);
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
        view.read_with(cx, |shell, _| {
            assert!(shell.collect_visible_toasts().is_empty());
            match &shell.remote_modal_state.subview {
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
        view.read_with(cx, |shell, _| {
            if let RemoteSubView::SshPicker(ref ssh) = shell.remote_modal_state.subview {
                assert_eq!(ssh.error_message, None);
            }
        });

        // Valid "yes" submits cleanly
        cx.simulate_keystrokes("enter");
        assert_eq!(resp_rx.try_recv().ok().as_deref(), Some("yes"));
        view.read_with(cx, |shell, _| {
            assert!(matches!(
                shell.remote_modal_state.subview,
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
            shell.remote_last_devcontainer_folder = Some("/tmp/project".to_string());
            shell.navigate_remote_subview(
                RemoteSubView::DevContainerPicker(DevContainerPickerState::error(
                    long_error.clone(),
                )),
                cx,
            );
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
            let mut ssh = SshPickerState::new(Vec::new());
            ssh.parsed_options = Some(SshConnectionOptions::new("long-hostkey", "/"));
            ssh.error_message = Some("Please type 'yes' or 'no' to continue.".to_string());
            ssh.stage = SshPickerStage::HostKeyVerification {
                prompt_message: long_error.clone(),
                user_input: String::new(),
            };
            shell.navigate_remote_subview(RemoteSubView::SshPicker(ssh), cx);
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
            let hosts = (0..15).map(|i| format!("ssh-node-{i}.internal")).collect();
            let mut ssh = SshPickerState::new(hosts);
            ssh.error_message = Some(long_error);
            shell.navigate_remote_subview(RemoteSubView::SshPicker(ssh), cx);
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

    #[test]
    fn stage7a_build_initial_session_resolves_workspace_id_file_cmd_dir_and_query() {
        use clap::Parser;
        use uwu_core_workspace::ViewerPrefs;
        use uwu_ui_core::cli::CliArgs;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let mut store = WorkspaceStore::default();
        let mut saved_ws = Workspace::new(
            "api-service",
            WorkspaceLocation::local("/tmp/api-service"),
            SourceType::Process,
        );
        saved_ws.command_str = "cargo run --bin api".to_string();
        saved_ws
            .env_vars
            .insert("RUST_LOG".to_string(), "debug".to_string());
        let saved_id = saved_ws.id;
        store.add_or_update(saved_ws.clone());

        let saved_key = WorkspaceStore::viewer_key(
            &saved_ws.location,
            saved_ws.source_type,
            &saved_ws.file_path,
        );
        let prefs = ViewerPrefs {
            filter_history: vec!["level:info".to_string()],
            inspector_width_ratio: 0.42,
            ..ViewerPrefs::default()
        };
        store.upsert_viewer_prefs(saved_key, prefs);

        // 1. --workspace-id restores saved workspace, env_vars, and saved viewer_prefs
        let cli_ws_id =
            CliArgs::try_parse_from(["uwu-gui", "--workspace-id", &saved_id.to_string()])
                .expect("parse --workspace-id");
        let (sess_ws, has_custom_ws, found_id) =
            GpuiShellRoot::build_initial_session(&cli_ws_id, &store);
        assert!(!has_custom_ws);
        assert_eq!(found_id, Some(saved_id));
        assert_eq!(sess_ws.session.id, saved_id);
        assert_eq!(sess_ws.session.name, "api-service");
        assert_eq!(
            sess_ws.session.source_config.command_str,
            "cargo run --bin api"
        );
        assert_eq!(
            sess_ws.session.env_vars.get("RUST_LOG").map(String::as_str),
            Some("debug")
        );
        assert_eq!(
            sess_ws.view.search.history.entries,
            vec!["level:info".to_string()]
        );
        assert!((sess_ws.view.shared.inspector.width_ratio - 0.42).abs() < 1e-4);

        // 2. --file + --query resolves file source with custom source flag and explicit query
        let cli_file =
            CliArgs::try_parse_from(["uwu-gui", "--file", "/tmp/app.log", "--query", "level:warn"])
                .expect("parse --file --query");
        let (sess_file, has_custom_file, _) =
            GpuiShellRoot::build_initial_session(&cli_file, &store);
        assert!(has_custom_file);
        assert_eq!(
            sess_file.session.source_config.source_type,
            SourceType::File
        );
        assert_eq!(sess_file.session.source_config.file_path, "/tmp/app.log");
        assert_eq!(sess_file.view.search.query, "level:warn");

        // 3. --cmd + --dir matching saved workdir preserves saved id & env_vars, clears saved query when no -q
        let cli_cmd_dir = CliArgs::try_parse_from([
            "uwu-gui",
            "--cmd",
            "cargo test --workspace",
            "--dir",
            "/tmp/api-service",
        ])
        .expect("parse --cmd --dir");
        let (sess_cmd, has_custom_cmd, found_cmd_id) =
            GpuiShellRoot::build_initial_session(&cli_cmd_dir, &store);
        assert!(has_custom_cmd);
        assert_eq!(found_cmd_id, Some(saved_id));
        assert_eq!(sess_cmd.session.id, saved_id);
        assert_eq!(
            sess_cmd.session.source_config.command_str,
            "cargo test --workspace"
        );
        assert_eq!(
            sess_cmd
                .session
                .env_vars
                .get("RUST_LOG")
                .map(String::as_str),
            Some("debug")
        );
        assert!(
            sess_cmd.view.search.query.is_empty(),
            "Custom source without explicit --query must clear saved viewer_prefs query"
        );

        // 4. --dir on an unknown folder extracts project name and sets has_custom_source = false
        let cli_dir = CliArgs::try_parse_from(["uwu-gui", "--dir", "/tmp/brand-new-project"])
            .expect("parse --dir");
        let (sess_dir, has_custom_dir, found_dir_id) =
            GpuiShellRoot::build_initial_session(&cli_dir, &store);
        assert!(!has_custom_dir);
        assert_eq!(found_dir_id, None);
        assert_eq!(sess_dir.session.name, "brand-new-project");
        assert_eq!(
            sess_dir.session.location.working_dir(),
            "/tmp/brand-new-project"
        );
    }

    #[gpui::test]
    fn stage7a_new_with_startup_filters_ephemeral_docker_and_restores_theme_and_open_tabs(
        cx: &mut TestAppContext,
    ) {
        use clap::Parser;
        use uwu_core_workspace::{DockerConnectionOptions, ViewerPrefs};
        use uwu_ui_core::cli::CliArgs;
        use uwu_ui_core::theme::THEME_TEST_MUTEX;

        let _theme_guard = THEME_TEST_MUTEX.lock().expect("theme mutex poisoned");
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let ws1 = Workspace::new(
            "alpha",
            WorkspaceLocation::local("/tmp"),
            SourceType::Process,
        );
        let ws2 = Workspace::new(
            "beta",
            WorkspaceLocation::local("/var/tmp"),
            SourceType::Process,
        );
        let mut docker_opts = DockerConnectionOptions::new("ephemeral-web", "/workspace");
        docker_opts.follow_container_logs = true;
        let ephemeral_ws = Workspace::new(
            "ephemeral-web",
            WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(docker_opts)),
            SourceType::Process,
        );

        let mut store = WorkspaceStore::default();
        store.active_theme = Some("catppuccin-mocha".to_string());
        store.add_or_update(ws1.clone());
        store.add_or_update(ws2.clone());
        store.recent_workspaces.push(ephemeral_ws.clone());
        store.open_workspace_ids = vec![ws1.id, ephemeral_ws.id, ws2.id];
        store.active_workspace_id = Some(ws2.id);

        let ws2_key = WorkspaceStore::viewer_key(&ws2.location, ws2.source_type, &ws2.file_path);
        let prefs = ViewerPrefs {
            filter_history: vec!["service:auth".to_string()],
            inspector_width_ratio: 0.37,
            ..ViewerPrefs::default()
        };
        store.upsert_viewer_prefs(ws2_key, prefs);

        let empty_cli = CliArgs::try_parse_from(["uwu-gui"]).expect("empty cli");
        let (view, cx) = cx.add_window_view(|window, cx| {
            GpuiShellRoot::new_with_startup(empty_cli, store, window, cx)
        });

        view.update(cx, |shell, cx| {
            assert_eq!(shell.theme().id, "catppuccin-mocha");
            assert!(
                !shell
                    .workspace_store()
                    .recent_workspaces
                    .iter()
                    .any(|w| w.id == ephemeral_ws.id),
                "Ephemeral follow_container_logs workspaces must be stripped on startup"
            );
            assert_eq!(shell.sessions().len(), 2);
            assert_eq!(shell.active_session().map(|s| s.session.id), Some(ws2.id));
            let active = shell.active_session().expect("active restored session");
            assert_eq!(
                active.view.search.history.entries,
                vec!["service:auth".to_string()]
            );
            assert!((active.view.shared.inspector.width_ratio - 0.37).abs() < 1e-4);
            // Restore default theme
            assert!(shell.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx));
        });
    }

    #[gpui::test]
    fn stage7a_quit_app_invokes_clean_shutdown_without_touching_disk_in_test_mode(
        cx: &mut TestAppContext,
    ) {
        use std::sync::atomic::AtomicBool;
        use uwu_core_workspace::DockerConnectionOptions;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let temp_store_path = std::env::temp_dir().join(format!(
            "uwulog_stage7a_quit_no_disk_{}.json",
            uuid::Uuid::new_v4()
        ));
        let _ = std::fs::remove_file(&temp_store_path);

        let ws1 = Workspace::new(
            "proj-a",
            WorkspaceLocation::local("/tmp"),
            SourceType::Process,
        );
        let ws2 = Workspace::new(
            "proj-b",
            WorkspaceLocation::local("/var/tmp"),
            SourceType::Process,
        );
        let mut docker_opts = DockerConnectionOptions::new("sidecar-log", "/app");
        docker_opts.follow_container_logs = true;
        let ephemeral = Workspace::new(
            "sidecar-log",
            WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(docker_opts)),
            SourceType::Process,
        );

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag_check = Arc::clone(&cancel_flag);
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws1.clone())), cx));
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws2.clone())), cx));
            // Attach a disk path AFTER opening workspaces so we strictly verify QuitApp never touches disk in tests.
            shell
                .workspace_store
                .set_storage_path(temp_store_path.clone());
            // Add an ephemeral container log tab that must be excluded from persisted open_workspace_ids
            shell.sessions.push(GuiSession::from_workspace(
                &ephemeral,
                DEFAULT_WORKSPACE_CAPACITY,
                DEFAULT_WORKSPACE_DISPLAY_LIMIT,
            ));
            // Attach an in-flight SSH task that must be cancelled on QuitApp
            let dummy_task = cx.spawn(async move |_this, _cx| {});
            shell.remote_ssh_session = Some(ActiveSshSession::new(cancel_flag, dummy_task));
            shell
                .remote_modal_state
                .navigate(RemoteSubView::SshPicker(SshPickerState {
                    stage: SshPickerStage::Connecting {
                        status_message: "Connecting...".to_string(),
                    },
                    ..SshPickerState::new(vec![])
                }));

            assert!(shell.dispatch_action(AppAction::QuitApp, cx));
            assert!(shell.should_quit);
            assert!(
                cancel_flag_check.load(Ordering::SeqCst),
                "QuitApp must cancel active SSH sessions"
            );
            assert!(shell.remote_ssh_session.is_none());
            assert_eq!(shell.remote_modal_state.subview, RemoteSubView::List);
            assert_eq!(
                shell.workspace_store().open_workspace_ids,
                vec![ws2.id, ws1.id],
                "QuitApp must record non-ephemeral open workspace IDs"
            );
            assert_eq!(
                shell.workspace_store().active_workspace_id,
                Some(ws2.id),
                "QuitApp must record active workspace ID"
            );
            assert_eq!(
                shell.workspace_store().active_theme.as_deref(),
                Some(shell.theme().id.as_str())
            );
            let ws2_key =
                WorkspaceStore::viewer_key(&ws2.location, ws2.source_type, &ws2.file_path);
            assert!(
                shell.workspace_store().get_viewer_prefs(&ws2_key).is_some(),
                "QuitApp must upsert viewer_prefs for open sessions"
            );
        });

        assert!(
            !temp_store_path.exists(),
            "QuitApp must NOT write WorkspaceStore to disk under #[cfg(test)]"
        );
    }

    #[gpui::test]
    fn stage7a_100k_rows_and_10kb_ansi_median_frame_time(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let big_ansi_payload = format!(
            "\x1b[31mERROR\x1b[0m {}",
            "{\"payload\":\"0123456789abcdef\"}".repeat(350)
        );
        assert!(big_ansi_payload.len() >= 10_000);

        let ws = Workspace::new(
            "stage7a-100k",
            WorkspaceLocation::local("/tmp/stage7a-100k"),
            SourceType::Process,
        );
        view.update(cx, |root, cx| {
            assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            if let Some(session) = root.active_session_mut() {
                let mut logs = Vec::with_capacity(100_000);
                for i in 1..=100_000u64 {
                    let msg = if i % 1000 == 0 {
                        big_ansi_payload.clone()
                    } else {
                        format!("\x1b[32mINFO\x1b[0m synthetic virtualized log row #{i}")
                    };
                    logs.push(make_stage3_log(i, "ERROR", &msg));
                }
                session.view.stream_mut(ActiveTab::Filtered).cached_logs = logs;
            }
            cx.notify();
        });
        cx.run_until_parked();

        let mut frame_durations = Vec::with_capacity(5);
        for _ in 0..5 {
            let start = Instant::now();
            view.update(cx, |root, cx| {
                let _ = root.dispatch_action(AppAction::NavigateDown, cx);
            });
            cx.run_until_parked();
            frame_durations.push(start.elapsed());
        }
        frame_durations.sort();
        let median = frame_durations[frame_durations.len() / 2];
        let median_ms = median.as_secs_f64() * 1000.0;
        eprintln!(
            "[stage7a-perf] 100k-row + 10KB ANSI median frame time: {median_ms:.3}ms (samples={frame_durations:?})"
        );
        let budget_ms = if cfg!(debug_assertions) { 50.0 } else { 16.6 };
        assert!(
            median_ms < budget_ms,
            "100k-row median frame time {median_ms:.3}ms exceeded budget {budget_ms:.1}ms"
        );
    }

    #[gpui::test]
    fn stage7_r2_live_log_streaming_incremental_and_schema_sync_without_touching_query(
        cx: &mut TestAppContext,
    ) {
        use uwu_core_schema::{RawLogEntry, RawPayload};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "live-stream-r2",
            WorkspaceLocation::local("/tmp"),
            SourceType::Process,
        );
        let engine_tx = view.update(cx, |root, cx| {
            assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            let session = root.active_session_mut().expect("active session");
            session.session.is_source_running = true;
            session.open_unfiltered_stream(None);
            session.switch_tab(ActiveTab::Filtered);
            let tx = session.session.engine.get_channel();
            root.ensure_session_pump(cx);
            assert!(root.is_session_pump_active());
            tx
        });

        for i in 1..=5 {
            engine_tx
                .try_send(RawLogEntry {
                    payload: RawPayload::Text(format!(
                        r#"{{"level":"INFO","service":"billing","msg":"streamed row {i}"}}"#
                    )),
                })
                .expect("send raw log");
        }

        // Wait for Tokio ingestion + session pump incremental scan -> AppEvent::IncrementalLogsReady
        let mut streamed_ok = false;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(10));
            cx.background_executor.advance_clock(SESSION_PUMP_INTERVAL);
            cx.run_until_parked();
            let (filtered_len, raw_len, has_service_field) = view.read_with(cx, |root, _| {
                let s = root.active_session().expect("active session");
                (
                    s.view.main_tab().stream.cached_logs.len(),
                    s.view.raw_tab().map_or(0, |r| r.stream.cached_logs.len()),
                    s.view.search.schema_cache.contains_key("service"),
                )
            });
            if filtered_len == 5 && raw_len == 5 && has_service_field {
                streamed_ok = true;
                break;
            }
        }
        assert!(
            streamed_ok,
            "Live logs must stream into Filtered & Raw cached_logs and sync schema without touching query"
        );

        // Stop source and wait for env load to complete, then verify pump exits and idle renders stay 0
        view.update(cx, |root, cx| {
            assert!(root.dispatch_action(AppAction::StopSource, cx));
        });
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(10));
            cx.background_executor.advance_clock(SESSION_PUMP_INTERVAL);
            cx.run_until_parked();
            let active = view.read_with(cx, |root, _| root.is_session_pump_active());
            if !active {
                break;
            }
        }
        view.read_with(cx, |root, _| {
            assert!(
                !root.is_session_pump_active(),
                "Session pump must exit cleanly once source stops and env finishes loading"
            );
        });
        let renders_before_idle = view.read_with(cx, |root, _| root.render_count());
        for _ in 0..5 {
            cx.background_executor.advance_clock(SESSION_PUMP_INTERVAL);
            cx.run_until_parked();
        }
        let renders_after_idle = view.read_with(cx, |root, _| root.render_count());
        assert_eq!(
            renders_after_idle, renders_before_idle,
            "Zero spurious renders must occur after pump exits into idle state"
        );
    }

    #[gpui::test]
    fn stage7_r2_env_load_transitions_from_loading_to_ready_and_pump_exits_idle(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "env-load-r2",
            WorkspaceLocation::local("/tmp"),
            SourceType::Process,
        );
        view.update(cx, |root, cx| {
            assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            let s = root.active_session().expect("active session");
            assert!(
                matches!(s.session.env_status, EnvLoadStatus::Loading { .. }),
                "OpenWorkspace must initiate environment loading"
            );
            assert!(
                root.is_session_pump_active(),
                "Session pump must be active while env is loading"
            );
        });

        let mut env_ready = false;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(10));
            cx.background_executor.advance_clock(SESSION_PUMP_INTERVAL);
            cx.run_until_parked();
            let (is_ready, pump_active) = view.read_with(cx, |root, _| {
                let s = root.active_session().expect("active session");
                (
                    matches!(s.session.env_status, EnvLoadStatus::Ready { .. }),
                    root.is_session_pump_active(),
                )
            });
            if is_ready && !pump_active {
                env_ready = true;
                break;
            }
        }
        assert!(
            env_ready,
            "env_status must transition from Loading to Ready and deactivate the pump"
        );

        let settled_renders = view.read_with(cx, |root, _| root.render_count());
        for _ in 0..5 {
            cx.background_executor.advance_clock(SESSION_PUMP_INTERVAL);
            cx.run_until_parked();
        }
        assert_eq!(
            view.read_with(cx, |root, _| root.render_count()),
            settled_renders,
            "Idle shell after env Ready must emit zero spurious repaints"
        );
    }

    #[gpui::test]
    fn stage7_r2_new_with_startup_dispatches_initial_search_when_needs_search(
        cx: &mut TestAppContext,
    ) {
        use clap::Parser;
        use uwu_ui_core::cli::CliArgs;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let cli = CliArgs::try_parse_from([
            "uwu-gui",
            "-c",
            "echo startup-ok",
            "-d",
            "/tmp",
            "-q",
            "level:error",
        ])
        .expect("valid cli");
        let store = WorkspaceStore::default();
        let (view, cx) = cx
            .add_window_view(|window, cx| GpuiShellRoot::new_with_startup(cli, store, window, cx));
        cx.run_until_parked();

        view.update(cx, |root, _cx| {
            let active = root.active_session().expect("active session");
            assert!(
                !active.view.search.needs_search,
                "new_with_startup must consume needs_search by dispatching spawn_search"
            );
            assert!(
                active.view.search.active_query_id >= 1,
                "new_with_startup must advance active_query_id via spawn_search"
            );
            assert!(
                root.is_session_pump_active(),
                "new_with_startup with active source/env must start the session pump"
            );
            root.shutdown_and_persist(false);
        });
    }

    #[gpui::test]
    fn stage7_r2_load_workspace_and_open_workspace_apply_target_viewer_prefs_and_env(
        cx: &mut TestAppContext,
    ) {
        use uwu_core_workspace::ViewerPrefs;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws_a = Workspace::new(
            "ws-alpha",
            WorkspaceLocation::local("/tmp/r2-alpha"),
            SourceType::Process,
        );
        let ws_b = Workspace::new(
            "ws-beta",
            WorkspaceLocation::local("/tmp/r2-beta"),
            SourceType::Process,
        );
        let prefs_a = ViewerPrefs {
            filter_history: vec!["from:alpha".to_string()],
            inspector_width_ratio: 0.28,
            ..ViewerPrefs::default()
        };
        let prefs_b = ViewerPrefs {
            filter_history: vec!["from:beta".to_string()],
            inspector_width_ratio: 0.44,
            ..ViewerPrefs::default()
        };

        view.update(cx, |root, cx| {
            root.workspace_store_mut()
                .upsert_viewer_prefs(ws_a.viewer_key(), prefs_a);
            root.workspace_store_mut()
                .upsert_viewer_prefs(ws_b.viewer_key(), prefs_b);

            // 1. OpenWorkspace must apply saved ViewerPrefs for ws_a and start env load + pump
            assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_a.clone())), cx));
            let s = root.active_session_mut().expect("opened ws_a");
            assert_eq!(
                s.view.search.history.entries,
                vec!["from:alpha".to_string()],
                "OpenWorkspace must apply persisted filter_history"
            );
            assert!(
                (s.view.shared.inspector.width_ratio - 0.28).abs() < 1e-4,
                "OpenWorkspace must apply persisted inspector_width_ratio"
            );
            assert!(matches!(
                s.session.env_status,
                EnvLoadStatus::Loading { .. }
            ));
            // Simulate a running source before LoadWorkspace replaces it
            s.session.is_source_running = true;

            // 2. LoadWorkspace must stop old source, apply ws_b, apply ws_b's ViewerPrefs, and load env
            assert!(root.dispatch_action(AppAction::LoadWorkspace(Box::new(ws_b.clone())), cx));
            let s = root.active_session().expect("loaded ws_b");
            assert!(
                !s.session.is_source_running,
                "LoadWorkspace must stop the previous workspace source first"
            );
            assert_eq!(s.session.name, "ws-beta");
            assert_eq!(
                s.view.search.history.entries,
                vec!["from:beta".to_string()],
                "LoadWorkspace must look up and apply the NEW workspace's ViewerPrefs"
            );
            assert!(
                (s.view.shared.inspector.width_ratio - 0.44).abs() < 1e-4,
                "LoadWorkspace must apply the NEW workspace's inspector_width_ratio"
            );
            assert!(matches!(
                s.session.env_status,
                EnvLoadStatus::Loading { .. }
            ));
            assert!(root.is_session_pump_active());

            root.shutdown_and_persist(false);
        });
    }

    #[gpui::test]
    fn stage7_r2_open_container_log_session_auto_starts_following_and_respects_user_stop(
        cx: &mut TestAppContext,
    ) {
        use uwu_core_workspace::DockerConnectionOptions;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let mut docker_opts = DockerConnectionOptions::new("r2-api-container", "/app");
        docker_opts.follow_container_logs = true;
        let container_ws = Workspace::new(
            "r2-api-container",
            WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(docker_opts)),
            SourceType::Process,
        );

        view.update(cx, |root, cx| {
            assert!(root.dispatch_action(
                AppAction::OpenContainerLogSession(Box::new(container_ws.clone())),
                cx
            ));
            let s = root.active_session().expect("container session");
            assert!(
                s.has_auto_started_source,
                "OpenContainerLogSession must mark has_auto_started_source = true"
            );
            assert!(
                s.session.is_source_running,
                "OpenContainerLogSession must auto-start follow_container_logs source"
            );
            assert!(
                root.is_session_pump_active(),
                "OpenContainerLogSession must start the reactive session pump"
            );

            // Stop manually -> re-selecting container session must NOT auto-restart
            assert!(root.dispatch_action(AppAction::StopSource, cx));
            assert!(root.dispatch_action(
                AppAction::OpenContainerLogSession(Box::new(container_ws)),
                cx
            ));
            let s = root.active_session().expect("container session");
            assert!(s.user_stopped_source);
            assert!(
                !s.session.is_source_running,
                "OpenContainerLogSession must respect user_stopped_source"
            );
            root.shutdown_and_persist(false);
        });
    }

    #[gpui::test]
    fn stage7_r2_secondary_window_inherits_store_and_prefs_and_csd_close_keeps_primary_open(
        cx: &mut TestAppContext,
    ) {
        use uwu_core_workspace::ViewerPrefs;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let primary_handle = cx.add_window(GpuiShellRoot::new);

        let ws_secondary = Workspace::new(
            "secondary-proj",
            WorkspaceLocation::local("/tmp/r2-secondary"),
            SourceType::Process,
        );
        let ws_other_recent = Workspace::new(
            "other-recent",
            WorkspaceLocation::local("/tmp/r2-other"),
            SourceType::Process,
        );
        let secondary_prefs = ViewerPrefs {
            filter_history: vec!["env:prod".to_string()],
            inspector_width_ratio: 0.43,
            ..ViewerPrefs::default()
        };

        primary_handle
            .update(cx, |root, _window, cx| {
                let store = root.workspace_store_mut();
                store.active_theme = Some("tokyo-night".to_string());
                store.add_or_update(ws_other_recent.clone());
                store
                    .ssh_connections
                    .push(uwu_core_workspace::SshConnection::new(
                        "ops@prod.example.com",
                    ));
                store.upsert_viewer_prefs(ws_secondary.viewer_key(), secondary_prefs);

                assert!(root.dispatch_action(
                    AppAction::OpenWorkspaceInNewWindow(Box::new(ws_secondary.clone())),
                    cx
                ));
            })
            .expect("update primary window");
        cx.run_until_parked();

        let windows = cx.windows();
        assert_eq!(
            windows.len(),
            2,
            "OpenWorkspaceInNewWindow must open a secondary window alongside primary"
        );
        let primary_any: gpui::AnyWindowHandle = primary_handle.into();
        let secondary_handle = windows
            .into_iter()
            .find(|w| *w != primary_any)
            .expect("secondary window handle")
            .downcast::<GpuiShellRoot>()
            .expect("secondary window root is GpuiShellRoot");

        // Verify secondary window inherited WorkspaceStore, ViewerPrefs, env load & pump
        secondary_handle
            .update(cx, |sec_shell, window, cx| {
                assert_eq!(
                    sec_shell.workspace_store().active_theme.as_deref(),
                    Some("tokyo-night"),
                    "Secondary window must inherit active_theme in WorkspaceStore"
                );
                assert_eq!(
                    sec_shell.workspace_store().ssh_connections.len(),
                    1,
                    "Secondary window must inherit ssh_connections"
                );
                assert!(
                    sec_shell
                        .workspace_store()
                        .recent_workspaces
                        .iter()
                        .any(|w| w.id == ws_other_recent.id),
                    "Secondary window must inherit recent_workspaces"
                );
                let active = sec_shell
                    .active_session()
                    .expect("secondary active session");
                assert_eq!(
                    active.view.search.history.entries,
                    vec!["env:prod".to_string()],
                    "Secondary window must apply saved filter_history ViewerPrefs"
                );
                assert!(
                    (active.view.shared.inspector.width_ratio - 0.43).abs() < 1e-4,
                    "Secondary window must apply saved inspector_width_ratio ViewerPrefs"
                );
                assert!(matches!(
                    active.session.env_status,
                    EnvLoadStatus::Loading { .. }
                ));
                assert!(sec_shell.is_session_pump_active());

                // Trigger CSD close on the secondary window -> must close ONLY secondary window
                sec_shell.handle_window_close_request(window, cx);
            })
            .expect("update secondary window");
        cx.run_until_parked();

        assert_eq!(
            cx.windows().len(),
            1,
            "Closing secondary window via CSD close must remove ONLY the secondary window"
        );
        primary_handle
            .update(cx, |root, _window, _cx| {
                assert!(
                    !root.should_quit(),
                    "Closing secondary window must NOT quit the primary window / entire app"
                );
            })
            .expect("read primary window");

        // Closing the last remaining window must dispatch QuitApp
        primary_handle
            .update(cx, |root, window, cx| {
                root.handle_window_close_request(window, cx);
            })
            .expect("close primary window");
        cx.run_until_parked();
        primary_handle
            .update(cx, |root, _window, _cx| {
                assert!(
                    root.should_quit(),
                    "Closing the last remaining window must dispatch QuitApp"
                );
            })
            .expect("verify primary quit");
    }
}
