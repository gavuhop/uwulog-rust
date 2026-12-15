//! Pure GPUI Application Shell root entity (`GpuiShellRoot`) and workspace coordinator.

mod actions;
mod overlays;
mod persistence;
mod pointer_and_drag;
mod pump;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use actions::key_action_to_app_action;

use crate::components::menu_popup::{
    render_main_menu_popup_interactive, MainMenuCallbacks, ThemeSubmenuPreviewState,
};
use crate::components::ui::{TextInputEntity, TextInputEvent, TextInputState};
use crate::theme::{active_gpui_theme, switch_gpui_theme, GlobalGpuiTheme, GpuiTheme};
use crate::views::detail::fields::{render_field_context_menu_interactive, OpenFieldContextMenu};
use crate::views::detail::{
    DetailInspectorEvent, DetailInspectorView, DETAIL_MAX_WIDTH, DETAIL_MIN_WIDTH,
};
use crate::views::header::devcontainer::{
    render_source_switcher_popup_with_bounds, ActiveContainerSessionInfo,
    LocalDevContainerProbeCache, SwitcherContainersState,
};
use crate::views::header::search_bar::SEARCH_BAR_PLACEHOLDER;
use crate::views::header::{TitleBarEvent, TitleBarView};
use crate::views::modals::about::{AboutModal, AboutModalEvent};
use crate::views::modals::columns::{ColumnsModal, ColumnsModalEvent};
use crate::views::modals::keymap::{KeymapModal, KeymapModalEvent, KeymapModalState};
use crate::views::modals::launch::{validate_launch_draft, LaunchModal, LaunchModalEvent};
use crate::views::modals::project_picker::{
    filter_project_picker_entries, render_project_picker_popup_interactive, ProjectPickerCallbacks,
    ProjectPickerSessionInfo,
};
use crate::views::remote_servers::{RemoteModalState, RemoteServersModal, RemoteServersModalEvent};
use crate::views::table::autoscroll::{
    pick_autoscroll_direction, AutoScrollDirection, AutoScrollState,
};
use crate::views::table::context_menu::{
    build_cell_menu_items, render_cell_context_menu_interactive, CellMenuContext,
};
use crate::views::table::header::{
    clamp_column_width, compute_column_spans, find_drop_target_idx, total_visible_columns_width,
    ColumnResizeDrag,
};
use crate::views::table::{compute_scrollbar_click_ratio, LogTableEvent, LogTableView};
use crate::views::{
    build_buffer_overflow_toast, build_field_collision_toast, render_shell_body_interactive,
    should_trigger_reverse_pagination, OpenCellContextMenu, ShellCallbacks, ShellSearchView,
    TableSessionScrollState, ToastDismiss, ToastItem, ToastStackState, WindowControlsPlatform,
    MAX_VISIBLE_TOASTS, TABLE_ROW_HEIGHT,
};
use gpui::{
    div, point, px, size, App, AppContext, Bounds, ClipboardItem, Context, Entity, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, ScrollEvent, Size, Styled, Task,
    Window,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager};
use uwu_core_workspace::{
    extract_project_name, AppSettings, EnvLoadStatus, RemoteConnectionOptions, SourceConfig,
    SourceType, Workspace, WorkspaceLocation, WorkspaceSession, WorkspaceStore,
    DEFAULT_UI_ZOOM_FACTOR,
};
use uwu_driver_transport::DockerTransport;
use uwu_icons::IconName;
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
/// Total horizontal chrome inside the header search input (left origin + 8px right padding).
const SEARCH_INPUT_HORIZONTAL_CHROME: f32 = 34.0;

/// Active modal entity hosted by [`GpuiShellRoot`]. Dropping this drops all modal state & tasks.
pub(crate) enum ActiveModal {
    About(Entity<AboutModal>),
    Launch(Entity<LaunchModal>),
    Columns(Entity<ColumnsModal>),
    Keymap(Entity<KeymapModal>),
    Remote(Entity<RemoteServersModal>),
}

/// Root pure-GPUI entity hosting theme state, keymap context, overlays, toasts, and reactive Tokio event bridge.
pub struct GpuiShellRoot {
    pub(super) focus_handle: FocusHandle,
    pub(super) title_bar: Entity<TitleBarView>,
    pub(super) log_table: Entity<LogTableView>,
    pub(super) detail_inspector: Entity<DetailInspectorView>,
    pub(super) modal_focus_handle: FocusHandle,
    pub(super) previous_focus_handle: Option<FocusHandle>,
    pub(super) pending_focus_restore: Option<FocusHandle>,
    pub(super) theme: GpuiTheme,
    pub(super) keymap: KeymapManager,
    pub(crate) overlays: OverlayStack,
    pub(super) toasts: ToastStackState,
    pub(super) sessions: Vec<GuiSession>,
    pub(super) active_session_index: usize,
    pub(super) table_scrolls: HashMap<uuid::Uuid, TableSessionScrollState>,
    pub(super) cell_context_menu: Option<OpenCellContextMenu>,
    pub(super) field_context_menu: Option<OpenFieldContextMenu>,
    pub(super) column_resize_drag: Option<ColumnResizeDrag>,
    pub(super) detail_resize_drag: Option<(f32, f32)>,
    pub(super) header_drag_pointer_x: Option<f32>,
    pub(super) header_drag_pointer_y: Option<f32>,
    pub(super) autoscroll: Option<(AutoScrollState, AutoScrollDirection)>,
    pub(super) autoscroll_pointer: Option<(f32, f32)>,
    pub(super) autoscroll_stepped_on_move: bool,
    pub(super) vscrollbar_dragging: bool,
    pub(super) hscrollbar_dragging: bool,
    pub(super) pending_reverse_pagination_check: bool,
    pub(super) search_input: TextInputState,
    pub(super) search_input_entity: Entity<TextInputEntity>,
    pub(crate) search_focused: bool,
    pub(super) autocomplete_scroll_handle: gpui::ScrollHandle,
    pub(super) theme_menu_item_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) project_picker_input: Entity<TextInputEntity>,
    pub(super) project_picker_selected_index: usize,
    pub(super) project_picker_show_selection: bool,
    pub(super) theme_preview: ThemeSubmenuPreviewState,
    pub(super) source_switcher_state: SwitcherContainersState,
    pub(super) devcontainer_probe_cache: LocalDevContainerProbeCache,
    pub(super) source_switcher_scan_task: Option<Task<()>>,
    pub(super) last_viewport_width: f32,
    pub(super) zoom_factor: f32,
    pub(crate) active_modal: Option<ActiveModal>,
    pub(super) _modal_subscription: Option<gpui::Subscription>,
    pub(super) keymap_modal_state_compat: Option<KeymapModalState>,
    pub(super) keymap_compat_dirty: bool,
    pub(super) launch_modal_draft_compat: Option<SourceConfig>,
    pub(super) launch_compat_dirty: bool,
    pub(super) columns_initial_compat: Option<Vec<uwu_ui_core::state::ColumnItem>>,
    pub(super) remote_modal_state_compat: RemoteModalState,
    pub(super) remote_compat_dirty: bool,
    pub(super) remote_placement_compat: RemoteModalPlacement,
    pub(crate) workspace_store: WorkspaceStore,
    pub(crate) app_settings: AppSettings,
    pub(super) platform: WindowControlsPlatform,
    pub(super) should_quit: bool,
    pub(super) render_count: u64,
    pub(super) event_tx: tokio_mpsc::UnboundedSender<AppEvent>,
    pub(super) event_rx: Arc<Mutex<tokio_mpsc::UnboundedReceiver<AppEvent>>>,
    pub(super) _event_bridge_task: Task<()>,
    pub(super) session_pump_task: Option<Task<()>>,
    pub(super) incremental_in_flight: HashSet<uuid::Uuid>,
}

impl GpuiShellRoot {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        #[cfg(target_os = "macos")]
        window.set_native_titlebar_visibility(false);

        let focus_handle = cx.focus_handle();
        let modal_focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let shell_weak = cx.entity().downgrade();
        let title_bar = cx.new(|cx| TitleBarView::new(shell_weak.clone(), cx));
        let log_table = cx.new(|cx| LogTableView::new(shell_weak.clone(), cx));
        let detail_inspector = cx.new(|cx| DetailInspectorView::new(shell_weak, cx));

        cx.subscribe_in(
            &title_bar,
            window,
            |this, _, event, window, cx| match event {
                TitleBarEvent::Action(action) => {
                    this.dispatch_action_in_window(action.clone(), Some(window), cx);
                }
                TitleBarEvent::WindowClose => {
                    this.handle_window_close_request(window, cx);
                }
            },
        )
        .detach();

        cx.subscribe(&log_table, |this, _, event, cx| match event {
            LogTableEvent::Action(action) => {
                this.dispatch_action(action.clone(), cx);
            }
            LogTableEvent::RowClick(ev) => {
                this.close_cell_context_menu(cx);
                this.blur_search(cx);
                this.dispatch_action(AppAction::SelectLog(Some(Box::new(ev.clone()))), cx);
                this.dispatch_action(AppAction::Unlatch, cx);
            }
            LogTableEvent::OpenCellContextMenu(menu) => {
                this.open_cell_context_menu_at(menu.clone(), cx);
            }
            LogTableEvent::ScrollWheel(ev) => {
                this.handle_table_scroll_wheel(ev, cx);
            }
            LogTableEvent::MiddleDown(ox, oy) => {
                this.toggle_middle_autoscroll(*ox, *oy, cx);
            }
            LogTableEvent::BeginVScrollbarDrag(ratio) => {
                this.begin_vscrollbar_drag(*ratio, cx);
            }
            LogTableEvent::BeginHScrollbarDrag(ratio) => {
                this.begin_hscrollbar_drag(*ratio, cx);
            }
            LogTableEvent::BeginHeaderDrag {
                col_name,
                width,
                pointer_x,
                pointer_y,
            } => {
                this.begin_header_drag_at(col_name.clone(), *width, *pointer_x, *pointer_y, cx);
            }
            LogTableEvent::BeginColumnResize {
                col_name,
                start_width,
                pointer_x,
            } => {
                this.begin_column_resize(col_name.clone(), *start_width, *pointer_x, cx);
            }
        })
        .detach();

        cx.subscribe(&detail_inspector, |this, _, event, cx| match event {
            DetailInspectorEvent::Action(action) => {
                this.dispatch_action(action.clone(), cx);
            }
            DetailInspectorEvent::OpenFieldContextMenu(menu) => {
                this.open_field_context_menu_at(menu.clone(), cx);
            }
            DetailInspectorEvent::ToggleBeauty(beauty) => {
                if let Some(s) = this.active_session_mut() {
                    s.view.shared.inspector.is_beauty_payload = *beauty;
                    cx.notify();
                }
            }
            DetailInspectorEvent::CopyPayload(payload) => {
                cx.write_to_clipboard(ClipboardItem::new_string(payload.clone()));
                cx.notify();
            }
            DetailInspectorEvent::BeginResize(px_x) => {
                this.begin_detail_resize(*px_x, cx);
            }
        })
        .detach();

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

        let theme = active_gpui_theme();
        cx.set_global(GlobalGpuiTheme(theme.clone()));

        let search_input_entity = cx.new(|cx| {
            TextInputEntity::new("header-search-input", theme.clone(), cx)
                .with_leading_icon(IconName::MagnifyingGlass)
                .with_placeholder(SEARCH_BAR_PLACEHOLDER)
                .with_bordered(true)
                .with_dsl_highlighted(true)
        });
        cx.subscribe(
            &search_input_entity,
            |shell, entity, event, cx| match event {
                TextInputEvent::Changed(_) => {
                    shell.search_input = entity.read(cx).state().clone();
                    shell.sync_active_session_from_search_input(cx);
                    cx.notify();
                }
                TextInputEvent::Focused => {
                    if shell.active_session().is_some() && !shell.is_blocking_modal_open() {
                        shell.dismiss_transient_popups(cx);
                        shell.search_focused = true;
                        shell.refresh_search_autocomplete_for_active_session();
                        cx.notify();
                    }
                }
            },
        )
        .detach();

        let search_focus_handle = search_input_entity.read(cx).focus_handle(cx);
        cx.on_focus_in(&search_focus_handle, window, |shell, _window, cx| {
            if shell.active_session().is_some()
                && !shell.is_blocking_modal_open()
                && !shell.search_focused
            {
                shell.dismiss_transient_popups(cx);
                shell.search_focused = true;
                shell.refresh_search_autocomplete_for_active_session();
                cx.notify();
            }
        })
        .detach();
        cx.on_focus_out(
            &search_focus_handle,
            window,
            |shell, _event, _window, cx| {
                if shell.search_focused {
                    shell.search_focused = false;
                    cx.notify();
                }
            },
        )
        .detach();

        let project_picker_input = cx.new(|cx| {
            TextInputEntity::new("project-picker-search-input", theme.clone(), cx)
                .with_placeholder("Search projects...")
                .with_bordered(false)
                .with_width(Some(304.0))
        });
        cx.subscribe(&project_picker_input, |shell, _entity, event, cx| {
            if matches!(event, TextInputEvent::Changed(_)) {
                shell.project_picker_selected_index = 0;
                shell.project_picker_show_selection = false;
                cx.notify();
            }
        })
        .detach();

        Self {
            focus_handle,
            title_bar,
            log_table,
            detail_inspector,
            modal_focus_handle,
            previous_focus_handle: None,
            pending_focus_restore: None,
            theme,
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
            header_drag_pointer_y: None,
            autoscroll: None,
            autoscroll_pointer: None,
            autoscroll_stepped_on_move: false,
            vscrollbar_dragging: false,
            hscrollbar_dragging: false,
            pending_reverse_pagination_check: false,
            search_input: TextInputState::default(),
            search_input_entity,
            search_focused: false,
            autocomplete_scroll_handle: gpui::ScrollHandle::new(),
            theme_menu_item_bounds: Rc::new(Cell::new(None)),
            project_picker_input,
            project_picker_selected_index: 0,
            project_picker_show_selection: false,
            theme_preview: ThemeSubmenuPreviewState::default(),
            source_switcher_state: SwitcherContainersState::default(),
            devcontainer_probe_cache: LocalDevContainerProbeCache::default(),
            source_switcher_scan_task: None,
            last_viewport_width: 1280.0,
            zoom_factor: DEFAULT_UI_ZOOM_FACTOR,
            active_modal: None,
            _modal_subscription: None,
            keymap_modal_state_compat: None,
            keymap_compat_dirty: false,
            launch_modal_draft_compat: None,
            launch_compat_dirty: false,
            columns_initial_compat: None,
            remote_modal_state_compat: RemoteModalState::default(),
            remote_compat_dirty: false,
            remote_placement_compat: RemoteModalPlacement::TopCenter,
            workspace_store: WorkspaceStore::default(),
            app_settings: AppSettings::default(),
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
    pub fn app_settings(&self) -> &AppSettings {
        &self.app_settings
    }

    #[inline]
    pub fn app_settings_mut(&mut self) -> &mut AppSettings {
        &mut self.app_settings
    }

    #[inline]
    pub fn remote_modal_state(&self) -> &crate::views::remote_servers::RemoteModalState {
        &self.remote_modal_state_compat
    }

    #[inline]
    pub fn remote_modal_state_mut(
        &mut self,
    ) -> &mut crate::views::remote_servers::RemoteModalState {
        self.remote_compat_dirty = true;
        &mut self.remote_modal_state_compat
    }

    #[inline]
    pub fn remote_placement(&self) -> uwu_ui_core::overlay::RemoteModalPlacement {
        self.remote_placement_compat
    }

    #[inline]
    pub fn keymap_modal_state(&self) -> Option<&KeymapModalState> {
        self.keymap_modal_state_compat.as_ref()
    }

    #[inline]
    pub fn keymap_modal_state_mut(&mut self) -> Option<&mut KeymapModalState> {
        self.keymap_compat_dirty = true;
        self.keymap_modal_state_compat.as_mut()
    }

    #[inline]
    pub fn launch_modal_draft(&self) -> Option<&uwu_core_workspace::SourceConfig> {
        self.launch_modal_draft_compat.as_ref()
    }

    #[inline]
    pub fn launch_modal_draft_mut(&mut self) -> Option<&mut uwu_core_workspace::SourceConfig> {
        self.launch_compat_dirty = true;
        self.launch_modal_draft_compat.as_mut()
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

    #[inline]
    pub fn search_input(&self) -> &TextInputState {
        &self.search_input
    }

    #[inline]
    pub fn search_input_mut(&mut self) -> &mut TextInputState {
        &mut self.search_input
    }

    #[inline]
    pub fn search_input_entity(&self) -> &Entity<TextInputEntity> {
        &self.search_input_entity
    }

    #[inline]
    pub fn is_search_focused(&self) -> bool {
        self.search_focused
    }

    #[inline]
    pub fn search_input_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.search_input_entity.read(cx).bounds()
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
    pub(crate) fn last_viewport_width(&self) -> f32 {
        self.last_viewport_width
    }

    #[inline]
    pub(crate) fn header_drag_pointer_x(&self) -> Option<f32> {
        self.header_drag_pointer_x
    }

    #[inline]
    pub(crate) fn header_drag_pointer_y(&self) -> Option<f32> {
        self.header_drag_pointer_y
    }

    #[inline]
    pub(crate) fn active_column_resize_col(&self) -> Option<&str> {
        self.column_resize_drag
            .as_ref()
            .map(|d| d.col_name.as_str())
    }

    #[inline]
    pub(crate) fn autoscroll_state(&self) -> Option<(AutoScrollState, AutoScrollDirection)> {
        self.autoscroll
    }

    #[inline]
    pub(super) fn table_focus_handle(&self, cx: &App) -> FocusHandle {
        self.log_table.read(cx).focus_handle(cx)
    }

    #[inline]
    pub(super) fn detail_focus_handle(&self, cx: &App) -> FocusHandle {
        self.detail_inspector.read(cx).focus_handle(cx)
    }

    #[inline]
    pub(super) fn menu_button_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.title_bar.read(cx).menu_button_bounds()
    }

    #[inline]
    pub(super) fn project_button_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.title_bar.read(cx).project_button_bounds()
    }

    #[inline]
    pub(super) fn docker_switcher_button_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.title_bar.read(cx).docker_switcher_button_bounds()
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
}

impl Focusable for GpuiShellRoot {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GpuiShellRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count = self.render_count.saturating_add(1);
        window.set_rem_size(px(16.0 * self.zoom_factor * cx.text_scale_factor()));
        self.sync_active_input_focus(window, cx);
        if self.search_input_entity.read(cx).text() != self.search_input.text() {
            let mirrored = self.search_input.text().to_string();
            self.search_input_entity
                .update(cx, |input, cx| input.set_text(mirrored, cx));
        }

        let is_maximized = window.is_maximized();
        let is_window_active = window.is_window_active();
        let vp = window.viewport_size();
        self.last_viewport_width = f32::from(vp.width).max(1.0);
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let inner_search_width = self
            .search_input_entity
            .read(cx)
            .bounds()
            .map(|b| (f32::from(b.size.width) - SEARCH_INPUT_HORIZONTAL_CHROME).max(48.0))
            .unwrap_or_else(|| (f32::from(vp.width) - 560.0).max(80.0));
        self.search_input.ensure_caret_visible(inner_search_width);
        let visible_toasts = self.collect_visible_toasts();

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

        if self.autoscroll.is_some() {
            let already_stepped = std::mem::take(&mut self.autoscroll_stepped_on_move);
            if !already_stepped {
                if let Some((px_x, px_y)) = self.autoscroll_pointer {
                    self.step_autoscroll(px_x, px_y, cx);
                }
            }
            window.request_animation_frame();
        }

        self.sync_active_table_scroll(vp, cx);

        let table_content = self
            .active_session()
            .map(|_| self.log_table.clone().into_any_element());
        let detail_content = self.active_session().and_then(|s| {
            s.view
                .shared
                .inspector
                .selected_log
                .as_ref()
                .map(|_| self.detail_inspector.clone().into_any_element())
        });

        let weak_welcome = cx.entity().downgrade();
        let weak_body_click = cx.entity().downgrade();
        let weak_ac_select = cx.entity().downgrade();
        let weak_ac_hover = cx.entity().downgrade();
        let weak_hist_select = cx.entity().downgrade();
        let weak_hist_clear = cx.entity().downgrade();
        let weak_popup_dismiss = cx.entity().downgrade();
        let weak_overlay = cx.entity().downgrade();
        let weak_toast_action = cx.entity().downgrade();
        let weak_toast_dismiss = cx.entity().downgrade();

        let callbacks = ShellCallbacks {
            on_window_close: None,
            on_welcome_action: Some(Rc::new(move |action, window, cx| {
                let _ = weak_welcome.update(cx, |shell, cx| {
                    shell.dispatch_action_in_window(action.clone(), Some(window), cx);
                });
            })),
            on_header_action: None,
            on_search_input_paint: None,
            search_input_entity: Some(self.search_input_entity.clone()),
            on_body_click: Some(Rc::new(move |window, cx| {
                let _ = weak_body_click.update(cx, |shell, cx| {
                    shell.blur_search_in_window(Some(window), cx);
                });
            })),
            on_autocomplete_select: Some(Rc::new(move |idx, _item, window, cx| {
                let _ = weak_ac_select.update(cx, |shell, cx| {
                    shell.apply_autocomplete_selection_in_window(idx, Some(window), cx);
                });
            })),
            on_autocomplete_hover: Some(Rc::new(move |idx, _window, cx| {
                let _ = weak_ac_hover.update(cx, |shell, cx| {
                    shell.set_autocomplete_hovered_index(idx, cx);
                });
            })),
            autocomplete_scroll_handle: Some(self.autocomplete_scroll_handle.clone()),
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
            on_overlay_dismiss: Some(Rc::new(move |window, cx| {
                let _ = weak_overlay.update(cx, |shell, cx| {
                    shell.dispatch_action_in_window(AppAction::DismissTopLayer, Some(window), cx);
                });
            })),
            on_toast_action: Some(Rc::new(move |action, window, cx| {
                let _ = weak_toast_action.update(cx, |shell, cx| {
                    shell.dispatch_action_in_window(action.clone(), Some(window), cx);
                });
            })),
            on_toast_dismiss: Some(Rc::new(move |id, dismiss, _window, cx| {
                let _ = weak_toast_dismiss.update(cx, |shell, cx| {
                    shell.dismiss_toast(id, dismiss.clone(), cx);
                });
            })),
            table_content,
            detail_content,
            header_content: Some(self.title_bar.clone().into_any_element()),
            cell_context_menu: self.render_cell_menu_overlay(viewport_size, cx),
            field_context_menu: self.render_field_menu_overlay(viewport_size, cx),
            overlay_content: self.render_overlay_content(viewport_size, cx),
            table_focus_handle: Some(self.table_focus_handle(cx)),
            detail_focus_handle: Some(self.detail_focus_handle(cx)),
            modal_focus_handle: Some(self.modal_focus_handle.clone()),
            header_trigger_bounds: self.title_bar.read(cx).trigger_bounds().clone(),
        };

        let search_view = ShellSearchView {
            active_session_index: self.active_session_index,
            search_input: &self.search_input,
            search_focused: self.search_focused,
            is_columns_open: self.overlays.is_open(OverlayLayer::ColumnsModal),
            is_source_switcher_open: self.overlays.is_open(OverlayLayer::SourceSwitcher),
            is_remote_servers_open: self.overlays.is_open(OverlayLayer::RemoteServersModal),
            search_input_bounds: self.search_input_bounds(cx),
        };

        div()
            .id("uwu-gpui-shell-root")
            .key_context(KeyContext::Global.gpui_context_name())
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
                let columns_modal_dragging = matches!(
                    this.active_modal,
                    Some(ActiveModal::Columns(ref m)) if m.read(cx).is_dragging()
                );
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
            .font(crate::theme::ui_font())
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
