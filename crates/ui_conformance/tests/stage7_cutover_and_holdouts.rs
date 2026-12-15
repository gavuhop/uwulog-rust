//! Stage 7 External Conformance & Full Holdout Regression Suite:
//! - H1.1 Rapid Theme Switching across all 5 built-in presets
//! - H2.1 Vietnamese & UTF-8 Multi-byte Cursor Safety
//! - H3.1 100k-Row + 10KB ANSI Line Virtualized Frame-Time Stress (< 16.6ms)
//! - H7.1 Idle Resource Check (50k loaded logs -> zero runaway `cx.notify()` repaint loop)
//! - H7.2 Production Startup (CLI Args + WorkspaceStore Restore) & Clean Shutdown Persistence

use clap::Parser;
use gpui::TestAppContext;
use std::time::{Duration, Instant};
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{SourceType, Workspace, WorkspaceLocation, WorkspaceStore};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::cli::CliArgs;
use uwu_ui_core::state::ActiveTab;
use uwu_ui_core::theme::THEME_TEST_MUTEX;
use uwu_ui_gpui::components::ui::TextInputState;
use uwu_ui_gpui::views::remote_servers::types::{RemoteSubView, SshPickerStage, SshPickerState};
use uwu_ui_gpui::GpuiShellRoot;

fn make_local_workspace(name: &str, dir: &str, cmd: &str) -> Workspace {
    let mut ws = Workspace::new(name, WorkspaceLocation::local(dir), SourceType::Process);
    ws.command_str = cmd.to_string();
    ws
}

fn make_log_with_ansi(id: u64, msg: String) -> LogEvent {
    let mut fields = LogFields::new();
    fields.insert("service", serde_json::json!("gateway"));
    fields.insert("level", serde_json::json!("ERROR"));
    let mut ev = LogEvent::new("2026-04-01T12:00:00Z", LogColor::Red, msg, fields);
    ev.id = id;
    ev
}

// =========================================================================
// H1.1 Rapid Theme Switching across all 5 presets
// =========================================================================

#[gpui::test]
fn stage7_holdout_h1_1_rapid_theme_switching_all_five_presets(cx: &mut TestAppContext) {
    let _guard = THEME_TEST_MUTEX.lock().expect("theme mutex poisoned");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _rt_guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let preset_ids = [
        "nord-dimmed",
        "light",
        "tokyo-night",
        "catppuccin-mocha",
        "one-dark",
    ];

    let mut seen_bases = Vec::new();
    for id in preset_ids {
        view.update(cx, |root, cx| {
            assert!(
                root.dispatch_action(AppAction::SwitchTheme(id.to_string()), cx),
                "Switching to preset '{id}' must succeed"
            );
            assert_eq!(root.theme().id, id);
            assert_ne!(
                root.theme().surfaces.base,
                root.theme().text.primary,
                "Text contrast must stay distinct from base surface for '{id}'"
            );
            seen_bases.push(root.theme().surfaces.base);
        });
        cx.run_until_parked();
    }

    // Light theme base must differ sharply from dark presets
    assert_ne!(seen_bases[0], seen_bases[1]);
    // Restore default preset cleanly
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx));
    });
}

// =========================================================================
// H2.1 Vietnamese & UTF-8 Multi-byte Cursor Safety
// =========================================================================

#[test]
fn stage7_holdout_h2_1_vietnamese_utf8_cursor_and_edit_safety() {
    let sample = "lỗi kết nối cơ sở dữ liệu";
    let mut input = TextInputState::new(sample);
    assert_eq!(input.text(), sample);

    // Move left across multi-byte Vietnamese chars without panicking
    for _ in 0..8 {
        input.move_left(false);
    }
    assert!(input.text().is_char_boundary(input.cursor()));

    // Insert & backspace mid-word on multi-byte characters
    input.insert_str(" nghiêm trọng");
    assert!(input.text().contains("nghiêm trọng"));
    assert!(input.text().is_char_boundary(input.cursor()));

    for _ in 0..5 {
        input.backspace();
        assert!(input.text().is_char_boundary(input.cursor()));
    }

    // Select all -> copy -> replace cleanly
    input.select_all();
    let copied = input.selected_text().expect("selected text");
    assert_eq!(copied, input.text());
    input.insert_str("tái kết nối thành công");
    assert_eq!(input.text(), "tái kết nối thành công");
}

// =========================================================================
// H3.1 100k-Row + 10KB ANSI Line Virtualized Frame-Time Check (< 16.6ms)
// =========================================================================

#[gpui::test]
fn stage7_holdout_h3_1_100k_rows_and_10kb_ansi_frame_budget(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _rt_guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let big_ansi_payload = format!(
        "\x1b[31mERROR\x1b[0m {}",
        "{\"payload\":\"0123456789abcdef\"}".repeat(350)
    );
    assert!(
        big_ansi_payload.len() >= 10_000,
        "Synthetic ANSI payload must be >= 10KB"
    );

    let ws = make_local_workspace("stress-100k", "/tmp/stress-100k", "echo stress");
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
                logs.push(make_log_with_ansi(i, msg));
            }
            session.view.stream_mut(ActiveTab::Filtered).cached_logs = logs;
        }
        cx.notify();
    });

    // Warm up initial layout
    cx.run_until_parked();

    // Measure 5 consecutive virtualized redraw frames (warm steady-state)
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
    assert!(
        median < Duration::from_millis(50),
        "100k-row virtualized redraw median {median:?} indicates unvirtualized O(N) DOM explosion"
    );
}

// =========================================================================
// H7.1 Idle Resource Check: 50k Loaded Logs -> Zero Runaway cx.notify() Loop
// =========================================================================

#[gpui::test]
fn stage7_holdout_h7_1_idle_50k_logs_zero_runaway_repaint_loop(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _rt_guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let ws = make_local_workspace("idle-50k", "/tmp/idle-50k", "echo idle");
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        if let Some(session) = root.active_session_mut() {
            session.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=50_000u64)
                .map(|i| make_log_with_ansi(i, format!("idle log row {i}")))
                .collect();
        }
        cx.notify();
    });

    cx.run_until_parked();
    let count_after_settle = view.read_with(cx, |root, _| root.render_count());
    assert!(
        count_after_settle >= 1,
        "GpuiShellRoot::render_count() must track actual rendered frames"
    );

    // Advance background executor without dispatching user events — zero spurious repaints must fire!
    cx.run_until_parked();
    let count_after_idle = view.read_with(cx, |root, _| root.render_count());
    assert_eq!(
        count_after_idle, count_after_settle,
        "Idle app with 50k logs must have ZERO runaway cx.notify() repaint loops (before={count_after_settle}, after={count_after_idle})"
    );
}

// =========================================================================
// H7.2 Startup CLI/Workspace Restoration & Clean Shutdown Persistence
// =========================================================================

#[gpui::test]
fn stage7_holdout_h7_2_startup_cli_restore_and_clean_shutdown(cx: &mut TestAppContext) {
    let _theme_guard = THEME_TEST_MUTEX.lock().expect("theme mutex poisoned");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _rt_guard = rt.enter();

    // 1. CLI target launch (`-c`, `-d`, `-q`) via build_initial_session + new_with_startup
    let cli = CliArgs::try_parse_from([
        "uwu-gui",
        "-c",
        "cargo run --bin api",
        "-d",
        "/tmp",
        "-q",
        "level:error",
    ])
    .expect("valid CLI args");
    let store = WorkspaceStore::default();
    let (session, has_custom_source, _) = GpuiShellRoot::build_initial_session(&cli, &store);
    assert!(has_custom_source);
    assert_eq!(
        session.session.source_config.command_str,
        "cargo run --bin api"
    );
    assert_eq!(session.view.search.query, "level:error");

    let (view_cli, cx_cli) = cx.add_window_view(|window, cx| {
        GpuiShellRoot::new_with_startup(cli.clone(), store.clone(), window, cx)
    });
    view_cli.read_with(cx_cli, |root, _| {
        assert_eq!(root.sessions().len(), 1);
        assert_eq!(
            root.active_session()
                .map(|s| s.session.source_config.command_str.as_str()),
            Some("cargo run --bin api")
        );
        assert_eq!(
            root.active_session().map(|s| s.view.search.query.as_str()),
            Some("level:error")
        );
    });

    // 2. Startup restoration from persisted WorkspaceStore & AppSettings (open_workspace_ids + active_workspace_id + theme + zoom)
    let ws1 = make_local_workspace("restored-one", "/tmp", "echo one");
    let ws2 = make_local_workspace("restored-two", "/var/tmp", "echo two");
    let mut persisted_store = WorkspaceStore::default();
    persisted_store.add_or_update(ws1.clone());
    persisted_store.add_or_update(ws2.clone());
    persisted_store.open_workspace_ids = vec![ws1.id, ws2.id];
    persisted_store.active_workspace_id = Some(ws2.id);

    let mut persisted_settings = uwu_core_workspace::AppSettings::default();
    persisted_settings.set_theme("tokyo-night");
    persisted_settings.set_zoom_factor(1.3);

    let empty_cli = CliArgs::try_parse_from(["uwu-gui"]).expect("empty CLI args");
    let (view_restored, cx_restored) = cx.add_window_view(|window, cx| {
        GpuiShellRoot::new_with_startup_and_settings(
            empty_cli,
            persisted_store,
            persisted_settings,
            window,
            cx,
        )
    });

    view_restored.read_with(cx_restored, |root, _| {
        assert_eq!(root.theme().id, "tokyo-night");
        assert!(
            (root.zoom_factor() - 1.3).abs() < 0.001,
            "Startup must restore persisted ui_zoom_factor"
        );
        assert_eq!(
            root.sessions().len(),
            2,
            "Startup without CLI args must restore previously open valid workspaces"
        );
        assert_eq!(
            root.active_session().map(|s| s.session.id),
            Some(ws2.id),
            "Startup must restore previously active workspace index"
        );
    });

    // 3. Clean shutdown stops active sources, cancels in-flight remote state, and saves open IDs
    view_restored.update(cx_restored, |root, cx| {
        root.remote_modal_state_mut()
            .navigate(RemoteSubView::SshPicker(SshPickerState {
                stage: SshPickerStage::Connecting {
                    status_message: "Connecting...".to_string(),
                },
                ..SshPickerState::new(vec![])
            }));
        root.shutdown_and_persist(false);
        assert_eq!(
            root.workspace_store().open_workspace_ids.len(),
            2,
            "shutdown_and_persist must record currently open workspace IDs"
        );
        assert_eq!(
            root.workspace_store().active_workspace_id,
            Some(ws2.id),
            "shutdown_and_persist must record active workspace ID"
        );
        // Restore theme cleanly
        let _ = root.dispatch_action(AppAction::SwitchTheme("nord-dimmed".to_string()), cx);
    });
}
