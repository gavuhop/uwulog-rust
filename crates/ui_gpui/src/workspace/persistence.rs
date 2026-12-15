//! Workspace persistence, initial session construction, clean shutdown, and multi-window launch.

use super::*;

impl GpuiShellRoot {
    pub(super) fn persist_session_into_store(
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
        let effective_capacity = cli
            .capacity
            .or_else(|| saved_ws.map(|ws| ws.capacity))
            .unwrap_or(uwu_core_workspace::DEFAULT_RING_BUFFER_CAPACITY);
        let effective_display_limit = cli
            .display_limit
            .or_else(|| saved_ws.map(|ws| ws.display_limit))
            .unwrap_or(uwu_core_workspace::DEFAULT_DISPLAY_LIMIT);

        let initial_session = if let (Some(ws), false) = (saved_ws, has_custom_source) {
            WorkspaceSession::from_workspace(ws, effective_capacity, effective_display_limit)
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
                capacity: effective_capacity,
                display_limit: effective_display_limit,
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

    pub fn shutdown_and_persist(&mut self, persist_to_disk: bool) {
        self.session_pump_task = None;
        self.incremental_in_flight.clear();

        for session in &mut self.sessions {
            session.session.stop_source();
        }

        self.active_modal = None;
        self._modal_subscription = None;
        self.source_switcher_scan_task = None;
        self.source_switcher_state.reset();

        self.app_settings.set_theme(self.theme.id.clone());
        self.app_settings.set_zoom_factor(self.zoom_factor);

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
            let _ = self.app_settings.save();
        }
    }

    pub(super) fn trigger_source_switcher_scan_if_docker(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn build_project_picker_sessions(&self) -> Vec<ProjectPickerSessionInfo> {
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

    pub(super) fn build_active_container_sessions(&self) -> Vec<ActiveContainerSessionInfo> {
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

    pub(super) fn open_workspace_window_async(&self, ws: Workspace, cx: &mut Context<Self>) {
        let mut inherited_store = self.workspace_store.clone();
        inherited_store.add_or_update(ws.clone());
        let inherited_settings = self.app_settings.clone();
        let inherited_zoom = self.zoom_factor;
        let prebuilt_session = tokio::runtime::Handle::try_current().ok().map(|rt| {
            let mut gui_session = GuiSession::from_workspace(&ws, ws.capacity, ws.display_limit);
            if let Some(prefs) = inherited_store.get_viewer_prefs(&gui_session.viewer_key()) {
                gui_session.apply_viewer_prefs(prefs);
            }
            gui_session.session.spawn_load_environment(&rt);
            gui_session
        });
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = crate::build_window_options(bounds);
        cx.spawn(async move |_this, cx| {
            let _ = cx
                .open_window(options, move |window, cx| {
                    let root_entity = cx.new(|cx| {
                        let mut root = GpuiShellRoot::new(window, cx);
                        root.workspace_store = inherited_store;
                        root.app_settings = inherited_settings;
                        root.zoom_factor = inherited_zoom;
                        window.set_rem_size(px(16.0 * root.zoom_factor * cx.text_scale_factor()));
                        if let Some(gui_session) = prebuilt_session {
                            root.sessions.insert(0, gui_session);
                            root.active_session_index = 0;
                            root.sync_search_input_from_active_session(cx);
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

    /// Constructs [`GpuiShellRoot`] with parsed CLI args and a persisted [`WorkspaceStore`]
    /// using default [`AppSettings`].
    pub fn new_with_startup(
        cli: uwu_ui_core::cli::CliArgs,
        store: WorkspaceStore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_startup_and_settings(cli, store, AppSettings::default(), window, cx)
    }

    /// Constructs [`GpuiShellRoot`] with parsed CLI args, a persisted [`WorkspaceStore`], and
    /// persisted [`AppSettings`], restoring active theme, UI zoom factor, open workspaces
    /// (or CLI target), and environment loaders.
    pub fn new_with_startup_and_settings(
        cli: uwu_ui_core::cli::CliArgs,
        mut store: WorkspaceStore,
        settings: AppSettings,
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

        if let Some(ref theme_id) = settings.theme {
            if !uwu_ui_core::theme::is_builtin_theme(theme_id) {
                let _ = uwu_ui_core::theme::load_theme_by_id(theme_id);
            }
            if let Some(gpui_theme) = switch_gpui_theme(theme_id) {
                cx.set_global(GlobalGpuiTheme(gpui_theme.clone()));
                shell.theme = gpui_theme;
            }
        }

        shell.zoom_factor = settings.effective_zoom_factor();
        window.set_rem_size(px(16.0 * shell.zoom_factor * cx.text_scale_factor()));
        shell.app_settings = settings;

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
                        let mut gui_session = GuiSession::from_workspace(
                            &ws,
                            cli.capacity.unwrap_or(ws.capacity),
                            cli.display_limit.unwrap_or(ws.display_limit),
                        );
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
        shell.sync_search_input_from_active_session(cx);
        if shell
            .active_session()
            .is_some_and(|s| s.view.search.needs_search)
        {
            shell.spawn_search(cx);
        }
        shell.ensure_session_pump(cx);
        shell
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
        self.detail_resize_drag = None;
        self.header_drag_pointer_x = None;
        self.header_drag_pointer_y = None;
        self.log_table
            .update(cx, |table, _| table.interaction_mut().clear_all_drags());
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
        self.sync_search_input_from_active_session(cx);
        cx.notify();
        true
    }

    pub(super) fn close_session_at(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if index >= self.sessions.len() {
            return false;
        }
        let mut removed = self.sessions.remove(index);
        removed.session.stop_source();
        self.incremental_in_flight.remove(&removed.session.id);
        let removed_id = removed.session.id;
        self.log_table.update(cx, |table, _| {
            let state = table.interaction_mut();
            state.scrolls.remove(&removed_id);
            state.clear_all_drags();
        });
        self.cell_context_menu = None;
        self.field_context_menu = None;
        self.detail_resize_drag = None;
        self.header_drag_pointer_x = None;
        self.header_drag_pointer_y = None;

        if self.sessions.is_empty() {
            self.active_session_index = 0;
            self.search_input_entity
                .update(cx, |input, cx| input.clear(cx));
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
            self.sync_search_input_from_active_session(cx);
        }
        true
    }
}
