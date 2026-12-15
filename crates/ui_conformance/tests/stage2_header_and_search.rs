//! Stage 2 Conformance Suite: Header, Pure GPUI TextInput (UTF-8/IME + Filter DSL Highlight),
//! Autocomplete Popup, Search History Popup, Log Counter, Toolbar & Search/Source AppActions.

use gpui::{Keystroke as GpuiKeystroke, Modifiers as GpuiModifiers, TestAppContext};
use uwu_core_keymap::KeyContext;
use uwu_core_schema::{FieldType, LogColor, LogEvent, LogFields};
use uwu_core_workspace::{
    EnvLoadStatus, SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession,
};
use uwu_ui_core::actions::{AppAction, AppEvent};
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::{generate_suggestions, ActiveTab};
use uwu_ui_core::theme::presets;
use uwu_ui_gpui::components::autocomplete_popup::{
    render_autocomplete_popup, AutocompletePopupModel,
};
use uwu_ui_gpui::components::history_popup::{render_history_popup, HistoryPopupModel};
use uwu_ui_gpui::components::ui::input::{
    tokenize_filter_dsl, DslTokenKind, TextInput, TextInputState,
};
use uwu_ui_gpui::views::header::counter::{build_log_counter_model, render_log_counter};
use uwu_ui_gpui::views::header::render_header;
use uwu_ui_gpui::views::header::search_bar::render_search_bar;
use uwu_ui_gpui::views::header::toolbar::{
    build_toolbar_state, render_environment_status, render_toolbar,
};
use uwu_ui_gpui::views::header::window_controls::WindowControlsPlatform;
use uwu_ui_gpui::{core_theme_to_gpui, GpuiShellRoot};

fn sample_theme() -> uwu_ui_gpui::GpuiTheme {
    core_theme_to_gpui(&presets::nord_dimmed())
}

fn make_session_with_schema() -> GuiSession {
    let cfg = SourceConfig {
        source_type: SourceType::Process,
        command_str: "echo hello".to_string(),
        file_path: String::new(),
        working_dir: "/tmp".to_string(),
        capacity: 1000,
        display_limit: 500,
    };
    let ws = WorkspaceSession::new(
        "SearchDemo".to_string(),
        WorkspaceLocation::local("/tmp"),
        cfg,
    );
    let mut session = GuiSession::new(ws);
    session.view.search.sync_schema([
        ("level".to_string(), FieldType::Text),
        ("service".to_string(), FieldType::Text),
        ("latency".to_string(), FieldType::Number),
    ]);
    session
}

fn populate_autocomplete(session: &mut GuiSession) {
    let fields = session.view.search.get_available_fields();
    let (suggestions, range) = generate_suggestions(&session.view.search.query, &fields);
    session.view.search.autocomplete.suggestions = suggestions;
    session.view.search.autocomplete.active_token_range = range;
    session.view.search.autocomplete.is_open =
        !session.view.search.autocomplete.suggestions.is_empty();
    session.view.search.autocomplete.selected_index = 0;
}

fn make_log(id: u64, msg: &str) -> LogEvent {
    LogEvent {
        id,
        timestamp: "2026-12-11 12:00:00".to_string(),
        timestamp_secs: Some(1_765_454_400.0),
        message: msg.to_string(),
        color: LogColor::Default,
        fields: LogFields::default(),
    }
}

// ============================================================================
// 1. Pure GPUI TextInputState (UTF-8 Vietnamese & IME Composition Safety — H2.1)
// ============================================================================

#[test]
fn stage2_text_input_utf8_vietnamese_cursor_and_editing_safe() {
    let mut state = TextInputState::default();
    let vn = "lỗi kết nối cơ sở dữ liệu";
    state.insert_str(vn);
    assert_eq!(state.text(), vn);
    assert_eq!(state.cursor(), vn.len());
    assert!(state.text().is_char_boundary(state.cursor()));

    // Move left 4 chars ("liệu") and verify valid char boundary + backspace deletes " "
    for _ in 0..4 {
        state.move_left(false);
        assert!(state.text().is_char_boundary(state.cursor()));
    }
    state.backspace();
    assert_eq!(state.text(), "lỗi kết nối cơ sở dữliệu");

    // Select all & replace cleanly
    state.select_all();
    assert_eq!(state.selected_text(), Some("lỗi kết nối cơ sở dữliệu"));
    state.insert_str("level:error");
    assert_eq!(state.text(), "level:error");
    assert_eq!(state.selection(), None);
}

#[test]
fn stage2_text_input_home_end_delete_and_selection_extend() {
    let mut state = TextInputState::new("abc def");
    state.move_home(false);
    assert_eq!(state.cursor(), 0);
    state.move_right(true);
    state.move_right(true);
    state.move_right(true);
    assert_eq!(state.selected_text(), Some("abc"));
    state.delete();
    assert_eq!(state.text(), " def");
    state.move_end(false);
    assert_eq!(state.cursor(), state.text().len());
}

#[test]
fn stage2_text_input_ime_marked_composition_and_commit() {
    let mut state = TextInputState::new("message:");
    state.set_marked_text("loix");
    assert_eq!(state.text(), "message:loix");
    assert!(state.marked_range().is_some());

    // IME replaces preedit with accented Vietnamese text on commit
    state.commit_ime_text("lỗi");
    assert_eq!(state.text(), "message:lỗi");
    assert_eq!(state.marked_range(), None);
    assert_eq!(state.cursor(), state.text().len());
}

// ============================================================================
// 2. Filter DSL Syntax Highlighting Tokenizer (Holdout H2.2)
// ============================================================================

#[test]
fn stage2_filter_dsl_tokenizer_highlights_complex_query_with_exact_spans() {
    let q = r#"level:error AND (service:"auth-api" OR latency >= 250) NOT message~"timeout""#;
    let spans = tokenize_filter_dsl(q);
    assert!(
        !spans.is_empty(),
        "Tokenizer must emit spans for non-empty DSL query"
    );

    // Every span must align to valid UTF-8 boundaries and reconstruct without gaps/overlaps
    let mut prev_end = 0usize;
    for sp in &spans {
        assert!(q.is_char_boundary(sp.range.start));
        assert!(q.is_char_boundary(sp.range.end));
        assert!(sp.range.start >= prev_end, "Overlapping DSL spans");
        prev_end = sp.range.end;
    }

    let has_kind = |k: DslTokenKind, slice: &str| {
        spans
            .iter()
            .any(|s| s.kind == k && &q[s.range.clone()] == slice)
    };
    assert!(has_kind(DslTokenKind::Key, "level"), "Expected Key 'level'");
    assert!(
        has_kind(DslTokenKind::LogicalOp, "AND"),
        "Expected LogicalOp 'AND'"
    );
    assert!(
        has_kind(DslTokenKind::LogicalOp, "OR"),
        "Expected LogicalOp 'OR'"
    );
    assert!(
        has_kind(DslTokenKind::LogicalOp, "NOT"),
        "Expected LogicalOp 'NOT'"
    );
    assert!(
        has_kind(DslTokenKind::QuotedString, "\"auth-api\""),
        "Expected QuotedString"
    );
    assert!(
        has_kind(DslTokenKind::Operator, ">="),
        "Expected Operator '>='"
    );
    assert!(
        has_kind(DslTokenKind::Number, "250"),
        "Expected Number '250'"
    );
}

#[test]
fn stage2_text_input_renders_plain_password_and_dsl_highlighted() {
    let theme = sample_theme();
    let state = TextInputState::new("level:error");
    let _plain = TextInput::new("in-plain")
        .placeholder("Filter...")
        .bordered()
        .render(&state, true, &theme);
    let _pass = TextInput::new("in-pass")
        .password(true)
        .render(&state, false, &theme);
    let _dsl = TextInput::new("in-dsl")
        .dsl_highlighted(true)
        .width(320.0)
        .render(&state, true, &theme);
    assert_eq!(state.text(), "level:error");
}

// ============================================================================
// 3. Autocomplete & Search History Popups
// ============================================================================

#[tokio::test]
async fn stage2_autocomplete_popup_model_and_render_reflect_suggestions() {
    let theme = sample_theme();
    let mut session = make_session_with_schema();
    session.view.search.query = "lev".to_string();
    populate_autocomplete(&mut session);

    let model = AutocompletePopupModel::from_session(&session);
    assert!(model.is_open, "Autocomplete should open for prefix 'lev'");
    assert!(
        !model.items.is_empty(),
        "Expected schema suggestion for 'level'"
    );
    assert!(render_autocomplete_popup(&session, &theme).is_some());
}

#[tokio::test]
async fn stage2_history_popup_model_and_render_reflect_recorded_queries() {
    let theme = sample_theme();
    let mut session = make_session_with_schema();
    session.view.search.history.record("level:error");
    session.view.search.history.record("service:api");
    session.view.search.history.is_open = true;

    let model = HistoryPopupModel::from_session(&session);
    assert!(model.is_open);
    assert_eq!(model.entries.len(), 2);
    assert_eq!(model.entries[0], "service:api");
    assert!(render_history_popup(&session, &theme).is_some());
}

// ============================================================================
// 4. Header Log Counter, Toolbar, Search Bar & Header Composition
// ============================================================================

#[tokio::test]
async fn stage2_log_counter_formats_unfiltered_and_filtered_counts() {
    let theme = sample_theme();
    let mut session = make_session_with_schema();

    let raw_model = build_log_counter_model(&session);
    assert!(!raw_model.is_filtering);
    assert_eq!(raw_model.text, "0");
    assert!(raw_model.tooltip.contains("Main Stream"));

    // Simulate active filtered query with exact and approximate counts
    session.view.search.query = "level:error".to_string();
    let qid = session.view.search.active_query_id;
    session.apply_search_results(
        qid,
        1500,
        vec![make_log(1, "err1"), make_log(2, "err2")],
        false,
    );

    let filtered_model = build_log_counter_model(&session);
    assert!(filtered_model.is_filtering);
    assert_eq!(filtered_model.text, "2/1,500+");
    assert!(filtered_model.tooltip.contains("level:error"));

    let _el = render_log_counter(&session, &theme);
}

#[tokio::test]
async fn stage2_toolbar_state_and_environment_status_render() {
    let theme = sample_theme();
    let mut session = make_session_with_schema();
    let started_at = std::time::Instant::now();
    session.session.env_status = EnvLoadStatus::Loading { started_at };

    let state = build_toolbar_state(&session, true);
    assert!(state.is_columns_open);
    assert!(
        state.can_start,
        "Process session with non-empty command should be startable"
    );
    assert!(matches!(state.env_status, EnvLoadStatus::Loading { .. }));

    let _tb = render_toolbar(&session, true, &theme);
    assert!(render_environment_status(&session, &theme).is_some());
}

#[tokio::test]
async fn stage2_header_and_search_bar_render_cleanly() {
    let theme = sample_theme();
    let session = make_session_with_schema();
    let input = TextInputState::new("level:warn");
    let _sb = render_search_bar(&session, &input, true, &theme);
    let _hdr = render_header(
        WindowControlsPlatform::Linux,
        Some(&session),
        &input,
        true,
        false,
        false,
        &theme,
    );
    assert_eq!(input.text(), "level:warn");
}

// ============================================================================
// 5. Headless GPUI Shell Stage 2 Action & KeyContext Conformance (#[gpui::test])
// ============================================================================

#[gpui::test]
fn stage2_shell_focus_search_apply_exclude_commit_and_clear(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    view.update(cx, |shell, _cx| {
        shell.sessions_mut().push(make_session_with_schema());
    });

    // FocusSearch opens Phase 1 schema autocomplete (KeyContext::Autocomplete) when schema has fields
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::FocusSearch, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(shell.is_search_focused());
        assert_eq!(shell.active_context(), KeyContext::Autocomplete);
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

    // ApplyFilterTerm & ExcludeFilterTerm update both session query and search_input
    assert!(view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::ApplyFilterTerm("level:error".to_string()), cx)
    }));
    assert!(view.update(cx, |shell, cx| {
        shell.dispatch_action(
            AppAction::ExcludeFilterTerm("service:health".to_string()),
            cx,
        )
    }));
    view.read_with(cx, |shell, _cx| {
        let q = &shell.active_session().expect("session").view.search.query;
        assert!(q.contains("level:error"), "Query missing applied term: {q}");
        assert!(
            q.contains("-service:health") || q.contains("NOT service:health"),
            "Query missing excluded term: {q}"
        );
        assert_eq!(shell.search_input().text(), q.as_str());
    });

    // CommitSearch records into history
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::CommitSearch, cx)));
    view.read_with(cx, |shell, _cx| {
        let hist = &shell
            .active_session()
            .expect("session")
            .view
            .search
            .history
            .entries;
        assert!(
            !hist.is_empty(),
            "CommitSearch must record query into search history"
        );
    });

    // ToggleSearchHistory toggles open/close
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ToggleSearchHistory, cx)));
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

    // ClearQuery empties query & input
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::ClearQuery, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(shell
            .active_session()
            .expect("session")
            .view
            .search
            .query
            .is_empty());
        assert!(shell.search_input().text().is_empty());
    });
}

#[gpui::test]
fn stage2_shell_autocomplete_navigation_confirm_and_context_priority(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    view.update(cx, |shell, cx| {
        let mut s = make_session_with_schema();
        s.view.search.query = "l".to_string();
        populate_autocomplete(&mut s);
        shell.sessions_mut().push(s);
        shell.dispatch_action(AppAction::FocusSearch, cx);
    });

    view.read_with(cx, |shell, _cx| {
        assert_eq!(
            shell.active_context(),
            KeyContext::Autocomplete,
            "When autocomplete popup is open & search focused, active_context must be Autocomplete"
        );
    });

    // AutocompleteNext / Prev / Confirm
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::AutocompleteNext, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::AutocompletePrev, cx)));
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::AutocompleteConfirm, cx)));

    view.read_with(cx, |shell, _cx| {
        let q = &shell.active_session().expect("session").view.search.query;
        assert!(
            q.len() > 1,
            "Confirming autocomplete must insert suggestion into query, got '{q}'"
        );
        assert_eq!(shell.search_input().text(), q.as_str());
    });
}

#[gpui::test]
fn stage2_shell_escape_closes_autocomplete_without_clearing_overlays_or_quitting(
    cx: &mut TestAppContext,
) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    view.update(cx, |shell, cx| {
        let mut s = make_session_with_schema();
        s.view.search.query = "lev".to_string();
        populate_autocomplete(&mut s);
        shell.sessions_mut().push(s);
        shell.dispatch_action(AppAction::FocusSearch, cx);
    });

    // DismissTopLayer (triggered by Escape) closes autocomplete popup first
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::DismissTopLayer, cx)));
    view.read_with(cx, |shell, _cx| {
        let s = shell.active_session().expect("session");
        assert!(
            !s.view.search.autocomplete.is_open,
            "Escape must close autocomplete popup"
        );
        assert!(!shell.should_quit());
    });
}

#[gpui::test]
fn stage2_shell_dismiss_field_warnings_and_source_lifecycle_actions(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    view.update(cx, |shell, _cx| {
        let mut s = make_session_with_schema();
        s.view.warnings.sync(1, vec![("level".to_string(), 5)]);
        shell.sessions_mut().push(s);
    });

    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::DismissFieldWarnings, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(shell
            .active_session()
            .expect("session")
            .view
            .warnings
            .visible_collisions()
            .is_empty());
    });

    // StopSource marks user_stopped_source = true; StartSource clears it; RestartSource works cleanly
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::StopSource, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(shell.active_session().expect("session").user_stopped_source);
    });
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::StartSource, cx)));
    view.read_with(cx, |shell, _cx| {
        assert!(!shell.active_session().expect("session").user_stopped_source);
    });
    assert!(view.update(cx, |shell, cx| shell
        .dispatch_action(AppAction::RestartSource, cx)));
}

#[gpui::test]
fn stage2_shell_search_events_update_counter_and_results(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    let session = make_session_with_schema();
    let sid = session.session.id;
    let qid = session.view.search.active_query_id;

    let tx = view.update(cx, |shell, _cx| {
        shell.sessions_mut().push(session);
        shell.event_tx()
    });

    tx.send(AppEvent::SearchResultsReady {
        session_id: sid,
        query_id: qid,
        total_matched: 10,
        logs: vec![make_log(1, "err one")],
        is_count_exact: false,
    })
    .expect("send SearchResultsReady");

    tx.send(AppEvent::SearchCountUpdated {
        session_id: sid,
        query_id: qid,
        total_matched: 25,
    })
    .expect("send SearchCountUpdated");

    let drained = view.update(cx, |shell, cx| shell.drain_events(cx));
    assert_eq!(drained, 2);

    view.read_with(cx, |shell, _cx| {
        let s = shell.active_session().expect("session");
        assert_eq!(s.view.main_tab().total_matched(), 25);
        assert_eq!(s.view.stream(ActiveTab::Filtered).cached_logs.len(), 1);
    });

    // Verify Ctrl+F keystroke resolves to FocusFilter in Global context
    let ctrl_f = GpuiKeystroke {
        modifiers: GpuiModifiers {
            control: true,
            ..Default::default()
        },
        key: "f".to_string(),
        key_char: None,
    };
    view.read_with(cx, |shell, _cx| {
        assert!(shell
            .keymap()
            .resolve_gpui_keystroke(&ctrl_f, KeyContext::Global)
            .is_some());
    });
}
