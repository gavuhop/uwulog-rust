//! KeyAction mapping, AppAction dispatch, and keyboard event handling for [`GpuiShellRoot`].

use super::*;

/// Maps a resolved [`KeyAction`] to its corresponding [`AppAction`] with exhaustive matching.
pub(crate) fn key_action_to_app_action(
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

impl GpuiShellRoot {
    pub(super) fn copy_selected_log_to_clipboard(&self, cx: &mut Context<Self>) -> bool {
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

    pub(super) fn apply_columns_list(
        &mut self,
        columns: Option<Vec<uwu_ui_core::state::ColumnItem>>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(session) = self.active_session_mut() {
            if let Some(cols) = columns {
                if let Some(ref mut draft) = session.view.shared.columns.draft {
                    draft.columns = cols;
                } else {
                    session.view.shared.columns.columns = cols;
                }
            }
            session.view.shared.columns.apply_modal();
            let ws = session.session.to_workspace();
            let viewer_key = session.viewer_key();
            let viewer_prefs = session.to_viewer_prefs();
            self.workspace_store.add_or_update(ws);
            self.workspace_store
                .upsert_viewer_prefs(viewer_key, viewer_prefs);
        }
        self.columns_initial_compat = None;
        if matches!(self.active_modal, Some(ActiveModal::Columns(_))) {
            self.active_modal = None;
            self._modal_subscription = None;
        }
        self.overlays.close(OverlayLayer::ColumnsModal);
        self.restore_focus_after_overlay(window, cx);
        cx.notify();
        true
    }

    pub(super) fn apply_launch_config(
        &mut self,
        draft: SourceConfig,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if validate_launch_draft(&draft).is_err() {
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
            self.sync_search_input_from_active_session(cx);
            self.spawn_search(cx);
            self.ensure_session_pump(cx);
        }
        self.launch_modal_draft_compat = None;
        self.launch_compat_dirty = false;
        if matches!(self.active_modal, Some(ActiveModal::Launch(_))) {
            self.active_modal = None;
            self._modal_subscription = None;
        }
        self.overlays.close(OverlayLayer::LaunchModal);
        self.restore_focus_after_overlay(window, cx);
        cx.notify();
        true
    }

    pub fn dispatch_action(&mut self, action: AppAction, cx: &mut Context<Self>) -> bool {
        self.dispatch_action_in_window(action, None, cx)
    }

    pub(super) fn dispatch_action_in_window(
        &mut self,
        action: AppAction,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            AppAction::SwitchTheme(theme_id) => {
                if self.set_theme(&theme_id, cx) {
                    self.app_settings.set_theme(theme_id);
                    let _ = self.app_settings.save();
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
                    if self.keymap_compat_dirty {
                        if let Some(compat_state) = self.keymap_modal_state_compat.clone() {
                            if let Some(ActiveModal::Keymap(ref modal)) = self.active_modal {
                                modal.update(cx, |m, cx| m.set_state(compat_state, cx));
                            }
                        }
                        self.keymap_compat_dirty = false;
                    }
                    if let Some(ActiveModal::Keymap(ref modal)) = self.active_modal {
                        let dismissed_sub = modal.update(cx, |m, cx| m.dismiss_top_layer(cx));
                        self.keymap_modal_state_compat = Some(modal.read(cx).state().clone());
                        if dismissed_sub {
                            cx.notify();
                            return true;
                        }
                    }
                }
                if self.overlays.top() == Some(OverlayLayer::RemoteServersModal) {
                    if self.remote_compat_dirty {
                        let compat_state = self.remote_modal_state_compat.clone();
                        if let Some(ActiveModal::Remote(ref modal)) = self.active_modal {
                            modal.update(cx, |m, cx| m.set_state(compat_state, cx));
                        }
                        self.remote_compat_dirty = false;
                    }
                    if let Some(ActiveModal::Remote(ref modal)) = self.active_modal {
                        let stepped_back = modal.update(cx, |m, cx| m.dismiss_top_layer(cx));
                        self.remote_modal_state_compat = modal.read(cx).state().clone();
                        if stepped_back {
                            cx.notify();
                            return true;
                        }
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
                            self.project_picker_input
                                .update(cx, |input, cx| input.clear(cx));
                            self.project_picker_selected_index = 0;
                            self.project_picker_show_selection = false;
                        }
                        OverlayLayer::SourceSwitcher => {
                            self.source_switcher_scan_task = None;
                            self.source_switcher_state.reset();
                        }
                        OverlayLayer::LaunchModal => {
                            self.launch_modal_draft_compat = None;
                            self.launch_compat_dirty = false;
                            if matches!(self.active_modal, Some(ActiveModal::Launch(_))) {
                                self.active_modal = None;
                                self._modal_subscription = None;
                            }
                        }
                        OverlayLayer::ColumnsModal => {
                            if let Some(session) = self.active_session_mut() {
                                session.view.shared.columns.close_modal();
                            }
                            self.columns_initial_compat = None;
                            if matches!(self.active_modal, Some(ActiveModal::Columns(_))) {
                                self.active_modal = None;
                                self._modal_subscription = None;
                            }
                        }
                        OverlayLayer::KeymapModal => {
                            self.keymap_modal_state_compat = None;
                            self.keymap_compat_dirty = false;
                            if matches!(self.active_modal, Some(ActiveModal::Keymap(_))) {
                                self.active_modal = None;
                                self._modal_subscription = None;
                            }
                        }
                        OverlayLayer::AboutModal => {}
                        OverlayLayer::RemoteServersModal => {
                            self.close_remote_servers_internal();
                        }
                    }
                    if self.overlays.top().is_none() {
                        self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                    } else {
                        self.focus_active_overlay(window.as_deref_mut(), cx);
                    }
                    cx.notify();
                    true
                } else if self.search_focused {
                    self.blur_search_in_window(window.as_deref_mut(), cx);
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
                self.sync_search_input_from_active_session(cx);
                self.workspace_store.add_or_update(*ws);
                self.close_project_picker_internal(cx);
                self.ensure_session_pump(cx);
                cx.notify();
                true
            }
            AppAction::DeleteWorkspace(id) => {
                let before = self.workspace_store.recent_workspaces.len();
                self.workspace_store.remove(id);
                if self.workspace_store.recent_workspaces.len() != before {
                    self.clamp_project_picker_selection(cx);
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
                if self.active_session().is_some() {
                    self.dismiss_transient_popups(cx);
                    if let Some(session) = self.active_session_mut() {
                        session.view.search.focus_requested = false;
                    }
                    self.search_focused = true;
                    self.pending_focus_restore = None;
                    self.sync_search_input_from_active_session(cx);
                    self.search_input.select_all();
                    self.search_input_entity
                        .update(cx, |input, cx| input.select_all(cx));
                    self.refresh_search_autocomplete_for_active_session();
                    if let Some(w) = window.as_deref_mut() {
                        let search_handle = self.search_input_entity.read(cx).focus_handle(cx);
                        w.focus(&search_handle, cx);
                    }
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            AppAction::ToggleSearchHistory => {
                let was_open = self.active_session().map(|s| s.view.search.history.is_open);
                if let Some(was_open) = was_open {
                    if was_open {
                        if let Some(session) = self.active_session_mut() {
                            session.view.search.history.is_open = false;
                        }
                    } else {
                        self.dismiss_transient_popups(cx);
                        if let Some(session) = self.active_session_mut() {
                            session.view.search.history.is_open = true;
                            session.view.search.autocomplete.is_open = false;
                            session.view.search.autocomplete.suggestions.clear();
                        }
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
                    self.search_input.set_text(updated.clone());
                    self.search_input_entity
                        .update(cx, |input, cx| input.set_text(updated, cx));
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
                    self.search_input.set_text(updated.clone());
                    self.search_input_entity
                        .update(cx, |input, cx| input.set_text(updated, cx));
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
                    self.search_input_entity
                        .update(cx, |input, cx| input.clear(cx));
                    self.search_input_entity
                        .update(cx, |input, cx| input.clear(cx));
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
                let next_idx = if let Some(session) = self.active_session_mut() {
                    if session.view.search.autocomplete.is_open
                        && !session.view.search.autocomplete.suggestions.is_empty()
                    {
                        session.view.search.autocomplete.selected_index =
                            (session.view.search.autocomplete.selected_index + 1)
                                % session.view.search.autocomplete.suggestions.len();
                        Some(session.view.search.autocomplete.selected_index)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(idx) = next_idx {
                    self.autocomplete_scroll_handle.scroll_to_item(idx);
                    cx.notify();
                    return true;
                }
                false
            }
            AppAction::AutocompletePrev => {
                let prev_idx = if let Some(session) = self.active_session_mut() {
                    if session.view.search.autocomplete.is_open
                        && !session.view.search.autocomplete.suggestions.is_empty()
                    {
                        if session.view.search.autocomplete.selected_index == 0 {
                            session.view.search.autocomplete.selected_index =
                                session.view.search.autocomplete.suggestions.len() - 1;
                        } else {
                            session.view.search.autocomplete.selected_index -= 1;
                        }
                        Some(session.view.search.autocomplete.selected_index)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(idx) = prev_idx {
                    self.autocomplete_scroll_handle.scroll_to_item(idx);
                    cx.notify();
                    return true;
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
                            session.view.search.autocomplete.just_applied = false;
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
                    self.search_input.set_text(updated.clone());
                    self.search_input_entity
                        .update(cx, |input, cx| input.set_text(updated, cx));
                    self.autocomplete_scroll_handle.scroll_to_item(0);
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
                self.dismiss_transient_popups(cx);
                self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                self.search_focused = false;
                let draft = self
                    .active_session()
                    .map(|s| s.session.source_config.clone())
                    .unwrap_or_default();
                self.launch_modal_draft_compat = Some(draft.clone());
                self.launch_compat_dirty = false;
                let modal = cx
                    .new(|cx| LaunchModal::new(draft, self.keymap.clone(), self.theme.clone(), cx));
                let sub = cx.subscribe(&modal, |shell, _entity, event, cx| match event {
                    LaunchModalEvent::Apply(draft) => {
                        shell.apply_launch_config(draft.clone(), None, cx);
                    }
                    LaunchModalEvent::Cancel => {
                        shell.dispatch_action(AppAction::CloseLaunchModal, cx);
                    }
                });
                self._modal_subscription = Some(sub);
                self.active_modal = Some(ActiveModal::Launch(modal));
                self.overlays.push(OverlayLayer::LaunchModal);
                self.focus_active_overlay(window.as_deref_mut(), cx);
                cx.notify();
                true
            }
            AppAction::CloseLaunchModal => {
                let was_open = self.overlays.is_open(OverlayLayer::LaunchModal)
                    || self.launch_modal_draft_compat.is_some();
                self.overlays.close(OverlayLayer::LaunchModal);
                self.launch_modal_draft_compat = None;
                self.launch_compat_dirty = false;
                if matches!(self.active_modal, Some(ActiveModal::Launch(_))) {
                    self.active_modal = None;
                    self._modal_subscription = None;
                }
                if was_open {
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                    cx.notify();
                }
                was_open
            }
            AppAction::ApplyLaunchModal => {
                if self.launch_compat_dirty {
                    if let Some(d) = self.launch_modal_draft_compat.clone() {
                        if let Some(ActiveModal::Launch(ref modal)) = self.active_modal {
                            modal.update(cx, |m, cx| m.set_draft(d, cx));
                        }
                    }
                    self.launch_compat_dirty = false;
                }
                let draft = match self.active_modal {
                    Some(ActiveModal::Launch(ref modal)) => modal.read(cx).draft().clone(),
                    _ => {
                        self.overlays.close(OverlayLayer::LaunchModal);
                        return false;
                    }
                };
                self.apply_launch_config(draft, window, cx)
            }
            AppAction::OpenRemoteServersModal => {
                self.open_remote_servers_modal(RemoteModalPlacement::TopCenter, window, cx);
                true
            }
            AppAction::CloseRemoteServersModal => {
                let was_open = self.overlays.is_open(OverlayLayer::RemoteServersModal);
                self.close_remote_servers_internal();
                if was_open {
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                    cx.notify();
                }
                was_open
            }
            AppAction::ToggleRemoteServersModal => {
                if self.overlays.is_open(OverlayLayer::RemoteServersModal) {
                    self.close_remote_servers_internal();
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                    cx.notify();
                } else {
                    self.open_remote_servers_modal(RemoteModalPlacement::TopLeft, window, cx);
                }
                true
            }
            AppAction::OpenAboutModal => {
                self.dismiss_transient_popups(cx);
                self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                self.search_focused = false;
                let modal =
                    cx.new(|cx| AboutModal::new(self.keymap.clone(), self.theme.clone(), cx));
                let sub = cx.subscribe(&modal, |shell, _entity, event, cx| match event {
                    AboutModalEvent::Close => {
                        shell.dispatch_action(AppAction::CloseAboutModal, cx);
                    }
                });
                self._modal_subscription = Some(sub);
                self.active_modal = Some(ActiveModal::About(modal));
                self.overlays.push(OverlayLayer::AboutModal);
                self.focus_active_overlay(window.as_deref_mut(), cx);
                cx.notify();
                true
            }
            AppAction::CloseAboutModal => {
                let was_open = self.overlays.is_open(OverlayLayer::AboutModal);
                self.overlays.close(OverlayLayer::AboutModal);
                if matches!(self.active_modal, Some(ActiveModal::About(_))) {
                    self.active_modal = None;
                    self._modal_subscription = None;
                }
                if was_open {
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                    cx.notify();
                }
                was_open
            }
            AppAction::OpenColumnsModal => {
                let Some(session) = self.active_session_mut() else {
                    return false;
                };
                session.view.shared.columns.open_modal();
                let draft = session
                    .view
                    .shared
                    .columns
                    .draft
                    .clone()
                    .unwrap_or_default();
                let mut reset_state = session.view.shared.columns.clone();
                reset_state.reset_draft_to_defaults();
                let reset_columns = reset_state
                    .draft
                    .map(|d| d.columns)
                    .unwrap_or_else(|| draft.columns.clone());
                self.columns_initial_compat = Some(draft.columns.clone());

                self.dismiss_transient_popups(cx);
                self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                self.search_focused = false;
                let modal = cx.new(|cx| {
                    ColumnsModal::new(
                        draft,
                        reset_columns,
                        self.keymap.clone(),
                        self.theme.clone(),
                        cx,
                    )
                });
                let sub = cx.subscribe(&modal, |shell, _entity, event, cx| match event {
                    ColumnsModalEvent::Apply(columns) => {
                        shell.apply_columns_list(Some(columns.clone()), None, cx);
                    }
                    ColumnsModalEvent::Cancel => {
                        shell.dispatch_action(AppAction::CloseColumnsModal, cx);
                    }
                });
                self._modal_subscription = Some(sub);
                self.active_modal = Some(ActiveModal::Columns(modal));
                self.overlays.push(OverlayLayer::ColumnsModal);
                self.focus_active_overlay(window.as_deref_mut(), cx);
                cx.notify();
                true
            }
            AppAction::CloseColumnsModal => {
                let was_open = self.overlays.is_open(OverlayLayer::ColumnsModal);
                if let Some(session) = self.active_session_mut() {
                    session.view.shared.columns.close_modal();
                }
                self.columns_initial_compat = None;
                if matches!(self.active_modal, Some(ActiveModal::Columns(_))) {
                    self.active_modal = None;
                    self._modal_subscription = None;
                }
                self.overlays.close(OverlayLayer::ColumnsModal);
                if was_open {
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                    cx.notify();
                }
                was_open
            }
            AppAction::ApplyColumnsModal => {
                let modal_cols = match self.active_modal {
                    Some(ActiveModal::Columns(ref modal)) => {
                        Some(modal.read(cx).draft().columns.clone())
                    }
                    _ => None,
                };
                let use_session_draft = match (
                    self.active_session()
                        .and_then(|s| s.view.shared.columns.draft.as_ref()),
                    &self.columns_initial_compat,
                    &modal_cols,
                ) {
                    (Some(sd), Some(init), Some(mc)) => mc == init && sd.columns != *init,
                    (Some(_), _, None) => true,
                    _ => false,
                };
                let cols = if use_session_draft { None } else { modal_cols };
                self.apply_columns_list(cols, window, cx)
            }
            AppAction::OpenKeymapModal => {
                self.dismiss_transient_popups(cx);
                self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                self.search_focused = false;
                let modal = cx.new(|cx| KeymapModal::new(&self.keymap, self.theme.clone(), cx));
                self.keymap_modal_state_compat = Some(modal.read(cx).state().clone());
                self.keymap_compat_dirty = false;
                let sub = cx.subscribe(&modal, |shell, _entity, event, cx| match event {
                    KeymapModalEvent::Save(new_keymap) => {
                        shell.dispatch_action(AppAction::ApplyKeymapModal(new_keymap.clone()), cx);
                    }
                    KeymapModalEvent::Cancel => {
                        shell.dispatch_action(AppAction::CloseKeymapModal, cx);
                    }
                });
                self._modal_subscription = Some(sub);
                self.active_modal = Some(ActiveModal::Keymap(modal));
                self.overlays.push(OverlayLayer::KeymapModal);
                self.focus_active_overlay(window.as_deref_mut(), cx);
                cx.notify();
                true
            }
            AppAction::CloseKeymapModal => {
                let was_open = self.overlays.is_open(OverlayLayer::KeymapModal)
                    || self.keymap_modal_state_compat.is_some();
                self.overlays.close(OverlayLayer::KeymapModal);
                self.keymap_modal_state_compat = None;
                self.keymap_compat_dirty = false;
                if matches!(self.active_modal, Some(ActiveModal::Keymap(_))) {
                    self.active_modal = None;
                    self._modal_subscription = None;
                }
                if was_open {
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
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
                self.keymap_modal_state_compat = None;
                self.keymap_compat_dirty = false;
                if matches!(self.active_modal, Some(ActiveModal::Keymap(_))) {
                    self.active_modal = None;
                    self._modal_subscription = None;
                }
                self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                cx.notify();
                true
            }
            AppAction::ToggleMainMenu => {
                if self.overlays.is_open(OverlayLayer::MainMenu) {
                    self.close_main_menu_and_restore(cx);
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                } else {
                    self.dismiss_transient_popups(cx);
                    self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                    self.overlays.push(OverlayLayer::MainMenu);
                    self.focus_active_overlay(window.as_deref_mut(), cx);
                    cx.notify();
                }
                true
            }
            AppAction::CloseMainMenu => {
                let was_open = self.close_main_menu_and_restore(cx);
                if was_open {
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                }
                was_open
            }
            AppAction::ToggleProjectPicker => {
                if self.overlays.is_open(OverlayLayer::ProjectPicker) {
                    self.close_project_picker_internal(cx);
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                } else {
                    self.dismiss_transient_popups(cx);
                    self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                    self.project_picker_input
                        .update(cx, |input, cx| input.clear(cx));
                    self.project_picker_selected_index = 0;
                    self.project_picker_show_selection = false;
                    self.overlays.push(OverlayLayer::ProjectPicker);
                    self.focus_active_overlay(window.as_deref_mut(), cx);
                }
                cx.notify();
                true
            }
            AppAction::CloseProjectPicker => {
                let was_open = self.overlays.is_open(OverlayLayer::ProjectPicker);
                self.close_project_picker_internal(cx);
                if was_open {
                    self.restore_focus_after_overlay(window, cx);
                    cx.notify();
                }
                was_open
            }
            AppAction::ToggleSourceSwitcher => {
                if self.overlays.is_open(OverlayLayer::SourceSwitcher) {
                    self.close_source_switcher_internal();
                    self.restore_focus_after_overlay(window.as_deref_mut(), cx);
                } else {
                    self.dismiss_transient_popups(cx);
                    self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
                    self.overlays.push(OverlayLayer::SourceSwitcher);
                    self.focus_active_overlay(window.as_deref_mut(), cx);
                    self.trigger_source_switcher_scan_if_docker(cx);
                }
                cx.notify();
                true
            }
            AppAction::CloseSourceSwitcher => {
                let was_open = self.overlays.is_open(OverlayLayer::SourceSwitcher);
                self.close_source_switcher_internal();
                if was_open {
                    self.restore_focus_after_overlay(window, cx);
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
                if let Some(selected) = self
                    .detail_inspector
                    .read(cx)
                    .selected_text()
                    .map(str::to_string)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    return true;
                }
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
                    self.search_input_entity
                        .update(cx, |input, cx| input.clear(cx));
                    self.search_input_entity
                        .update(cx, |input, cx| input.clear(cx));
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
                self.close_project_picker_internal(cx);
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
                                let _ = self.close_session_at(i, cx);
                            }
                            self.clamp_project_picker_selection(cx);
                            cx.notify();
                            return true;
                        }
                    }
                }
                let closed = self.close_session_at(idx, cx);
                if closed {
                    self.clamp_project_picker_selection(cx);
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
                    let _ = self.close_session_at(pos, cx);
                }
                self.close_project_picker_internal(cx);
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
                self.sync_search_input_from_active_session(cx);
                self.ensure_session_pump(cx);
                cx.notify();
                true
            }
        }
    }

    pub(super) fn apply_zoom_delta(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.zoom_factor = self.app_settings.set_zoom_factor(self.zoom_factor + delta);
        window.set_rem_size(px(16.0 * self.zoom_factor * cx.text_scale_factor()));
        let _ = self.app_settings.save();
        cx.notify();
    }

    pub(super) fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom_factor = self.app_settings.set_zoom_factor(DEFAULT_UI_ZOOM_FACTOR);
        window.set_rem_size(px(16.0 * self.zoom_factor * cx.text_scale_factor()));
        let _ = self.app_settings.save();
        cx.notify();
    }

    pub(super) fn is_blocking_modal_open(&self) -> bool {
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

    pub(super) fn is_project_picker_text_active(&self) -> bool {
        self.overlays.top() == Some(OverlayLayer::ProjectPicker)
    }

    pub(super) fn handle_project_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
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
                    self.project_picker_input.read(cx).text(),
                );
                let total = open_list.len() + recent_list.len();
                if total > 0 {
                    if !self.project_picker_show_selection
                        || self.project_picker_selected_index == 0
                    {
                        self.project_picker_selected_index = total - 1;
                    } else {
                        self.project_picker_selected_index -= 1;
                    }
                    self.project_picker_show_selection = true;
                    cx.notify();
                }
                cx.stop_propagation();
                return true;
            } else if ks.key == "down" {
                let picker_sessions = self.build_project_picker_sessions();
                let (open_list, recent_list) = filter_project_picker_entries(
                    &picker_sessions,
                    &self.workspace_store,
                    self.project_picker_input.read(cx).text(),
                );
                let total = open_list.len() + recent_list.len();
                if total > 0 {
                    if !self.project_picker_show_selection {
                        self.project_picker_selected_index = 0;
                    } else {
                        self.project_picker_selected_index =
                            (self.project_picker_selected_index + 1) % total;
                    }
                    self.project_picker_show_selection = true;
                    cx.notify();
                }
                cx.stop_propagation();
                return true;
            } else if ks.key == "enter" {
                let picker_sessions = self.build_project_picker_sessions();
                let (open_list, recent_list) = filter_project_picker_entries(
                    &picker_sessions,
                    &self.workspace_store,
                    self.project_picker_input.read(cx).text(),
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

        false
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_ctx = self.active_context();

        // Holdout H5.2: Blocking Modal Focus Trap — prevent background table/search/workspace shortcuts from leaking.
        if self.is_blocking_modal_open() {
            if let Some(key_action) = self
                .keymap
                .resolve_gpui_keystroke(&event.keystroke, &active_ctx)
            {
                match key_action {
                    KeyAction::Dismiss | KeyAction::Back => {
                        if self.dispatch_action_in_window(
                            AppAction::DismissTopLayer,
                            Some(window),
                            cx,
                        ) {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    KeyAction::Quit => {
                        let _ =
                            self.dispatch_action_in_window(AppAction::QuitApp, Some(window), cx);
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
                            let _ = self.dispatch_action_in_window(
                                AppAction::ApplyLaunchModal,
                                Some(window),
                                cx,
                            );
                            cx.stop_propagation();
                            return;
                        }
                        Some(OverlayLayer::ColumnsModal) => {
                            let _ = self.dispatch_action_in_window(
                                AppAction::ApplyColumnsModal,
                                Some(window),
                                cx,
                            );
                            cx.stop_propagation();
                            return;
                        }
                        Some(OverlayLayer::AboutModal) => {
                            let _ = self.dispatch_action_in_window(
                                AppAction::CloseAboutModal,
                                Some(window),
                                cx,
                            );
                            cx.stop_propagation();
                            return;
                        }
                        Some(OverlayLayer::KeymapModal) => {
                            if let Some(ActiveModal::Keymap(ref modal)) = self.active_modal {
                                if modal.read(cx).state().customizer.is_none() {
                                    let draft = modal.read(cx).state().draft.clone();
                                    let _ = self.dispatch_action_in_window(
                                        AppAction::ApplyKeymapModal(Box::new(draft)),
                                        Some(window),
                                        cx,
                                    );
                                }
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

            // Tab inside LaunchModal and navigation inside RemoteServersModal are handled by their entities.

            let has_shortcut_mod = event.keystroke.modifiers.control
                || event.keystroke.modifiers.alt
                || event.keystroke.modifiers.platform;
            if has_shortcut_mod {
                cx.stop_propagation();
            }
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
                        if self.dispatch_action_in_window(app_action, Some(window), cx) {
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
            }
        }

        let _ = self.handle_project_picker_key_down(event, window, cx);
    }
}
