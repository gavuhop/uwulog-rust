//! Pure GPUI Modals & Pickers module.

pub mod about;
pub mod columns;
pub mod key_customizer;
pub mod keymap;
pub mod launch;
pub mod project_picker;

#[cfg(test)]
mod modal_integration_tests {
    use crate::shell::{key_action_to_app_action, ActiveModal, GpuiShellRoot};
    use gpui::{px, size, VisualContext};
    use uwu_core_keymap::{KeyAction, KeyContext, Keystroke};
    use uwu_core_workspace::{SourceType, Workspace, WorkspaceLocation};
    use uwu_ui_core::actions::AppAction;
    use uwu_ui_core::overlay::OverlayLayer;
    use uwu_ui_core::state::ActiveTab;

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
        view.read_with(cx, |shell, cx| {
            assert!(
                shell.overlays().is_open(OverlayLayer::LaunchModal),
                "Invalid empty file path must keep LaunchModal open"
            );
            let modal_err = match shell.active_modal {
                Some(ActiveModal::Launch(ref m)) => m.read(cx).validation_error().is_some(),
                _ => false,
            };
            assert!(
                modal_err,
                "Inline validation error must be set on invalid apply"
            );
        });

        // Type file path via live GPUI input, adjust capacity & display limit via steppers, then Apply
        cx.simulate_input("/var/log/stage5.log");
        cx.refresh().expect("refresh after typing file path");

        let initial_cap = view.read_with(cx, |shell, cx| match shell.active_modal {
            Some(ActiveModal::Launch(ref m)) => m.read(cx).draft().capacity,
            _ => 0,
        });
        let initial_limit = view.read_with(cx, |shell, cx| match shell.active_modal {
            Some(ActiveModal::Launch(ref m)) => m.read(cx).draft().display_limit,
            _ => 0,
        });

        view.update(cx, |shell, cx| {
            if let Some(ActiveModal::Launch(ref m)) = shell.active_modal {
                m.update(cx, |modal, cx| {
                    modal.adjust_capacity(10_000, cx);
                    modal.adjust_display_limit(-1_000, cx);
                });
            }
        });
        cx.refresh().expect("refresh before final apply");

        let apply_btn2 = cx
            .debug_bounds("launch-modal-apply-btn")
            .expect("apply button bounds 2");
        cx.simulate_click(apply_btn2.center(), gpui::Modifiers::default());

        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::LaunchModal));
            assert!(shell.active_modal.is_none());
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
        view.read_with(cx, |shell, cx| {
            let q = match shell.active_modal {
                Some(ActiveModal::Columns(ref m)) => Some(m.read(cx).draft().filter_query.as_str()),
                _ => None,
            };
            assert_eq!(q, Some("lev"));
        });
        cx.refresh().expect("refresh after columns filter input");

        let clear_btn = cx
            .debug_bounds("columns-modal-clear-filter")
            .expect("clear filter button");
        cx.simulate_click(clear_btn.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh after clear filter");

        // Master toggle hides all columns, then clicking again shows all columns
        let master_toggle = cx
            .debug_bounds("columns-modal-master-toggle")
            .expect("master toggle row");
        cx.simulate_click(master_toggle.center(), gpui::Modifiers::default());
        view.read_with(cx, |shell, cx| {
            let all_hidden = match shell.active_modal {
                Some(ActiveModal::Columns(ref m)) => {
                    m.read(cx).draft().columns.iter().all(|c| !c.visible)
                }
                _ => false,
            };
            assert!(all_hidden);
        });

        cx.simulate_click(master_toggle.center(), gpui::Modifiers::default());
        cx.refresh().expect("refresh after master show all");

        // Clicking the middle of row 0 without dragging toggles visibility (and clicking again restores it)
        let row0 = cx.debug_bounds("col-modal-row-0").expect("row 0 bounds");
        let row1 = cx.debug_bounds("col-modal-row-1").expect("row 1 bounds");
        cx.simulate_mouse_down(
            row0.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        cx.simulate_mouse_up(
            row0.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        view.read_with(cx, |shell, cx| {
            let visible = match shell.active_modal {
                Some(ActiveModal::Columns(ref m)) => m.read(cx).draft().columns[0].visible,
                _ => panic!("columns modal"),
            };
            assert!(!visible, "Clean click on row middle must toggle visibility");
        });
        cx.simulate_mouse_down(
            row0.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        cx.simulate_mouse_up(
            row0.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();

        // Grabbing the middle of row 0 and dragging downward past row 1 reorders WITHOUT toggling visibility
        cx.simulate_mouse_down(
            row0.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        cx.simulate_mouse_move(
            row1.center(),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        view.read_with(cx, |shell, cx| {
            let (dragging, level_animating) = match shell.active_modal {
                Some(ActiveModal::Columns(ref m)) => {
                    let modal = m.read(cx);
                    (
                        modal.is_dragging(),
                        modal
                            .draft()
                            .animations
                            .is_animating("level", std::time::Instant::now()),
                    )
                }
                _ => panic!("columns modal"),
            };
            assert!(dragging, "Dragging from row middle must activate drag mode");
            assert!(
                level_animating,
                "Displaced sibling row must animate smoothly after swap"
            );
        });
        cx.simulate_mouse_up(
            row1.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        view.read_with(cx, |shell, cx| {
            let draft = match shell.active_modal {
                Some(ActiveModal::Columns(ref m)) => m.read(cx).draft(),
                _ => panic!("columns modal"),
            };
            assert_eq!(draft.columns[0].name, "level");
            assert_eq!(draft.columns[1].name, "timestamp");
            assert!(
                draft.columns[0].visible && draft.columns[1].visible,
                "Dragging row middle must NOT toggle row visibility"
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
        view.read_with(cx, |shell, cx| {
            let rec = match shell.active_modal {
                Some(ActiveModal::Keymap(ref m)) => m.read(cx).state().search_recording,
                _ => false,
            };
            assert!(rec);
        });

        cx.simulate_keystrokes("ctrl-f");
        view.read_with(cx, |shell, cx| {
            let state = match shell.active_modal {
                Some(ActiveModal::Keymap(ref m)) => m.read(cx).state().clone(),
                _ => panic!("keymap modal state"),
            };
            assert!(!state.search_recording);
            assert_eq!(state.search_query, "Ctrl-F");
            assert!(!shell.is_search_focused());
        });

        // Open customizer for OpenColumnsModal (Global)
        view.update(cx, |shell, cx| {
            if let Some(ActiveModal::Keymap(ref m)) = shell.active_modal {
                m.update(cx, |modal, cx| {
                    let mut st = modal.state().clone();
                    st.search_query.clear();
                    st.open_customizer(KeyAction::OpenColumnsModal, KeyContext::Global, None);
                    modal.set_state(st, cx);
                });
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

        view.read_with(cx, |shell, cx| {
            let state = match shell.active_modal {
                Some(ActiveModal::Keymap(ref m)) => m.read(cx).state().clone(),
                _ => panic!("keymap state"),
            };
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
        view.read_with(cx, |shell, cx| {
            let state = match shell.active_modal {
                Some(ActiveModal::Keymap(ref m)) => m.read(cx).state().clone(),
                _ => panic!("keymap state"),
            };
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
        view.read_with(cx, |shell, cx| {
            let state = match shell.active_modal {
                Some(ActiveModal::Keymap(ref m)) => m.read(cx).state().clone(),
                _ => panic!("keymap state"),
            };
            assert!(state.customizer.is_none());
            assert!(shell.overlays().is_open(OverlayLayer::KeymapModal));
            assert!(state
                .draft
                .keystrokes_for_action(&KeyAction::OpenColumnsModal, &KeyContext::Global)
                .contains(&expected_chord));
        });

        // Open customizer again and press live Escape -> closes ONLY customizer; Save & Apply persists chord
        view.update(cx, |shell, cx| {
            if let Some(ActiveModal::Keymap(ref m)) = shell.active_modal {
                m.update(cx, |modal, cx| {
                    let mut st = modal.state().clone();
                    st.open_customizer(KeyAction::OpenKeymapModal, KeyContext::Global, None);
                    modal.set_state(st, cx);
                });
            }
            cx.notify();
        });
        cx.refresh().expect("refresh reopened customizer");

        cx.simulate_keystrokes("escape");
        view.read_with(cx, |shell, cx| {
            let cust_none = match shell.active_modal {
                Some(ActiveModal::Keymap(ref m)) => m.read(cx).state().customizer.is_none(),
                _ => false,
            };
            assert!(cust_none);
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
            assert!(shell.active_modal.is_none());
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
            if let Some(crate::workspace::ActiveModal::Launch(ref modal)) = shell.active_modal {
                let mut draft = modal.read(cx).draft().clone();
                draft.source_type = SourceType::Process;
                draft.command_str = "echo welcome-launch".to_string();
                draft.working_dir = "/tmp/stage5-welcome-launch".to_string();
                modal.update(cx, |m, cx| m.set_draft(draft, cx));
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
            if let Some(crate::workspace::ActiveModal::Launch(ref modal)) = shell.active_modal {
                let mut draft = modal.read(cx).draft().clone();
                draft.command_str = "echo updated-launch".to_string();
                draft.working_dir = "/tmp/stage5-synced-dir".to_string();
                modal.update(cx, |m, cx| m.set_draft(draft, cx));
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
            if let Some(ActiveModal::Columns(ref m)) = shell.active_modal {
                m.update(cx, |modal, _cx| {
                    modal.draft_mut().columns.swap(0, 1);
                    modal.draft_mut().columns[0].visible = false;
                });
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
            if let Some(ActiveModal::Launch(ref m)) = shell.active_modal {
                m.update(cx, |modal, cx| {
                    let mut d = modal.draft().clone();
                    d.source_type = SourceType::Process;
                    d.command_str.clear();
                    modal.set_draft(d, cx);
                });
            }
        });
        cx.refresh().expect("refresh invalid launch modal");

        cx.simulate_keystrokes("enter");
        view.read_with(cx, |shell, cx| {
            assert!(
                shell.overlays().is_open(OverlayLayer::LaunchModal),
                "Invalid LaunchModal must stay open on Enter"
            );
            let (has_err, cmd_text) = match shell.active_modal {
                Some(ActiveModal::Launch(ref m)) => {
                    let r = m.read(cx);
                    (
                        r.validation_error().is_some(),
                        r.field_text(super::launch::LaunchModalField::Command, cx)
                            .to_string(),
                    )
                }
                _ => (false, String::new()),
            };
            assert!(has_err);
            assert_eq!(
                cmd_text,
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

    #[gpui::test]
    fn columns_modal_last_item_stays_scrollable_and_unclipped_when_zoomed_in(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1024.0), px(640.0)));

        let ws = Workspace::new(
            "columns-zoom-scroll",
            WorkspaceLocation::local("/tmp/columns-zoom-scroll"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            if let Some(session) = shell.active_session_mut() {
                for i in 0..12 {
                    session
                        .view
                        .shared
                        .columns
                        .columns
                        .push(uwu_ui_core::state::ColumnItem {
                            name: format!("extra_col_{i}"),
                            visible: true,
                            width: 120.0,
                        });
                }
            }
        });
        // Zoom in repeatedly (simulating Ctrl+) so rem sizes grow significantly
        cx.simulate_keystrokes("ctrl-= ctrl-= ctrl-= ctrl-= ctrl-= ctrl-= ctrl-= ctrl-=");
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
        });
        cx.refresh().expect("refresh zoomed columns modal");

        let list_bounds = cx
            .debug_bounds("columns-modal-list-scroll")
            .expect("columns-modal-list-scroll bounds");
        let apply_bounds = cx
            .debug_bounds("columns-modal-apply-btn")
            .expect("columns-modal-apply-btn bounds");

        assert!(
            f32::from(list_bounds.size.height) > 40.0,
            "list scroll viewport must remain usable when zoomed (bounds={list_bounds:?})"
        );
        assert!(
            f32::from(list_bounds.bottom()) < f32::from(apply_bounds.top()),
            "list scroll viewport must shrink above modal footer instead of being clipped by ModalContainer overflow_hidden (list={list_bounds:?}, apply={apply_bounds:?})"
        );

        // Scroll down to the bottom of the list and verify the last row is visible inside the list viewport
        let scroll_center = list_bounds.center();
        cx.simulate_event(gpui::ScrollEvent {
            position: scroll_center,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-4000.0))),
            modifiers: gpui::Modifiers::none(),
            ..Default::default()
        });
        cx.refresh().expect("refresh after scrolling columns list");

        let last_row_bounds = cx
            .debug_bounds("col-modal-row-14")
            .expect("last column row (index 14) bounds after scrolling to bottom");
        assert!(
            f32::from(last_row_bounds.bottom()) <= f32::from(list_bounds.bottom()) + 2.0
                && f32::from(last_row_bounds.top()) >= f32::from(list_bounds.top()) - 2.0,
            "last item must be fully visible inside the scroll container when scrolled to bottom (last_row={last_row_bounds:?}, list={list_bounds:?})"
        );
    }

    #[gpui::test]
    fn about_modal_escape_clears_active_modal_and_restores_focus(cx: &mut gpui::TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

        let ws = Workspace::new(
            "about-esc-focus",
            WorkspaceLocation::local("/tmp/about-esc-focus"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        });
        cx.refresh().expect("refresh workspace");

        // Open AboutModal and verify active_modal is set
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenAboutModal, cx));
            assert!(matches!(shell.active_modal, Some(ActiveModal::About(_))));
        });
        cx.refresh().expect("refresh about modal");

        // Dismiss via DismissTopLayer (Escape path) and verify active_modal is cleared
        // and focus is NOT trapped on the dismissed AboutModal across subsequent frames.
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::DismissTopLayer, cx));
            assert!(!shell.overlays().is_open(OverlayLayer::AboutModal));
            assert!(
                shell.active_modal.is_none(),
                "DismissTopLayer must clear active_modal for AboutModal"
            );
        });
        cx.refresh().expect("refresh after dismissing about modal");

        // Verify focusing search input works on subsequent frames (not hijacked by invisible AboutModal)
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::FocusSearch, cx));
        });
        cx.refresh().expect("refresh after focusing filter");
        view.read_with(cx, |shell, _| {
            assert!(shell.is_search_focused());
            assert!(shell.active_modal.is_none());
        });
    }

    // =========================================================================
    // Stage 6: Remote Servers Ecosystem Headless GPUI Interaction Tests
    // =========================================================================
}
