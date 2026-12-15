//! Overlay focus management, theme preview, search popups, and overlay/context-menu rendering.

use super::*;

impl GpuiShellRoot {
    pub(super) fn clamp_project_picker_selection(&mut self, cx: &App) {
        if !self.overlays.is_open(OverlayLayer::ProjectPicker) {
            return;
        }
        let picker_sessions = self.build_project_picker_sessions();
        let (open_list, recent_list) = filter_project_picker_entries(
            &picker_sessions,
            &self.workspace_store,
            self.project_picker_input.read(cx).text(),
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
    pub fn project_picker_query(&self, cx: &App) -> String {
        self.project_picker_input.read(cx).text().to_string()
    }

    pub fn set_project_picker_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let query = query.into();
        self.project_picker_input
            .update(cx, |input, cx| input.set_text(query, cx));
        self.project_picker_selected_index = 0;
        self.project_picker_show_selection = false;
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

    pub(super) fn restore_uncommitted_theme_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(orig_id) = self.theme_preview.cancel_and_restore_id() {
            let _ = self.set_theme(&orig_id, cx);
        }
    }

    pub(super) fn close_main_menu_and_restore(&mut self, cx: &mut Context<Self>) -> bool {
        let was_open = self.overlays.is_open(OverlayLayer::MainMenu)
            || self.overlays.is_open(OverlayLayer::ThemeSubmenu);
        self.overlays.close_main_menu();
        self.restore_uncommitted_theme_preview(cx);
        if was_open {
            cx.notify();
        }
        was_open
    }

    pub(super) fn close_project_picker_internal(&mut self, cx: &mut Context<Self>) {
        self.overlays.close(OverlayLayer::ProjectPicker);
        self.project_picker_input
            .update(cx, |input, cx| input.clear(cx));
        self.project_picker_selected_index = 0;
        self.project_picker_show_selection = false;
    }

    pub(super) fn close_source_switcher_internal(&mut self) {
        self.overlays.close(OverlayLayer::SourceSwitcher);
        self.source_switcher_scan_task = None;
        self.source_switcher_state.reset();
    }

    pub(super) fn close_remote_servers_internal(&mut self) {
        self.remote_modal_state_compat.reset();
        self.remote_compat_dirty = false;
        if matches!(self.active_modal, Some(ActiveModal::Remote(_))) {
            self.active_modal = None;
            self._modal_subscription = None;
        }
        self.overlays.close(OverlayLayer::RemoteServersModal);
    }

    /// Closes all transient header popovers, search popups, and context menus so opening
    /// any new header popup, search bar, or modal cleanly replaces the previous one.
    pub(super) fn dismiss_transient_popups(&mut self, cx: &mut Context<Self>) {
        self.clear_context_menus();
        self.close_main_menu_and_restore(cx);
        self.close_project_picker_internal(cx);
        self.close_source_switcher_internal();
        self.close_remote_servers_internal();
        self.dismiss_search_popups(cx);
    }

    pub(super) fn open_remote_servers_modal(
        &mut self,
        placement: RemoteModalPlacement,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_transient_popups(cx);
        self.capture_previous_focus_for_overlay(window.as_deref_mut(), cx);
        self.search_focused = false;
        self.remote_placement_compat = placement;

        let active_location = self.active_session().map(|s| s.session.location.clone());
        let modal = cx.new(|cx| {
            RemoteServersModal::new(
                placement,
                self.workspace_store.clone(),
                active_location,
                self.keymap.clone(),
                self.theme.clone(),
                cx,
            )
        });
        let sub = cx.subscribe(&modal, |shell, _entity, event, cx| match event {
            RemoteServersModalEvent::OpenWorkspace(ws) => {
                shell.close_remote_servers_internal();
                shell.dispatch_action(AppAction::OpenWorkspace(ws.clone()), cx);
            }
            RemoteServersModalEvent::StoreChanged(store) => {
                shell.workspace_store = store.as_ref().clone();
            }
            RemoteServersModalEvent::Close => {
                shell.dispatch_action(AppAction::CloseRemoteServersModal, cx);
            }
        });
        self._modal_subscription = Some(sub);
        self.active_modal = Some(ActiveModal::Remote(modal));
        self.overlays.push(OverlayLayer::RemoteServersModal);
        self.focus_active_overlay(window, cx);
        cx.notify();
    }

    pub fn blur_search(&mut self, cx: &mut Context<Self>) -> bool {
        self.blur_search_in_window(None, cx)
    }

    pub(super) fn blur_search_in_window(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        if self.search_focused {
            self.search_focused = false;
            changed = true;
        }
        if self.search_input.marked_range().is_some() {
            self.search_input.unmark_text();
            changed = true;
        }
        if self.overlays.top().is_none() && self.active_session().is_some() {
            let table_handle = self.table_focus_handle(cx);
            let detail_handle = self.detail_focus_handle(cx);
            if let Some(w) = window {
                if !detail_handle.is_focused(w) && !table_handle.is_focused(w) {
                    w.focus(&table_handle, cx);
                }
            } else if changed && self.pending_focus_restore.is_none() {
                self.pending_focus_restore = Some(table_handle);
            }
        }
        if self.dismiss_search_popups(cx) {
            changed = true;
        } else if changed {
            cx.notify();
        }
        changed
    }

    pub(super) fn is_modal_focus_handle(&self, handle: &FocusHandle, cx: &gpui::App) -> bool {
        if match self.active_modal {
            Some(ActiveModal::About(ref e)) => e.read(cx).focus_handle(cx) == *handle,
            Some(ActiveModal::Launch(ref e)) => e.read(cx).is_focus_handle(handle, cx),
            Some(ActiveModal::Columns(ref e)) => e.read(cx).is_focus_handle(handle, cx),
            Some(ActiveModal::Keymap(ref e)) => e.read(cx).is_focus_handle(handle, cx),
            Some(ActiveModal::Remote(ref e)) => e.read(cx).is_focus_handle(handle, cx),
            None => false,
        } {
            return true;
        }
        *handle == self.modal_focus_handle
            || self.project_picker_input.read(cx).focus_handle(cx) == *handle
    }

    pub(super) fn capture_previous_focus_for_overlay(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.previous_focus_handle.is_some() {
            return;
        }
        let captured = window
            .and_then(|w| w.focused(cx))
            .filter(|h| !self.is_modal_focus_handle(h, cx))
            .unwrap_or_else(|| {
                if self.search_focused {
                    self.search_input_entity.read(cx).focus_handle(cx)
                } else if self.active_session().is_some() {
                    self.table_focus_handle(cx)
                } else {
                    self.focus_handle.clone()
                }
            });
        self.previous_focus_handle = Some(captured);
        self.pending_focus_restore = None;
    }

    pub(super) fn focus_active_overlay(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.overlays.top().is_none() {
            return;
        }
        let target = match self.overlays.top() {
            Some(OverlayLayer::AboutModal) => self
                .active_modal
                .as_ref()
                .and_then(|m| match m {
                    ActiveModal::About(e) => Some(e.read(cx).focus_handle(cx)),
                    _ => None,
                })
                .unwrap_or_else(|| self.modal_focus_handle.clone()),
            Some(OverlayLayer::LaunchModal) => self
                .active_modal
                .as_ref()
                .and_then(|m| match m {
                    ActiveModal::Launch(e) => Some(e.read(cx).active_input_focus_handle(cx)),
                    _ => None,
                })
                .unwrap_or_else(|| self.modal_focus_handle.clone()),
            Some(OverlayLayer::ColumnsModal) => self
                .active_modal
                .as_ref()
                .and_then(|m| match m {
                    ActiveModal::Columns(e) => Some(e.read(cx).filter_focus_handle(cx)),
                    _ => None,
                })
                .unwrap_or_else(|| self.modal_focus_handle.clone()),
            Some(OverlayLayer::KeymapModal) => self
                .active_modal
                .as_ref()
                .and_then(|m| match m {
                    ActiveModal::Keymap(e) => Some(e.read(cx).active_input_focus_handle(cx)),
                    _ => None,
                })
                .unwrap_or_else(|| self.modal_focus_handle.clone()),
            Some(OverlayLayer::RemoteServersModal) => self
                .active_modal
                .as_ref()
                .and_then(|m| match m {
                    ActiveModal::Remote(e) => Some(e.read(cx).active_input_focus_handle(cx)),
                    _ => None,
                })
                .unwrap_or_else(|| self.modal_focus_handle.clone()),
            _ => self
                .active_input_entity()
                .map(|entity| entity.read(cx).focus_handle(cx))
                .unwrap_or_else(|| self.modal_focus_handle.clone()),
        };
        if let Some(w) = window {
            w.focus(&target, cx);
        }
    }

    pub(super) fn restore_focus_after_overlay(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.overlays.top().is_some() {
            return;
        }
        let restore_target = self.previous_focus_handle.take().unwrap_or_else(|| {
            if self.active_session().is_some() {
                self.table_focus_handle(cx)
            } else {
                self.focus_handle.clone()
            }
        });
        let search_handle = self.search_input_entity.read(cx).focus_handle(cx);
        self.search_focused = restore_target == search_handle && self.active_session().is_some();
        if let Some(w) = window {
            w.focus(&restore_target, cx);
        } else {
            self.pending_focus_restore = Some(restore_target);
        }
    }

    /// Applies an autocomplete item selected by click and syncs the search input buffer.
    pub fn apply_autocomplete_selection(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        self.apply_autocomplete_selection_in_window(index, None, cx)
    }

    /// Applies an autocomplete item selected by click, syncs both search input buffers (caret at
    /// end), and preserves keyboard focus in `window` so typing continues seamlessly.
    pub fn apply_autocomplete_selection_in_window(
        &mut self,
        index: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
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
                session.view.search.autocomplete.just_applied = false;
                session.view.search.mark_needs_search();
                Some(session.view.search.query.clone())
            } else {
                None
            }
        };

        if let Some(updated_query) = updated_query {
            self.search_input.set_text(updated_query.clone());
            self.search_input_entity
                .update(cx, |input, cx| input.set_text(updated_query, cx));
            self.autocomplete_scroll_handle.scroll_to_item(0);
            self.search_focused = true;
            if let Some(w) = window {
                let search_handle = self.search_input_entity.read(cx).focus_handle(cx);
                w.focus(&search_handle, cx);
            }
            self.spawn_search(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Syncs pointer hover inside the autocomplete popup with `selected_index` (Zed Ghost List).
    pub fn set_autocomplete_hovered_index(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.active_session_mut() else {
            return false;
        };
        let ac = &mut session.view.search.autocomplete;
        if !ac.is_open || index >= ac.suggestions.len() || ac.selected_index == index {
            return false;
        }
        ac.selected_index = index;
        cx.notify();
        true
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

    pub(super) fn active_input_entity(&self) -> Option<&Entity<TextInputEntity>> {
        match self.overlays.top() {
            Some(OverlayLayer::ProjectPicker) => Some(&self.project_picker_input),
            Some(OverlayLayer::LaunchModal) => None,
            Some(OverlayLayer::ColumnsModal) => None,
            Some(OverlayLayer::KeymapModal) => None,
            Some(OverlayLayer::RemoteServersModal) => None,
            Some(
                OverlayLayer::MainMenu
                | OverlayLayer::ThemeSubmenu
                | OverlayLayer::AboutModal
                | OverlayLayer::SourceSwitcher,
            ) => None,
            None => {
                if self.search_focused && self.active_session().is_some() {
                    Some(&self.search_input_entity)
                } else {
                    None
                }
            }
        }
    }

    pub(super) fn sync_active_input_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ref active_modal) = self.active_modal {
            self.pending_focus_restore = None;
            let already_in_modal = window.focused(cx).is_some_and(|h| match active_modal {
                ActiveModal::About(e) => e.read(cx).focus_handle(cx) == h,
                ActiveModal::Launch(e) => e.read(cx).is_focus_handle(&h, cx),
                ActiveModal::Columns(e) => e.read(cx).is_focus_handle(&h, cx),
                ActiveModal::Keymap(e) => e.read(cx).is_focus_handle(&h, cx),
                ActiveModal::Remote(e) => e.read(cx).is_focus_handle(&h, cx),
            });
            if !already_in_modal {
                let target = match active_modal {
                    ActiveModal::About(e) => e.read(cx).focus_handle(cx),
                    ActiveModal::Launch(e) => e.read(cx).active_input_focus_handle(cx),
                    ActiveModal::Columns(e) => e.read(cx).filter_focus_handle(cx),
                    ActiveModal::Keymap(e) => e.read(cx).active_input_focus_handle(cx),
                    ActiveModal::Remote(e) => e.read(cx).active_input_focus_handle(cx),
                };
                window.focus(&target, cx);
            } else if let ActiveModal::Keymap(e) = active_modal {
                // When KeymapModal switches to recording mode or opens customizer, keep focus synced.
                let target = e.read(cx).active_input_focus_handle(cx);
                let state = e.read(cx).state();
                if (state.search_recording || state.customizer.is_some())
                    && !target.is_focused(window)
                {
                    window.focus(&target, cx);
                }
            } else if let ActiveModal::Remote(e) = active_modal {
                // When RemoteServersModal navigates between subviews/stages, focus the new subview's input or modal.
                let target = e.read(cx).active_input_focus_handle(cx);
                if !target.is_focused(window) {
                    window.focus(&target, cx);
                }
            }
            return;
        }

        if let Some(target_entity) = self.active_input_entity().cloned() {
            self.pending_focus_restore = None;
            let handle = target_entity.read(cx).focus_handle(cx);
            if !handle.is_focused(window) {
                window.focus(&handle, cx);
            }
            return;
        }

        if self.overlays.top().is_some() {
            self.pending_focus_restore = None;
            if !self.modal_focus_handle.is_focused(window) {
                window.focus(&self.modal_focus_handle, cx);
            }
            return;
        }

        if let Some(restore_handle) = self.pending_focus_restore.take() {
            if !restore_handle.is_focused(window) {
                window.focus(&restore_handle, cx);
            }
            return;
        }

        let any_input_focused = [&self.search_input_entity, &self.project_picker_input]
            .into_iter()
            .any(|entity| entity.read(cx).focus_handle(cx).is_focused(window));

        let table_handle = self.table_focus_handle(cx);
        let detail_handle = self.detail_focus_handle(cx);

        if self.active_session().is_some() {
            if any_input_focused
                || self.modal_focus_handle.is_focused(window)
                || self.focus_handle.is_focused(window)
                || window.focused(cx).is_none()
            {
                window.focus(&table_handle, cx);
            }
        } else if any_input_focused
            || self.modal_focus_handle.is_focused(window)
            || table_handle.is_focused(window)
            || detail_handle.is_focused(window)
        {
            window.focus(&self.focus_handle, cx);
        }
    }

    pub(super) fn render_cell_menu_overlay(
        &self,
        viewport_size: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        self.cell_context_menu.as_ref().map(|menu| {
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
        })
    }

    pub(super) fn render_field_menu_overlay(
        &self,
        viewport_size: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        self.field_context_menu.as_ref().map(|menu| {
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
        })
    }

    pub(super) fn render_overlay_content(
        &self,
        viewport_size: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        match self.overlays.top() {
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
                        anchor_bounds: self.menu_button_bounds(cx),
                        theme_item_bounds: Some(Rc::clone(&self.theme_menu_item_bounds)),
                    },
                ))
            }
            Some(OverlayLayer::ProjectPicker) => {
                let picker_sessions = self.build_project_picker_sessions();
                let weak_pk_act = cx.entity().downgrade();
                let weak_pk_dismiss = cx.entity().downgrade();
                let weak_pk_hover = cx.entity().downgrade();
                let picker_fallback = self.project_picker_input.read(cx).state().clone();
                Some(render_project_picker_popup_interactive(
                    &picker_sessions,
                    &self.workspace_store,
                    &picker_fallback,
                    self.project_picker_show_selection
                        .then_some(self.project_picker_selected_index),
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
                        on_hover_index: Some(Rc::new(move |hovered_idx, _window, cx| {
                            let _ = weak_pk_hover.update(cx, |shell, cx| {
                                if let Some(idx) = hovered_idx {
                                    shell.project_picker_selected_index = idx;
                                }
                                if shell.project_picker_show_selection {
                                    shell.project_picker_show_selection = false;
                                    cx.notify();
                                }
                            });
                        })),
                        on_search_paint: None,
                        search_input_entity: Some(self.project_picker_input.clone()),
                        anchor_bounds: self.project_button_bounds(cx),
                    },
                ))
            }
            Some(OverlayLayer::SourceSwitcher) => self.active_session().map(|session| {
                let active_containers = self.build_active_container_sessions();
                let weak_sw_act = cx.entity().downgrade();
                let weak_sw_dismiss = cx.entity().downgrade();
                render_source_switcher_popup_with_bounds(
                    session,
                    &active_containers,
                    &self.source_switcher_state,
                    self.docker_switcher_button_bounds(cx),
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
            Some(OverlayLayer::AboutModal) => self.active_modal.as_ref().and_then(|m| match m {
                ActiveModal::About(e) => Some(e.clone().into_any_element()),
                _ => None,
            }),
            Some(OverlayLayer::LaunchModal) => self.active_modal.as_ref().and_then(|m| match m {
                ActiveModal::Launch(e) => Some(e.clone().into_any_element()),
                _ => None,
            }),
            Some(OverlayLayer::ColumnsModal) => self.active_modal.as_ref().and_then(|m| match m {
                ActiveModal::Columns(e) => Some(e.clone().into_any_element()),
                _ => None,
            }),
            Some(OverlayLayer::KeymapModal) => self.active_modal.as_ref().and_then(|m| match m {
                ActiveModal::Keymap(e) => Some(e.clone().into_any_element()),
                _ => None,
            }),
            Some(OverlayLayer::RemoteServersModal) => {
                self.active_modal.as_ref().and_then(|m| match m {
                    ActiveModal::Remote(e) => Some(e.clone().into_any_element()),
                    _ => None,
                })
            }
            None => None,
        }
    }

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
            cx.set_global(GlobalGpuiTheme(gpui_theme.clone()));
            self.theme = gpui_theme.clone();
            match self.active_modal {
                Some(ActiveModal::About(ref modal)) => {
                    let t = gpui_theme;
                    modal.update(cx, |m, cx| m.update_theme(t, cx));
                }
                Some(ActiveModal::Launch(ref modal)) => {
                    let t = gpui_theme;
                    modal.update(cx, |m, cx| m.update_theme(t, cx));
                }
                Some(ActiveModal::Columns(ref modal)) => {
                    let t = gpui_theme;
                    modal.update(cx, |m, cx| m.update_theme(t, cx));
                }
                Some(ActiveModal::Keymap(ref modal)) => {
                    let t = gpui_theme;
                    modal.update(cx, |m, cx| m.update_theme(t, cx));
                }
                Some(ActiveModal::Remote(ref modal)) => {
                    let t = gpui_theme;
                    modal.update(cx, |m, cx| m.update_theme(t, cx));
                }
                None => {}
            }
            cx.notify();
            true
        } else {
            false
        }
    }
}
