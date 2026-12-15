//! Stage 3 Conformance Suite: Pure GPUI `uniform_list` Virtualized Log Table, Custom ScrollBar,
//! ANSI + Highlight Cells, Autoscroll, Column Resize/Drag-Reorder, Cell Context Menu, Latch & Reverse Pagination.

use gpui::TestAppContext;
use std::collections::HashSet;
use uwu_core_keymap::KeyContext;
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
use uwu_ui_core::actions::{AppAction, AppEvent};
use uwu_ui_core::session::{GuiSession, StreamSummary};
use uwu_ui_core::state::{ActiveTab, ColumnItem, ColumnState};
use uwu_ui_core::theme::presets;
use uwu_ui_gpui::views::table::autoscroll::{
    calc_autoscroll_speed, pick_autoscroll_direction, render_autoscroll_anchor,
    AutoScrollDirection, DEADZONE,
};
use uwu_ui_gpui::views::table::cell::{
    build_highlighted_segments, extract_cell_content, render_cell, CellRenderState,
};
use uwu_ui_gpui::views::table::context_menu::{
    build_cell_menu_items, render_cell_context_menu, CellMenuContext,
};
use uwu_ui_gpui::views::table::header::{
    clamp_column_width, find_drop_target_idx, render_drag_ghost, render_table_header,
    TABLE_HEADER_HEIGHT,
};
use uwu_ui_gpui::views::table::{
    compute_scrollbar_geometry, render_log_table, should_trigger_reverse_pagination,
    TABLE_ROW_HEIGHT,
};
use uwu_ui_gpui::{core_theme_to_gpui, GpuiShellRoot};

fn sample_theme() -> uwu_ui_gpui::GpuiTheme {
    core_theme_to_gpui(&presets::nord_dimmed())
}

fn make_session(name: &str) -> GuiSession {
    let cfg = SourceConfig {
        source_type: SourceType::Process,
        command_str: "echo demo".to_string(),
        file_path: String::new(),
        working_dir: "/tmp".to_string(),
        capacity: 100_000,
        display_limit: 50_000,
    };
    let ws = WorkspaceSession::new(name.to_string(), WorkspaceLocation::local("/tmp"), cfg);
    GuiSession::new(ws)
}

fn make_log(id: u64, level: &str, msg: &str) -> LogEvent {
    let mut fields = LogFields::default();
    fields.insert(
        "level".to_string(),
        serde_json::Value::String(level.to_string()),
    );
    fields.insert(
        "service".to_string(),
        serde_json::Value::String("auth-api".to_string()),
    );
    LogEvent {
        id,
        timestamp: "2026-12-11 14:00:00".to_string(),
        timestamp_secs: Some(1_765_461_600.0),
        message: msg.to_string(),
        color: if level == "ERROR" {
            LogColor::Red
        } else {
            LogColor::Default
        },
        fields,
    }
}

// ============================================================================
// 1. Autoscroll Math & Directions
// ============================================================================

#[test]
fn stage3_autoscroll_speed_deadzone_proportional_and_clamped() {
    assert_eq!(calc_autoscroll_speed(0.0), 0.0);
    assert_eq!(calc_autoscroll_speed(DEADZONE - 1.0), 0.0);
    assert_eq!(calc_autoscroll_speed(-(DEADZONE - 1.0)), 0.0);

    let slow = calc_autoscroll_speed(DEADZONE + 15.0);
    let fast = calc_autoscroll_speed(DEADZONE + 120.0);
    assert!(slow > 0.0 && fast > slow);
    assert!(calc_autoscroll_speed(-(DEADZONE + 50.0)) < 0.0);
    assert_eq!(
        calc_autoscroll_speed(10_000.0),
        calc_autoscroll_speed(5_000.0)
    );

    assert_eq!(
        pick_autoscroll_direction(0.0, 0.0),
        AutoScrollDirection::Idle
    );
    assert_eq!(
        pick_autoscroll_direction(0.0, -5.0),
        AutoScrollDirection::North
    );
    assert_eq!(
        pick_autoscroll_direction(5.0, 5.0),
        AutoScrollDirection::SouthEast
    );
    let _el = render_autoscroll_anchor(100.0, 100.0, &sample_theme());
}

// ============================================================================
// 2. Cell Extraction, ANSI Parsing & Search Term Highlighting
// ============================================================================

#[test]
fn stage3_cell_extraction_strips_newlines_and_reads_standard_and_custom_fields() {
    let ev = make_log(7, "ERROR", "line one\nline two");
    let (disp_msg, raw_msg) = extract_cell_content(&ev, "message");
    assert!(
        !disp_msg.contains('\n'),
        "Display cell text must flatten newlines"
    );
    assert!(
        raw_msg.contains('\n'),
        "Raw cell value must preserve original newlines"
    );

    let (disp_ts, _) = extract_cell_content(&ev, "timestamp");
    assert_eq!(disp_ts.as_ref(), "2026-12-11 14:00:00");

    let (disp_svc, _) = extract_cell_content(&ev, "service");
    assert_eq!(disp_svc.as_ref(), "auth-api");
}

#[test]
fn stage3_cell_ansi_and_term_highlighting_merges_intervals_cleanly() {
    let theme = sample_theme();
    let mut terms = HashSet::new();
    terms.insert("timeout".to_string());

    let text = "\x1b[31mERROR:\x1b[0m connection Timeout on auth-api";
    let segs = build_highlighted_segments(text, theme.text.primary, &terms, &theme);
    assert!(!segs.is_empty());

    let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(joined, "ERROR: connection Timeout on auth-api");
    assert!(
        segs.iter()
            .any(|s| s.text == "ERROR:" && s.color == theme.ansi.red),
        "ANSI red segment must use theme.ansi.red"
    );
    assert!(
        segs.iter()
            .any(|s| s.text == "Timeout" && s.bg == Some(theme.log.term_highlight_bg)),
        "Case-insensitive term highlight must use theme.log.term_highlight_bg"
    );

    let ev = make_log(1, "ERROR", text);
    let _el = render_cell(
        &ev,
        "message",
        theme.status.error,
        &terms,
        CellRenderState {
            is_selected: true,
            is_row_highlighted: false,
        },
        320.0,
        &theme,
    );
}

// ============================================================================
// 3. Cell Right-Click Context Menu
// ============================================================================

#[test]
fn stage3_cell_context_menu_builds_filter_copy_highlight_and_raw_actions() {
    let theme = sample_theme();
    let ctx = CellMenuContext {
        col_name: "service",
        raw_cell_val: "auth-api",
        selected_text: None,
        is_row_highlighted: false,
        event_id: 42,
        is_raw_tab: false,
    };
    let items = build_cell_menu_items(&ctx);
    assert!(
        items.len() >= 4,
        "Expected Include, Exclude, Copy, Highlight menu items"
    );
    assert!(items
        .iter()
        .any(|i| matches!(i.action, AppAction::ApplyFilterTerm(_))));
    assert!(items
        .iter()
        .any(|i| matches!(i.action, AppAction::ExcludeFilterTerm(_))));
    assert!(items
        .iter()
        .any(|i| matches!(i.action, AppAction::ToggleRowHighlight(42))));

    let raw_ctx = CellMenuContext {
        is_raw_tab: true,
        ..ctx
    };
    let raw_items = build_cell_menu_items(&raw_ctx);
    assert!(raw_items
        .iter()
        .any(|i| matches!(i.action, AppAction::FocusInMainAndClearFilter)));

    let _el = render_cell_context_menu(&items, 120.0, 200.0, &theme);
}

// ============================================================================
// 4. Table Header Column Clamping & Drag-Reorder Drop Target
// ============================================================================

#[test]
fn stage3_table_header_clamps_widths_and_finds_drop_target() {
    assert_eq!(TABLE_HEADER_HEIGHT, 28.0);
    assert_eq!(TABLE_ROW_HEIGHT, 24.0);

    assert_eq!(clamp_column_width("timestamp", 20.0), 40.0);
    assert_eq!(clamp_column_width("level", 10.0), 40.0);
    assert_eq!(clamp_column_width("message", 30.0), 40.0);
    assert_eq!(clamp_column_width("custom_col", 10.0), 40.0);

    let cols = vec![
        ColumnItem {
            name: "timestamp".to_string(),
            visible: true,
            width: 150.0,
        },
        ColumnItem {
            name: "level".to_string(),
            visible: true,
            width: 80.0,
        },
        ColumnItem {
            name: "message".to_string(),
            visible: true,
            width: 300.0,
        },
    ];
    let spans = vec![(0.0, 150.0), (150.0, 230.0), (230.0, 530.0)];

    // Dragging "level" into "timestamp" span targets index 0; dragging onto itself returns None
    assert_eq!(find_drop_target_idx("level", &cols, &spans, 50.0), Some(0));
    assert_eq!(find_drop_target_idx("level", &cols, &spans, 190.0), None);
    assert_eq!(find_drop_target_idx("level", &cols, &spans, 350.0), Some(2));

    let theme = sample_theme();
    let col_state = ColumnState::default();
    let _hdr = render_table_header(&cols, &col_state, 0.0, &theme);
    let _ghost = render_drag_ghost("level", 80.0, 180.0, None, &theme);
}

// ============================================================================
// 5. Scrollbar Geometry & Reverse Pagination Trigger
// ============================================================================

#[test]
fn stage3_scrollbar_geometry_and_reverse_pagination_trigger() {
    let hidden = compute_scrollbar_geometry(600.0, 400.0, 0.0);
    assert!(!hidden.visible);

    let mid = compute_scrollbar_geometry(400.0, 4000.0, 1800.0);
    assert!(mid.visible);
    assert!(mid.thumb_size >= 24.0 && mid.thumb_size < 400.0);
    assert!(mid.thumb_offset > 0.0 && mid.thumb_offset + mid.thumb_size <= 400.5);

    let trigger_summary = StreamSummary {
        is_live: false,
        reached_oldest: false,
        is_loading_older: false,
        had_forced_scroll: false,
    };
    assert!(should_trigger_reverse_pagination(Some(0), trigger_summary));
    assert!(!should_trigger_reverse_pagination(
        Some(25),
        trigger_summary
    ));
    assert!(!should_trigger_reverse_pagination(
        Some(0),
        StreamSummary {
            is_live: true,
            ..trigger_summary
        }
    ));
    assert!(!should_trigger_reverse_pagination(
        Some(0),
        StreamSummary {
            reached_oldest: true,
            ..trigger_summary
        }
    ));
}

// ============================================================================
// 6. Headless GPUI Table Navigation, Latch, Highlights, Tabs & 100k Stress (#[gpui::test])
// ============================================================================

#[gpui::test]
fn stage3_shell_table_navigation_selection_copy_and_horizontal_scroll(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    view.update(cx, |shell, _cx| {
        let mut s = make_session("NavDemo");
        s.view.stream_mut(ActiveTab::Filtered).cached_logs = (1..=30)
            .map(|i| make_log(i, "INFO", &format!("log row {i}")))
            .collect();
        shell.sessions_mut().push(s);
    });

    view.read_with(cx, |shell, _cx| {
        assert_eq!(shell.active_context(), KeyContext::Table);
    });

    // SelectLog, NavigateDown, NavigateUp, PageDown, PageUp, ScrollToTop, ScrollToBottom
    let first = make_log(1, "INFO", "log row 1");
    assert!(view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::SelectLog(Some(Box::new(first))), cx)
    }));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::NavigateDown, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::NavigateUp, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::PageDown, cx)));
    assert!(view.update(cx, |shell, cx| shell.dispatch_action(AppAction::PageUp, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ScrollToTop, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ScrollToBottom, cx)));

    // Horizontal scroll actions
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ScrollTableRight, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ScrollTableLeft, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ScrollTableLeftMost, cx)));

    // CopySelectedLog writes to GPUI clipboard
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::CopySelectedLog, cx)));
    let clip = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(
        clip.as_deref().is_some_and(|t| t.contains("log row")),
        "CopySelectedLog must write selected log text to clipboard, got {:?}",
        clip
    );
}

#[gpui::test]
fn stage3_shell_latch_unlatch_highlights_and_raw_stream_tabs(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    view.update(cx, |shell, _cx| {
        let mut s = make_session("LatchDemo");
        s.view.search.query = "level:ERROR".to_string();
        s.view.stream_mut(ActiveTab::Filtered).cached_logs = vec![
            make_log(10, "ERROR", "db failure"),
            make_log(11, "ERROR", "retry failed"),
        ];
        shell.sessions_mut().push(s);
    });

    // Unlatch -> Latch -> ToggleLatch
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::Unlatch, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(
            !shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered)
                .is_auto_scroll
        );
    });
    assert!(view.update(cx, |shell, cx| shell.dispatch_action(AppAction::Latch, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(
            shell
                .active_session()
                .expect("s")
                .view
                .stream(ActiveTab::Filtered)
                .is_auto_scroll
        );
    });
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ToggleLatch, cx)));

    // Highlights: ToggleRowHighlight, ToggleTermHighlight, ClearAllHighlights
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ToggleRowHighlight(10), cx)));
    assert!(view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::ToggleTermHighlight("failure".to_string()), cx)
    }));
    view.read_with(cx, |shell, _cx| {
        let s = shell.active_session().expect("s");
        assert!(s.is_row_highlighted(&10));
        assert!(s.has_any_highlights());
    });
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ClearAllHighlights, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(!shell.active_session().expect("s").has_any_highlights());
    });

    // Raw / Unfiltered stream tab transitions
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::OpenUnfilteredStream(Some(10)), cx)));
    view.read_with(cx, |shell, _cx| {
        assert_eq!(
            shell.active_session().expect("s").view.active_tab,
            ActiveTab::Unfiltered
        );
    });
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::RefreshUnfilteredSnapshot, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::SwitchTab(ActiveTab::Filtered), cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ToggleStreamView, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ViewRawContext, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::CloseUnfilteredStream, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::FocusInMainAndClearFilter, cx)));
    view.read_with(cx, |shell, _cx| {
        let s = shell.active_session().expect("s");
        assert_eq!(s.view.active_tab, ActiveTab::Filtered);
        assert!(s.view.search.query.is_empty());
    });
}

#[gpui::test]
fn stage3_shell_reverse_pagination_and_100k_virtualized_table_render(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    let mut session = make_session("Stress100k");
    let sid = session.session.id;

    // Holdout H3.1: 100k rows with ANSI text must virtualize smoothly (no 100k eager DOM children)
    let long_ansi = format!("\x1b[33mWARN\x1b[0m {}", "payload_chunk_".repeat(64));
    session.view.stream_mut(ActiveTab::Filtered).cached_logs = (100..=100_099)
        .map(|i| make_log(i, "WARN", &long_ansi))
        .collect();
    session.view.stream_mut(ActiveTab::Filtered).is_auto_scroll = false;

    let tx = view.update(cx, |shell, cx| {
        shell.sessions_mut().push(session);
        cx.notify();
        shell.event_tx()
    });
    cx.run_until_parked();

    // LoadOlderLogs + ReversePaginationReady prepends without duplicating IDs
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::LoadOlderLogs(50), cx)));
    tx.send(AppEvent::ReversePaginationReady {
        session_id: sid,
        logs: vec![make_log(1, "INFO", "oldest row")],
        is_unfiltered: false,
        reached_oldest: true,
    })
    .expect("send ReversePaginationReady");
    let drained = view.update(cx, |shell, cx| shell.drain_events(cx));
    assert_eq!(drained, 1);

    let theme = sample_theme();
    view.read_with(cx, |shell, _cx| {
        let s = shell.active_session().expect("s");
        let stream = s.view.stream(ActiveTab::Filtered);
        assert_eq!(stream.cached_logs[0].id, 1);
        assert!(stream.reached_oldest);
        let _el = render_log_table(s, ActiveTab::Filtered, &theme);
    });
}
