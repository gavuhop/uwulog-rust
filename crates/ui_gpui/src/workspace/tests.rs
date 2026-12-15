//! Unit and GPUI integration tests for `workspace` (`GpuiShellRoot`).

#[cfg(test)]
mod suite {
    use super::super::*;
    use crate::views::remote_servers::{
        ActiveSshSession, RemoteSubView, SshPickerStage, SshPickerState,
    };
    use crate::views::ToastTone;
    use gpui::{px, size, AppContext, TestAppContext, VisualContext};
    use uwu_core_schema::{LogColor, LogEvent, LogFields};
    use uwu_core_workspace::{
        SourceConfig, SourceType, Workspace, WorkspaceLocation, WorkspaceSession,
    };
    use uwu_icons::IconName;

    impl GpuiShellRoot {
        pub(crate) fn remote_modal_entity(&self) -> Option<&Entity<RemoteServersModal>> {
            match self.active_modal {
                Some(ActiveModal::Remote(ref m)) => Some(m),
                _ => None,
            }
        }
    }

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
                scanned_total: 2,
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

        // Ctrl+F focuses search bar and immediately opens Phase 1 schema autocomplete
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.is_search_focused());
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

        // Typing "l" opens schema autocomplete and promotes context to Autocomplete
        cx.simulate_keystrokes("l");
        cx.run_until_parked();
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.search_input(cx).text(), "l");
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
        view.read_with(cx, |shell, cx| {
            let q = &shell.active_session().expect("session").view.search.query;
            assert!(
                q.ends_with(':'),
                "Expected confirmed key ending with ':', got '{q}'"
            );
            assert_eq!(shell.search_input(cx).text(), q.as_str());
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
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.search_input(cx).text(), "level:error");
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

        view.read_with(cx, |shell, cx| {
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
                shell.search_input(cx).selected_text(),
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
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.search_input(cx).text(), "");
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
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.search_input(cx).text(), "service:api AND level:warn");
            assert_eq!(
                shell.active_session().expect("session").view.search.query,
                "service:api AND level:warn"
            );
        });

        // Direct EntityInputHandler IME Vietnamese composition & commit on search_input_entity
        let search_entity = view.read_with(cx, |shell, _| shell.search_input_entity().clone());
        search_entity.update_in(cx, |input, window, cx| {
            use gpui::EntityInputHandler;
            assert!(input.accepts_text_input(window, cx));
            input.set_text("message:", cx);
            input.replace_and_mark_text_in_range(None, "loix", None, window, cx);
            assert_eq!(input.text(), "message:loix");
            assert_eq!(input.marked_text_range(window, cx), Some(8..12));

            let mut adjusted = None;
            let sub = input.text_for_range(8..12, &mut adjusted, window, cx);
            assert_eq!(sub.as_deref(), Some("loix"));
            assert_eq!(adjusted, Some(8..12));

            input.replace_text_in_range(None, "lỗi", window, cx);
            assert_eq!(input.text(), "message:lỗi");
            assert_eq!(input.marked_text_range(window, cx), None);

            let sel = input
                .selected_text_range(false, window, cx)
                .expect("UTF16Selection");
            assert_eq!(sel.range, 11..11);

            let bounds = input
                .bounds()
                .expect("search input bounds recorded during paint");
            let caret_rect = input
                .bounds_for_range(8..11, bounds, window, cx)
                .expect("bounds_for_range");
            assert!(caret_rect.size.width > px(0.0));

            let idx_at_left = input
                .character_index_for_point(
                    point(bounds.left() + px(26.0), bounds.center().y),
                    window,
                    cx,
                )
                .expect("char index");
            assert_eq!(idx_at_left, 0);
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.search_input(cx).text(), "message:lỗi");
            assert_eq!(
                shell.active_session().expect("session").view.search.query,
                "message:lỗi"
            );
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
                    1500,
                );
                shell.sessions_mut().push(session);
                shell
                    .search_input_entity
                    .update(cx, |i, cx| i.set_text("level:error", cx));
                cx.notify();
            });
            cx.run_until_parked();

            // Verify search input still has positive visible width and fits inside 800px
            view.read_with(cx, |shell, cx| {
                let bounds = shell
                    .search_input_bounds(cx)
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

        let search_bounds = view.read_with(cx, |shell, cx| {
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
                .search_input_bounds(cx)
                .expect("search input bounds must be recorded")
        });

        // Clicking the Clear button (immediately right of search input) while autocomplete is open
        // must work directly (NOT blocked by autocomplete backdrop!)
        let clear_btn_pt = point(search_bounds.right() + px(13.0), search_bounds.center().y);
        cx.simulate_click(clear_btn_pt, Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, cx| {
            assert!(
                shell.search_input(cx).text().is_empty(),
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
        let search_bounds_2 = view.read_with(cx, |shell, cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open
            );
            shell.search_input_bounds(cx).expect("search bounds")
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

        view.read_with(cx, |shell, cx| {
            let scroll = shell
                .table_scroll_state(sid, cx)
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
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = all_logs[80..].to_vec().into();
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
            assert_eq!(stream.cached_logs.front().map(|e| e.id), Some(51));
            assert_eq!(stream.cached_logs.back().map(|e| e.id), Some(100));
            // Verify strict monotonic ordering with zero duplicate IDs
            assert!(stream
                .cached_logs
                .iter()
                .zip(stream.cached_logs.iter().skip(1))
                .all(|(a, b)| a.id < b.id));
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
        ]
        .into();
        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // 1. Resize "timestamp" freely down to 50.0, below min -> clamped to 40.0, then wider -> 220.0
        view.update(cx, |shell, cx| {
            shell.begin_column_resize("timestamp".to_string(), 150.0, 150.0, cx);
            shell.update_pointer_drag(50.0, 45.0, cx);
        });
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.active_column_resize_col(cx), Some("timestamp"));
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
            assert_eq!(ts_w, Some(50.0));
        });

        view.update(cx, |shell, cx| {
            shell.update_pointer_drag(10.0, 45.0, cx);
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
            assert_eq!(ts_w, Some(40.0));
        });

        view.update(cx, |shell, cx| {
            shell.update_pointer_drag(220.0, 45.0, cx);
            shell.end_pointer_drag(cx);
        });
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.active_column_resize_col(cx), None);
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
    fn stage3_simulated_pointer_drag_on_body_column_divider_resizes_column(
        cx: &mut TestAppContext,
    ) {
        use gpui::{Modifiers, MouseButton};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(900.0), px(500.0)));

        let mut session = sample_session();
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = vec![
            make_stage3_log(1, "INFO", "divider drag row 1"),
            make_stage3_log(2, "WARN", "divider drag row 2"),
        ]
        .into();
        view.update(cx, |shell, cx| {
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Default timestamp width is 150px, so its full-height body divider strip spans [146, 153).
        // Drag directly on the vertical divider inside the table body (y = 180, well below header).
        let start_pt = point(px(149.0), px(180.0));
        let end_pt = point(px(230.0), px(180.0));

        cx.simulate_mouse_down(start_pt, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |shell, cx| {
            assert_eq!(
                shell.active_column_resize_col(cx),
                Some("timestamp"),
                "mouse_down on body column divider must initiate column resize"
            );
        });

        cx.simulate_mouse_move(end_pt, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(end_pt, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();

        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.active_column_resize_col(cx), None);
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
            assert_eq!(ts_w, Some(231.0));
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

        let baseline_v = view.read_with(cx, |shell, cx| {
            shell
                .table_scroll_state(sid, cx)
                .expect("scroll")
                .tab(ActiveTab::Filtered)
                .vertical_offset_px()
        });

        cx.simulate_event(wheel_up.clone());
        view.update(cx, |shell, cx| {
            shell.handle_table_scroll_wheel(&wheel_up, cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |shell, cx| {
            let s = shell.active_session().expect("session");
            assert!(
                s.view.stream(ActiveTab::Filtered).is_auto_scroll,
                "Wheel over open modal overlay must NOT unlatch live stream"
            );
            let st = shell
                .table_scroll_state(sid, cx)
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

        // 2. Open ProjectPicker (floating popover) -> scrolling OVER THE TABLE (outside popover panel)
        // MUST scroll/unlatch the table, while scrolling INSIDE the popover panel must NOT.
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
            assert!(shell.overlays().is_open(OverlayLayer::ProjectPicker));
        });
        cx.refresh().expect("refresh project picker");

        let picker_bounds =
            cx.debug_bounds("zed-project-picker-popup")
                .unwrap_or(gpui::Bounds::new(
                    point(px(34.0), px(36.0)),
                    size(px(320.0), px(300.0)),
                ));
        // Scroll INSIDE the popover panel -> must NOT unlatch or scroll the table
        let wheel_inside_popover = ScrollEvent {
            position: picker_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(66.0))),
            modifiers: Modifiers::default(),
            ..Default::default()
        };
        cx.simulate_event(wheel_inside_popover);
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel INSIDE floating popover panel must NOT unlatch live stream"
            );
        });

        // Scroll OUTSIDE the popover panel (over the table on the right inside 800x500) -> MUST unlatch & scroll!
        let wheel_over_table = ScrollEvent {
            position: point(px(600.0), px(300.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(66.0))),
            modifiers: Modifiers::default(),
            ..Default::default()
        };
        cx.simulate_event(wheel_over_table);
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel over table while floating popover (ProjectPicker) is open MUST scroll/unlatch table"
            );
        });

        // Re-latch and verify Search History popup also allows scrolling over the table
        view.update(cx, |shell, cx| {
            shell
                .active_session_mut()
                .expect("session")
                .view
                .stream_mut(ActiveTab::Filtered)
                .is_auto_scroll = true;
            assert!(shell.dispatch_action(AppAction::ToggleSearchHistory, cx));
        });
        cx.refresh().expect("refresh search history");

        let wheel_over_table_2 = ScrollEvent {
            position: point(px(700.0), px(420.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(66.0))),
            modifiers: Modifiers::default(),
            ..Default::default()
        };
        cx.simulate_event(wheel_over_table_2);
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .stream(ActiveTab::Filtered)
                    .is_auto_scroll,
                "Wheel over table while Search History popup is open MUST scroll/unlatch table"
            );
        });

        // Dismiss history popup -> verify wheel-up still works normally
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
        session.view.stream_mut(ActiveTab::Filtered).cached_logs = all_logs[80..].to_vec().into();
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
            assert_eq!(st.cached_logs.front().map(|e| e.id), Some(1));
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
            st.cached_logs = all_logs[80..].to_vec().into();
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
            if let Some(st) = shell.table_scroll_state(sid, cx) {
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
        let (vsb_bounds, body_bounds, expected_max_h) = view.read_with(cx, |shell, cx| {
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
                .table_scroll_state(sid, cx)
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

        view.read_with(cx, |shell, cx| {
            let h = shell
                .table_scroll_state(sid, cx)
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
            assert!(shell.is_autoscroll_active(cx));
            // Move pointer below anchor once so velocity > 0 downward
            shell.update_pointer_drag(300.0, 280.0, cx);
        });
        cx.run_until_parked();

        let v_after_move = view.read_with(cx, |shell, cx| {
            shell
                .table_scroll_state(sid, cx)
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
        let v_after_frame1 = view.read_with(cx, |shell, cx| {
            shell
                .table_scroll_state(sid, cx)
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
        let v_after_frame2 = view.read_with(cx, |shell, cx| {
            shell
                .table_scroll_state(sid, cx)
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
                !shell.is_autoscroll_active(cx),
                "DismissTopLayer (Escape) must cancel click-toggled autoscroll"
            );
        });

        // 5. Click-toggled autoscroll cancels on scroll wheel
        view.update(cx, |shell, cx| {
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active(cx));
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
                !shell.is_autoscroll_active(cx),
                "Scroll wheel must cancel click-toggled autoscroll"
            );
        });

        // 6. Click-toggled autoscroll cancels on left-click
        view.update(cx, |shell, cx| {
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active(cx));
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
        view.read_with(cx, |shell, cx| {
            assert!(
                !shell.is_autoscroll_active(cx),
                "Left-click must cancel click-toggled autoscroll"
            );
        });

        // 7. Click-toggled autoscroll cancels on right-click
        view.update(cx, |shell, cx| {
            shell.toggle_middle_autoscroll(300.0, 200.0, cx);
            shell.end_pointer_drag(cx);
            assert!(shell.is_autoscroll_active(cx));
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
        view.read_with(cx, |shell, cx| {
            assert!(
                !shell.is_autoscroll_active(cx),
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
                shell.app_settings().theme.as_deref(),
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
                    selected_text: None,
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
            assert_eq!(shell.project_picker_query(cx), "stack");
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
            assert!(shell.project_picker_query(cx).is_empty());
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
                    selected_text: None,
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
            shell
                .search_input_entity
                .update(cx, |i, cx| i.set_text("level:error", cx));
            assert!(shell.search_focused);
            assert!(shell.dispatch_action(AppAction::CloseSession(0), cx));
            assert!(shell.sessions().is_empty());
            assert!(shell.search_input(cx).text().is_empty());
            assert!(!shell.search_focused);
            assert!(!shell.overlays().is_open(OverlayLayer::SourceSwitcher));
        });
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
        let mut settings = uwu_core_workspace::AppSettings::default();
        settings.set_theme("catppuccin-mocha");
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
            GpuiShellRoot::new_with_startup_and_settings(empty_cli, store, settings, window, cx)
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
                ephemeral.capacity,
                ephemeral.display_limit,
            ));
            // Attach an in-flight SSH task that must be cancelled on QuitApp
            assert!(shell.dispatch_action(AppAction::OpenRemoteServersModal, cx));
            let modal = shell.remote_modal_entity().expect("remote modal").clone();
            modal.update(cx, |m, cx| {
                let dummy_task = cx.spawn(async move |_this, _cx| {});
                m.set_ssh_session_for_test(Some(ActiveSshSession::new(cancel_flag, dummy_task)));
                m.navigate_subview_for_test(
                    RemoteSubView::SshPicker(SshPickerState {
                        stage: SshPickerStage::Connecting {
                            status_message: "Connecting...".to_string(),
                        },
                        ..SshPickerState::new(vec![])
                    }),
                    cx,
                );
            });

            assert!(shell.dispatch_action(AppAction::QuitApp, cx));
            assert!(shell.should_quit);
            assert!(
                cancel_flag_check.load(Ordering::SeqCst),
                "QuitApp must cancel active SSH sessions"
            );
            assert!(shell.remote_modal_entity().is_none());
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
                shell.app_settings().theme.as_deref(),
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
                session.view.stream_mut(ActiveTab::Filtered).cached_logs = logs.into();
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
                root.app_settings_mut().set_theme("tokyo-night");
                root.app_settings_mut().set_zoom_factor(1.4);
                root.zoom_factor = 1.4;
                let store = root.workspace_store_mut();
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
                    sec_shell.app_settings().theme.as_deref(),
                    Some("tokyo-night"),
                    "Secondary window must inherit theme in AppSettings"
                );
                assert!(
                    (sec_shell.zoom_factor() - 1.4).abs() < 0.001,
                    "Secondary window must inherit zoom_factor from primary window"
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

    #[gpui::test]
    fn phase2_anchored_popovers_track_live_triggers_across_1280x800_and_800x500(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let ws = Workspace::new(
            "very-long-workspace-name-for-dynamic-anchoring",
            WorkspaceLocation::local("/tmp/anchored-popovers"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        });
        cx.run_until_parked();

        // Trigger bounds are captured dynamically on paint
        view.read_with(cx, |shell, cx| {
            assert!(shell.menu_button_bounds(cx).is_some());
            assert!(shell.project_button_bounds(cx).is_some());
            assert!(shell.search_input_bounds(cx).is_some());
        });

        // Open MainMenu + ThemeSubmenu at 1280x800 and verify theme item bounds are captured
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleMainMenu, cx));
            shell.overlays.push(OverlayLayer::ThemeSubmenu);
            cx.notify();
        });
        cx.run_until_parked();

        let theme_bounds_1280 = view
            .read_with(cx, |shell, _| shell.theme_menu_item_bounds.get())
            .expect("theme menu item bounds at 1280x800");
        assert!(f32::from(theme_bounds_1280.right()) < 1280.0);

        // Resize to 800x500 and switch to ProjectPicker; verify bounds stay within 800x500
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::CloseMainMenu, cx));
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
        });
        cx.run_until_parked();

        let (proj_bounds, search_bounds_800) = view.read_with(cx, |shell, cx| {
            (
                shell.project_button_bounds(cx).expect("project bounds"),
                shell.search_input_bounds(cx).expect("search bounds 800"),
            )
        });
        assert!(f32::from(proj_bounds.right()) < 800.0);
        assert!(f32::from(search_bounds_800.right()) < 800.0);
    }

    #[gpui::test]
    fn phase4_distinct_focus_handles_exist_and_attach_to_view_tree(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        let window_handle = cx
            .window_handle()
            .downcast::<GpuiShellRoot>()
            .expect("downcast window handle");

        let ws = Workspace::new(
            "phase4-tree",
            WorkspaceLocation::local("/tmp/phase4-tree"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            let search_handle = shell.search_input_entity.read(cx).focus_handle(cx);
            let table_handle = shell.table_focus_handle(cx);
            let detail_handle = shell.detail_focus_handle(cx);
            let handles = [
                &shell.focus_handle,
                &table_handle,
                &detail_handle,
                &shell.modal_focus_handle,
                &search_handle,
            ];
            for i in 0..handles.len() {
                for j in (i + 1)..handles.len() {
                    assert_ne!(
                        handles[i], handles[j],
                        "FocusHandle[{i}] and FocusHandle[{j}] must be distinct"
                    );
                }
            }

            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(
                AppAction::SelectLog(Some(Box::new(sample_log(1, "hello")))),
                cx
            ));
        });
        cx.run_until_parked();

        assert!(
            cx.debug_bounds("shell-table-region").is_some(),
            "Table region must be attached to the view tree"
        );
        assert!(
            cx.debug_bounds("shell-detail-region").is_some(),
            "Detail region must be attached to the view tree"
        );

        let table_focused = window_handle
            .update(cx, |shell, window, cx| {
                shell.table_focus_handle(cx).is_focused(window)
            })
            .expect("read window");
        assert!(
            table_focused,
            "table_focus_handle must be focused when a workspace session is active"
        );
    }

    #[gpui::test]
    fn phase4_modal_open_transfers_focus_and_dismiss_restores_previous_focus(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        let window_handle = cx
            .window_handle()
            .downcast::<GpuiShellRoot>()
            .expect("downcast window handle");

        let ws = Workspace::new(
            "phase4-modal-restore",
            WorkspaceLocation::local("/tmp/phase4-modal-restore"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        });
        cx.run_until_parked();

        // 1. Open AboutModal from Table -> modal_focus_handle gains focus
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenAboutModal, cx));
            assert!(shell.previous_focus_handle.is_some());
        });
        cx.run_until_parked();

        let modal_focused = window_handle
            .update(cx, |shell, window, cx| match shell.active_modal {
                Some(ActiveModal::About(ref m)) => m.read(cx).focus_handle(cx).is_focused(window),
                _ => false,
            })
            .expect("read window");
        assert!(
            modal_focused,
            "Opening AboutModal must focus modal_focus_handle"
        );

        // 2. Dismiss via Escape -> restores focus back to table_focus_handle
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        let (table_focused, prev_cleared) = window_handle
            .update(cx, |shell, window, cx| {
                (
                    shell.table_focus_handle(cx).is_focused(window),
                    shell.previous_focus_handle.is_none(),
                )
            })
            .expect("read window");
        assert!(
            table_focused,
            "Dismissing AboutModal must restore table_focus_handle"
        );
        assert!(
            prev_cleared,
            "previous_focus_handle must be cleared after restore"
        );

        // 3. Focus Search -> Open LaunchModal -> Close LaunchModal -> restores Search focus
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::FocusSearch, cx));
        });
        cx.run_until_parked();

        let search_focused_before = window_handle
            .update(cx, |shell, window, cx| {
                shell.is_search_focused()
                    && shell
                        .search_input_entity
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
            })
            .expect("read window");
        assert!(
            search_focused_before,
            "FocusSearch must focus search_input_entity"
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenLaunchModal, cx));
        });
        cx.run_until_parked();

        let (launch_input_focused, search_blurred) = window_handle
            .update(cx, |shell, window, cx| {
                (
                    match shell.active_modal {
                        Some(ActiveModal::Launch(ref m)) => {
                            m.read(cx).active_input_focus_handle(cx).is_focused(window)
                        }
                        _ => false,
                    },
                    !shell.is_search_focused(),
                )
            })
            .expect("read window");
        assert!(
            launch_input_focused,
            "LaunchModal must focus its primary input"
        );
        assert!(
            search_blurred,
            "Opening LaunchModal must blur search_focused"
        );

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::CloseLaunchModal, cx));
        });
        cx.run_until_parked();

        let search_restored = window_handle
            .update(cx, |shell, window, cx| {
                shell.is_search_focused()
                    && shell
                        .search_input_entity
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
            })
            .expect("read window");
        assert!(
            search_restored,
            "Closing LaunchModal must restore focus to search_input_entity"
        );
    }

    #[gpui::test]
    fn phase4_clicking_table_focuses_table_and_blurs_search(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        let window_handle = cx
            .window_handle()
            .downcast::<GpuiShellRoot>()
            .expect("downcast window handle");

        let ws = Workspace::new(
            "phase4-click-table",
            WorkspaceLocation::local("/tmp/phase4-click-table"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            assert!(shell.dispatch_action(AppAction::FocusSearch, cx));
        });
        cx.run_until_parked();

        let search_focused = window_handle
            .update(cx, |shell, window, cx| {
                shell.is_search_focused()
                    && shell
                        .search_input_entity
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
            })
            .expect("read window");
        assert!(search_focused);

        let table_bounds = cx
            .debug_bounds("shell-table-region")
            .expect("table region bounds");
        let click_pos = table_bounds.center();
        cx.simulate_mouse_down(click_pos, MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(click_pos, MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();

        let (table_focused, search_blurred) = window_handle
            .update(cx, |shell, window, cx| {
                (
                    shell.table_focus_handle(cx).is_focused(window),
                    !shell.is_search_focused()
                        && !shell
                            .search_input_entity
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window),
                )
            })
            .expect("read window");
        assert!(
            table_focused,
            "Clicking table must focus table_focus_handle"
        );
        assert!(
            search_blurred,
            "Clicking table must blur search_input_entity"
        );
    }

    #[gpui::test]
    fn shell_clicking_search_opens_autocomplete_and_preserves_focus_across_phases(
        cx: &mut TestAppContext,
    ) {
        use gpui::Modifiers;
        use uwu_ui_core::state::SuggestionKind;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(900.0), px(560.0)));

        view.update(cx, |shell, cx| {
            let mut session = sample_session();
            session.view.search.sync_schema([
                ("level".to_string(), uwu_core_schema::FieldType::Text),
                ("latency".to_string(), uwu_core_schema::FieldType::Number),
                ("service".to_string(), uwu_core_schema::FieldType::Text),
            ]);
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Clicking into the empty search input must open Phase 1 key suggestions immediately
        let search_bounds = view.read_with(cx, |shell, cx| {
            shell
                .search_input_bounds(cx)
                .expect("search input bounds must be recorded")
        });
        cx.simulate_click(search_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert!(shell.is_search_focused());
            assert_eq!(shell.active_context(), KeyContext::Autocomplete);
            let ac = &shell
                .active_session()
                .expect("session")
                .view
                .search
                .autocomplete;
            assert!(ac.is_open, "Clicking search must open Phase 1 suggestions");
            assert_eq!(ac.suggestions.len(), 3);
            assert_eq!(ac.suggestions[0].kind, SuggestionKind::Key);
        });

        // Hovering row 1 syncs selected_index (Zed Ghost List)
        view.update(cx, |shell, cx| {
            assert!(shell.set_autocomplete_hovered_index(1, cx));
        });
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .selected_index,
                1
            );
        });

        // Selecting Phase 1 key transitions to Phase 2 operators, syncs search_input_entity, and keeps focus
        let focused_after_phase1 = view.update_in(cx, |shell, window, cx| {
            assert!(shell.apply_autocomplete_selection_in_window(1, Some(window), cx));
            shell
                .search_input_entity
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        });
        cx.run_until_parked();

        assert!(
            focused_after_phase1,
            "Selecting Phase 1 suggestion must keep search_input_entity focused"
        );
        view.read_with(cx, |shell, cx| {
            let session = shell.active_session().expect("session");
            let q = &session.view.search.query;
            assert!(q.ends_with(':'), "Expected key ending with ':', got '{q}'");
            assert_eq!(shell.search_input(cx).text(), q.as_str());
            assert_eq!(shell.search_input_entity.read(cx).text(), q.as_str());
            assert!(session.view.search.autocomplete.is_open);
            assert_eq!(
                session.view.search.autocomplete.suggestions[0].kind,
                SuggestionKind::OperatorOrValue
            );
        });

        // Escape closes autocomplete while keeping search focused (KeyContext::SearchInput)
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(shell.is_search_focused());
            assert_eq!(shell.active_context(), KeyContext::SearchInput);
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open
            );
        });

        // Clicking search again re-opens suggestions
        cx.simulate_click(search_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |shell, _cx| {
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open,
                "Re-clicking search after Escape must re-open suggestions"
            );
        });
    }

    #[gpui::test]
    fn shell_autocomplete_keyboard_navigation_auto_scrolls_long_list(cx: &mut TestAppContext) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(900.0), px(560.0)));

        view.update(cx, |shell, cx| {
            let mut session = sample_session();
            session.view.search.sync_schema(
                (0..20).map(|i| (format!("field_{i:02}"), uwu_core_schema::FieldType::Text)),
            );
            shell.sessions_mut().push(session);
            cx.notify();
        });
        cx.run_until_parked();

        // Open autocomplete with 20 keys (exceeds MAX_KEY_LIST_HEIGHT = 280px)
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.autocomplete_scroll_handle.offset().y, px(0.0));
            assert_eq!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .suggestions
                    .len(),
                20
            );
        });

        // Press Down 15 times so selected_index moves well past the visible viewport
        for _ in 0..15 {
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
        }

        let scrolled_down_y = view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .selected_index,
                15
            );
            shell.autocomplete_scroll_handle.offset().y
        });
        assert!(
            scrolled_down_y < px(0.0),
            "Pressing Down past visible viewport must auto-scroll popup down, got offset y={scrolled_down_y:?}"
        );

        // Press Up 15 times back to index 0 — popup must scroll back up to top
        for _ in 0..15 {
            cx.simulate_keystrokes("up");
            cx.run_until_parked();
        }
        let scrolled_up_y = view.read_with(cx, |shell, _cx| {
            assert_eq!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .selected_index,
                0
            );
            shell.autocomplete_scroll_handle.offset().y
        });
        assert!(
            scrolled_up_y > scrolled_down_y,
            "Pressing Up back to top must auto-scroll popup up (was {scrolled_down_y:?}, now {scrolled_up_y:?})"
        );
    }

    #[gpui::test]
    fn app_settings_zoom_persists_immediately_and_restores_on_startup(cx: &mut TestAppContext) {
        use clap::Parser;
        use uwu_ui_core::cli::CliArgs;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let temp_dir =
            std::env::temp_dir().join(format!("uwulog_gpui_zoom_persist_{}", uuid::Uuid::new_v4()));
        let settings_path = temp_dir.join("settings.json");

        let mut initial_settings = uwu_core_workspace::AppSettings::default();
        initial_settings.set_storage_path(&settings_path);
        let empty_cli = CliArgs::try_parse_from(["uwu-gui"]).expect("empty cli");

        let (view, cx_win) = cx.add_window_view(|window, cx| {
            GpuiShellRoot::new_with_startup_and_settings(
                empty_cli.clone(),
                WorkspaceStore::default(),
                initial_settings,
                window,
                cx,
            )
        });
        cx_win.refresh().expect("initial refresh");

        // Zoom in 3 times (1.0 -> 1.3) and verify immediate persistence to settings.json
        cx_win.simulate_keystrokes("ctrl-= ctrl-= ctrl-=");
        cx_win.refresh().expect("refresh after zoom in");

        view.read_with(cx_win, |shell, _| {
            assert!((shell.zoom_factor() - 1.3).abs() < 0.001);
            assert_eq!(shell.app_settings().ui_zoom_factor, Some(1.3));
        });

        let reloaded = uwu_core_workspace::AppSettings::load_from_path(&settings_path);
        assert_eq!(reloaded.ui_zoom_factor, Some(1.3));

        // Open a fresh window simulating app restart and verify zoom + rem_size are restored
        let (restarted_view, cx_restarted) = cx.add_window_view(|window, cx| {
            GpuiShellRoot::new_with_startup_and_settings(
                empty_cli,
                WorkspaceStore::default(),
                reloaded,
                window,
                cx,
            )
        });
        cx_restarted.refresh().expect("refresh restarted window");

        restarted_view.read_with(cx_restarted, |shell, _| {
            assert!(
                (shell.zoom_factor() - 1.3).abs() < 0.001,
                "Restarted window must restore zoom_factor=1.3 from settings.json"
            );
        });

        // Reset zoom (Ctrl+0) must clear the override from settings.json
        cx_restarted.simulate_keystrokes("ctrl-0");
        cx_restarted.refresh().expect("refresh after reset zoom");

        let after_reset = uwu_core_workspace::AppSettings::load_from_path(&settings_path);
        assert_eq!(after_reset.ui_zoom_factor, None);
        assert_eq!(after_reset.effective_zoom_factor(), 1.0);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[gpui::test]
    fn header_popovers_switch_cleanly_including_project_picker_to_history_when_zoomed(
        cx: &mut TestAppContext,
    ) {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));

        let ws = Workspace::new(
            "popover-switch-test",
            WorkspaceLocation::local("/tmp/popover-switch-test"),
            SourceType::Process,
        );
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        });
        // Zoom in so header height exceeds 32px, verifying backdrop_top scales with ui_rem
        cx.simulate_keystrokes("ctrl-= ctrl-= ctrl-= ctrl-=");
        cx.refresh().expect("refresh zoomed shell");

        // 1. Open ProjectPicker, then click History button on header
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
            assert!(shell.overlays().is_open(OverlayLayer::ProjectPicker));
        });
        cx.refresh().expect("refresh project picker");

        let history_btn = cx
            .debug_bounds("header-search-history-btn")
            .expect("header-search-history-btn bounds");
        // Click near the bottom of the zoomed button to verify backdrop doesn't swallow it
        let click_pt = point(history_btn.center().x, history_btn.bottom() - px(2.0));
        cx.simulate_mouse_down(click_pt, MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(click_pt, MouseButton::Left, gpui::Modifiers::none());
        cx.refresh().expect("refresh after clicking history button");

        view.read_with(cx, |shell, _| {
            assert!(
                !shell.overlays().is_open(OverlayLayer::ProjectPicker),
                "Clicking History must close ProjectPicker"
            );
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .history
                    .is_open,
                "Clicking History while ProjectPicker is open must open History popup"
            );
        });

        // 2. Opening MainMenu must close History popup
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleMainMenu, cx));
        });
        cx.refresh().expect("refresh main menu");
        view.read_with(cx, |shell, _| {
            assert!(shell.overlays().is_open(OverlayLayer::MainMenu));
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .history
                    .is_open,
                "Opening MainMenu must close History popup"
            );
        });

        // 3. Clicking History while MainMenu is open must close MainMenu and open History
        cx.simulate_mouse_down(click_pt, MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(click_pt, MouseButton::Left, gpui::Modifiers::none());
        cx.refresh()
            .expect("refresh after clicking history from main menu");
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::MainMenu));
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

        // 4. Open ProjectPicker, then focus Search -> must close ProjectPicker & open Autocomplete
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::ToggleProjectPicker, cx));
            assert!(shell.overlays().is_open(OverlayLayer::ProjectPicker));
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .history
                    .is_open
            );
        });
        cx.refresh()
            .expect("refresh project picker before search focus");

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::FocusSearch, cx));
        });
        cx.refresh().expect("refresh after FocusSearch");
        view.read_with(cx, |shell, _| {
            assert!(!shell.overlays().is_open(OverlayLayer::ProjectPicker));
            assert!(shell.search_focused);
            assert!(
                shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open
            );
        });

        // 5. Opening ColumnsModal must close Autocomplete & any transient popovers
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenColumnsModal, cx));
        });
        cx.refresh().expect("refresh columns modal");
        view.read_with(cx, |shell, _| {
            assert!(shell.overlays().is_open(OverlayLayer::ColumnsModal));
            assert!(
                !shell
                    .active_session()
                    .expect("session")
                    .view
                    .search
                    .autocomplete
                    .is_open
            );
        });
    }

    #[gpui::test]
    fn detail_inspector_manual_text_selection_drag_shortcuts_and_context_menu(
        cx: &mut TestAppContext,
    ) {
        use crate::views::detail::fields::build_field_context_menu_items_with_selection;
        use gpui::{Modifiers, MouseButton};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();
        let (view, cx) = cx.add_window_view(|window, cx| {
            window.resize(size(px(1200.0), px(800.0)));
            GpuiShellRoot::new(window, cx)
        });

        let ws = Workspace::new(
            "InspectorSelectWs",
            WorkspaceLocation::local("/tmp/uwu-inspector-select"),
            uwu_core_workspace::SourceType::Process,
        );
        let mut fields1 = uwu_core_schema::LogFields::new();
        fields1.insert("timestamp", serde_json::json!("2026-12-14T16:40:00Z"));
        fields1.insert(
            "message",
            serde_json::json!("line_one alpha_token\nline_two beta_token"),
        );
        fields1.insert("request_id", serde_json::json!("req-abc-999"));
        fields1.insert(
            "metadata.system.infra.cluster",
            serde_json::json!("ap-southeast-cluster-k8s"),
        );
        let mut ev1 = uwu_core_schema::LogEvent::new(
            "2026-12-14T16:40:00Z",
            uwu_core_schema::LogColor::Default,
            "line_one alpha_token\nline_two beta_token",
            fields1,
        );
        ev1.id = 41;

        let mut ev2 = uwu_core_schema::LogEvent::new(
            "2026-12-14T16:41:00Z",
            uwu_core_schema::LogColor::Default,
            "second log message",
            uwu_core_schema::LogFields::new(),
        );
        ev2.id = 42;

        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
            if let Some(session) = shell.active_session_mut() {
                session.view.shared.inspector.width_ratio = 0.25;
            }
            assert!(shell.dispatch_action(AppAction::SelectLog(Some(Box::new(ev1))), cx));
        });
        cx.refresh().expect("render detail inspector");

        // 1. Drag across Parsed Field value ("req-abc-999") -> Ctrl+C copies only selected substring
        let key_bounds = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .layout_bounds_for("detail-kv-key-request_id")
                .expect("parsed field key layout bounds must be recorded after prepaint")
        });
        let val_bounds = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .layout_bounds_for("detail-kv-val-request_id")
                .expect("parsed field value layout bounds must be recorded after prepaint")
        });
        assert!(
            (f32::from(val_bounds.top()) - f32::from(key_bounds.top())).abs() < 2.0,
            "short kv field should stay on the same row: key={key_bounds:?}, val={val_bounds:?}"
        );

        let long_key_bounds = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .layout_bounds_for("detail-kv-key-metadata.system.infra.cluster")
                .expect("long parsed field key layout bounds")
        });
        let long_val_bounds = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .layout_bounds_for("detail-kv-val-metadata.system.infra.cluster")
                .expect("long parsed field value layout bounds")
        });
        assert!(
            long_val_bounds.top() > long_key_bounds.top(),
            "long kv field value must wrap onto the next row instead of squeezing beside the key: key={long_key_bounds:?}, val={long_val_bounds:?}"
        );
        assert!(
            long_val_bounds.size.height < px(32.0),
            "wrapped kv value should fit cleanly on a single full-width line: val={long_val_bounds:?}"
        );
        let start_pt = point(val_bounds.left() + px(2.0), val_bounds.center().y);
        let end_pt = point(val_bounds.right() - px(2.0), val_bounds.center().y);

        cx.simulate_mouse_down(start_pt, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(end_pt, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(end_pt, MouseButton::Left, Modifiers::none());
        cx.refresh().expect("refresh after parsed field drag");

        let selected_kv = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .selected_text()
                .map(str::to_string)
        });
        let selected_kv =
            selected_kv.expect("parsed field drag must produce a non-empty selection");
        assert!(
            "req-abc-999".contains(&selected_kv),
            "selected_kv `{selected_kv}` must be a slice of `req-abc-999`"
        );

        // Ctrl+C must copy the manual inspector selection instead of the full log row
        cx.simulate_keystrokes("ctrl-c");
        let clip = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .expect("clipboard should contain copied selection");
        assert_eq!(clip, selected_kv);

        // Context menu built with active selection includes "Copy selection"
        let menu_items = build_field_context_menu_items_with_selection(
            "request_id",
            "req-abc-999",
            Some(&selected_kv),
        );
        assert_eq!(menu_items[0].label, "Copy selection");
        assert_eq!(
            menu_items[0].copy_value.as_deref(),
            Some(selected_kv.as_str())
        );

        // Right-clicking field preserves selection and attaches selected_text to OpenFieldContextMenu
        cx.simulate_mouse_down(val_bounds.center(), MouseButton::Right, Modifiers::none());
        cx.refresh().expect("refresh after field right-click");
        view.read_with(cx, |shell, _| {
            let menu = shell
                .open_field_context_menu()
                .expect("right-click must open field context menu");
            assert_eq!(menu.selected_text.as_deref(), Some(selected_kv.as_str()));
        });
        cx.simulate_keystrokes("escape");
        cx.refresh().expect("dismiss field context menu");

        // 2. Ctrl+A selects the entire active item ("req-abc-999")
        cx.simulate_keystrokes("ctrl-a");
        cx.refresh().expect("refresh after ctrl-a");
        view.read_with(cx, |shell, cx| {
            assert_eq!(
                shell.detail_inspector.read(cx).selected_text(),
                Some("req-abc-999")
            );
        });

        // 3. Multiline drag inside Message box spans across lines
        let msg_bounds = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .layout_bounds_for("detail-inspector-msg-box")
                .expect("message box layout bounds must be recorded")
        });
        let msg_start = point(msg_bounds.left() + px(2.0), msg_bounds.top() + px(4.0));
        let msg_end = point(msg_bounds.right() - px(2.0), msg_bounds.bottom() - px(4.0));
        cx.simulate_mouse_down(msg_start, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(msg_end, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(msg_end, MouseButton::Left, Modifiers::none());
        cx.refresh().expect("refresh after multiline message drag");

        let selected_msg = view.read_with(cx, |shell, cx| {
            shell
                .detail_inspector
                .read(cx)
                .selected_text()
                .map(str::to_string)
        });
        let selected_msg = selected_msg.expect("multiline drag must select text");
        assert!(
            selected_msg.contains('\n'),
            "multiline drag in Message box should span newline, got: `{selected_msg}`"
        );

        // 4. Selecting a different log clears the previous inspector selection
        view.update(cx, |shell, cx| {
            assert!(shell.dispatch_action(AppAction::SelectLog(Some(Box::new(ev2))), cx));
        });
        cx.refresh().expect("refresh after switching inspected log");
        view.read_with(cx, |shell, cx| {
            assert_eq!(shell.detail_inspector.read(cx).selected_text(), None);
        });
    }

    #[gpui::test]
    fn workspace_capacity_and_display_limit_precedence_and_persistence(cx: &mut TestAppContext) {
        use clap::Parser;
        use uwu_core_workspace::{DEFAULT_DISPLAY_LIMIT, DEFAULT_RING_BUFFER_CAPACITY};
        use uwu_ui_core::cli::CliArgs;

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let unique = uuid::Uuid::new_v4();
        let dir1 = std::env::temp_dir().join(format!("uwu-ws-limits-{unique}-1"));
        let dir2 = std::env::temp_dir().join(format!("uwu-ws-limits-{unique}-2"));
        std::fs::create_dir_all(&dir1).expect("create tempdir 1");
        std::fs::create_dir_all(&dir2).expect("create tempdir 2");
        let dir1_str = dir1.to_string_lossy().to_string();
        let dir2_str = dir2.to_string_lossy().to_string();

        // 1. CLI precedence: explicit CLI flag > saved workspace > SSOT default
        let mut store = WorkspaceStore::default();
        let mut saved_ws = Workspace::new(
            "metrics-api",
            WorkspaceLocation::local(&dir1_str),
            SourceType::Process,
        );
        saved_ws.command_str = "cargo run".to_string();
        saved_ws.capacity = 320_000;
        saved_ws.display_limit = 9_000;
        let saved_id = saved_ws.id;
        store.add_or_update(saved_ws.clone());

        // 1a. No CLI flags -> inherits saved workspace limits
        let cli_saved =
            CliArgs::try_parse_from(["uwu-gui", "--workspace-id", &saved_id.to_string()])
                .expect("parse --workspace-id");
        let (sess_saved, _, _) = GpuiShellRoot::build_initial_session(&cli_saved, &store);
        assert_eq!(sess_saved.session.capacity(), 320_000);
        assert_eq!(sess_saved.session.display_limit(), 9_000);

        // 1b. Explicit CLI -C / -n overrides saved workspace limits
        let cli_override = CliArgs::try_parse_from([
            "uwu-gui",
            "--workspace-id",
            &saved_id.to_string(),
            "-C",
            "750000",
            "-n",
            "15000",
        ])
        .expect("parse override flags");
        let (sess_override, _, _) = GpuiShellRoot::build_initial_session(&cli_override, &store);
        assert_eq!(sess_override.session.capacity(), 750_000);
        assert_eq!(sess_override.session.display_limit(), 15_000);

        // 1c. New unknown workspace without CLI flags -> SSOT defaults
        let cli_new = CliArgs::try_parse_from(["uwu-gui", "--dir", "/tmp/brand-new-ws"])
            .expect("parse --dir");
        let (sess_new, _, _) = GpuiShellRoot::build_initial_session(&cli_new, &store);
        assert_eq!(sess_new.session.capacity(), DEFAULT_RING_BUFFER_CAPACITY);
        assert_eq!(sess_new.session.display_limit(), DEFAULT_DISPLAY_LIMIT);

        // 2. Startup open_workspace_ids restore preserves per-workspace limits
        let mut ws2 = Workspace::new(
            "worker-svc",
            WorkspaceLocation::local(&dir2_str),
            SourceType::Process,
        );
        ws2.capacity = 800_000;
        ws2.display_limit = 20_000;
        store.add_or_update(ws2.clone());
        store.open_workspace_ids = vec![saved_id, ws2.id];
        store.active_workspace_id = Some(saved_id);

        let empty_cli = CliArgs::try_parse_from(["uwu-gui"]).expect("empty cli");
        let (view, cx) = cx.add_window_view(|window, cx| {
            GpuiShellRoot::new_with_startup(empty_cli, store, window, cx)
        });

        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.sessions.len(), 2);
            assert_eq!(shell.sessions[0].session.id, saved_id);
            assert_eq!(shell.sessions[0].session.capacity(), 320_000);
            assert_eq!(shell.sessions[0].session.display_limit(), 9_000);
            assert_eq!(shell.sessions[1].session.id, ws2.id);
            assert_eq!(shell.sessions[1].session.capacity(), 800_000);
            assert_eq!(shell.sessions[1].session.display_limit(), 20_000);
        });

        // 3. Applying updated Launch config persists limits to WorkspaceStore,
        //    and reopening that workspace restores the persisted limits.
        view.update(cx, |shell, cx| {
            let mut draft = shell
                .active_session()
                .expect("active")
                .session
                .source_config
                .clone();
            draft.capacity = 410_000;
            draft.display_limit = 7_500;
            assert!(shell.apply_launch_config(draft, None, cx));

            let stored = shell
                .workspace_store
                .recent_workspaces
                .iter()
                .find(|w| w.id == saved_id)
                .expect("persisted workspace")
                .clone();
            assert_eq!(stored.capacity, 410_000);
            assert_eq!(stored.display_limit, 7_500);

            // Close tab and reopen from WorkspaceStore via OpenWorkspace
            assert!(shell.close_session_at(0, cx));
            assert!(shell.dispatch_action(AppAction::OpenWorkspace(Box::new(stored)), cx));
            let reopened = shell.active_session().expect("reopened session");
            assert_eq!(reopened.session.id, saved_id);
            assert_eq!(reopened.session.capacity(), 410_000);
            assert_eq!(reopened.session.display_limit(), 7_500);
            assert_eq!(reopened.session.engine.max_capacity(), 410_000);
        });

        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[gpui::test]
    fn double_click_auto_fit_and_message_auto_fill_behavior(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton};
        use std::collections::HashMap;
        use uwu_core_schema::{LogColor, LogEvent};

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let _rt_guard = rt.enter();

        let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(720.0)));

        view.update(cx, |shell, cx| {
            let mut session = sample_session();
            let mut f1 = HashMap::new();
            f1.insert(
                "service".to_string(),
                serde_json::json!("\x1b[32mauth-gateway-primary-service\x1b[0m"),
            );
            let mut f2 = HashMap::new();
            f2.insert("service".to_string(), serde_json::json!("billing"));

            let ev1 = LogEvent::new("2026-12-15T18:00:00Z", LogColor::Green, "short msg", f1);
            let ev2 = LogEvent::new("2026-12-15T18:00:01Z", LogColor::Green, "X".repeat(300), f2);
            session
                .view
                .shared
                .columns
                .sync_discovered_keys(&[ev1.clone(), ev2.clone()]);
            if let Some(svc) = session
                .view
                .shared
                .columns
                .columns
                .iter_mut()
                .find(|c| c.name == "service")
            {
                svc.visible = true;
                svc.width = 60.0;
            }
            let stream = session.view.stream_mut(ActiveTab::Filtered);
            stream.cached_logs.push_back(ev1);
            stream.cached_logs.push_back(ev2);
            // Move `service` before `message` so both `service` (idx 2) and `message` (idx 3) are visible
            let svc_idx = session
                .view
                .shared
                .columns
                .columns
                .iter()
                .position(|c| c.name == "service")
                .unwrap();
            let msg_idx = session
                .view
                .shared
                .columns
                .columns
                .iter()
                .position(|c| c.name == "message")
                .unwrap();
            session.view.shared.columns.reorder(svc_idx, msg_idx);
            shell.sessions.push(session);
            shell.active_session_index = 0;
            cx.notify();
        });
        cx.run_until_parked();

        // 1. Double-click on `service` column body divider (timestamp 150 + level 56 + service 60 = 266)
        let svc_pt = point(px(266.0), px(180.0));
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: svc_pt,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_mouse_up(svc_pt, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();

        view.read_with(cx, |shell, _| {
            let cols = &shell.active_session().unwrap().view.shared.columns.columns;
            let svc = cols.iter().find(|c| c.name == "service").unwrap();
            assert!(
                svc.width > 120.0 && svc.width <= 600.0,
                "service width should auto-fit cleanly without ANSI inflation, got {}",
                svc.width
            );
        });

        // 2. Move `message` before `service` so `message`'s right divider sits away from the right-edge v-scrollbar,
        //    then double-click `message`'s divider to auto-fit and cap at 600px, locking user_resized = true.
        let msg_edge_x = view.update(cx, |shell, cx| {
            let cols = &mut shell.active_session_mut().unwrap().view.shared.columns;
            let msg_idx = cols
                .columns
                .iter()
                .position(|c| c.name == "message")
                .unwrap();
            let svc_idx = cols
                .columns
                .iter()
                .position(|c| c.name == "service")
                .unwrap();
            cols.reorder(msg_idx, svc_idx);
            let svc_w = cols
                .columns
                .iter()
                .find(|c| c.name == "service")
                .unwrap()
                .width;
            cx.notify();
            1280.0 - svc_w
        });
        cx.run_until_parked();

        let msg_pt = point(px(msg_edge_x), px(180.0));
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: msg_pt,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_mouse_up(msg_pt, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();

        view.read_with(cx, |shell, _| {
            let cols = &shell.active_session().unwrap().view.shared.columns.columns;
            let msg = cols.iter().find(|c| c.name == "message").unwrap();
            assert_eq!(msg.width, 600.0);
        });
    }
}
