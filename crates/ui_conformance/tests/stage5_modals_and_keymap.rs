//! Stage 5 External Conformance Tests:
//! Launch, Columns, Keymap, Key Customizer & About Modals + Full 36-KeyAction Parity,
//! Chord Conflict Detection, Key Customizer Escape Isolation (H5.1), and Modal Focus Trap (H5.2).

use gpui::TestAppContext;
use uwu_core_keymap::{Key, KeyAction, KeyContext, KeymapManager, Keystroke};
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{SourceConfig, SourceType, Workspace, WorkspaceLocation};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::OverlayLayer;
use uwu_ui_core::state::{ActiveTab, ColumnItem, ColumnModalDraft, ColumnState};
use uwu_ui_core::theme::presets;
use uwu_ui_gpui::theme::core_theme_to_gpui;
use uwu_ui_gpui::views::modals::about::{about_info, render_about_modal};
use uwu_ui_gpui::views::modals::columns::{
    check_and_apply_modal_swap, filter_column_draft_indices, render_columns_modal,
};
use uwu_ui_gpui::views::modals::key_customizer::{
    apply_customizer_binding, find_keybinding_conflicts, render_key_customizer_popup,
    KeyCustomizerState,
};
use uwu_ui_gpui::views::modals::keymap::{
    collect_display_rows, format_context_path, format_keystroke_zed, humanize_action_name,
    render_keymap_modal, KeymapModalState,
};
use uwu_ui_gpui::views::modals::launch::{render_launch_modal, validate_launch_draft};
use uwu_ui_gpui::GpuiShellRoot;

fn make_local_workspace(name: &str, dir: &str) -> Workspace {
    let mut ws = Workspace::new(name, WorkspaceLocation::local(dir), SourceType::Process);
    ws.command_str = "echo hello".to_string();
    ws
}

fn make_log(id: u64, msg: &str) -> LogEvent {
    let mut ev = LogEvent::new(
        "2026-04-01T10:00:00Z",
        LogColor::Green,
        msg,
        LogFields::new(),
    );
    ev.id = id;
    ev
}

// =========================================================================
// 1. About Modal
// =========================================================================

#[test]
fn about_modal_info_and_render() {
    let info = about_info();
    assert!(
        !info.app_name.trim().is_empty(),
        "AboutInfo must provide a non-empty app name"
    );
    assert!(
        !info.version.trim().is_empty(),
        "AboutInfo must provide a non-empty crate version"
    );
    assert!(
        !info.description.trim().is_empty(),
        "AboutInfo must provide a non-empty description"
    );

    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let keymap = KeymapManager::new();
    let _el = render_about_modal(&keymap, &theme);
}

// =========================================================================
// 2. Launch Modal Validation & Draft Apply/Discard
// =========================================================================

#[test]
fn launch_modal_validation_checks_process_and_file_modes() {
    let empty_proc = SourceConfig {
        source_type: SourceType::Process,
        command_str: "   ".to_string(),
        file_path: String::new(),
        working_dir: "/tmp".to_string(),
        capacity: 1000,
        display_limit: 500,
    };
    assert!(
        validate_launch_draft(&empty_proc).is_err(),
        "Process mode with empty command must fail validation"
    );

    let valid_proc = SourceConfig {
        command_str: "cargo run".to_string(),
        ..empty_proc.clone()
    };
    assert!(
        validate_launch_draft(&valid_proc).is_ok(),
        "Process mode with non-empty command must pass validation"
    );

    let empty_file = SourceConfig {
        source_type: SourceType::File,
        command_str: String::new(),
        file_path: "  ".to_string(),
        working_dir: "/tmp".to_string(),
        capacity: 1000,
        display_limit: 500,
    };
    assert!(
        validate_launch_draft(&empty_file).is_err(),
        "File mode with empty file path must fail validation"
    );

    let valid_file = SourceConfig {
        file_path: "/var/log/app.log".to_string(),
        ..empty_file
    };
    assert!(
        validate_launch_draft(&valid_file).is_ok(),
        "File mode with non-empty file path must pass validation"
    );

    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let keymap = KeymapManager::new();
    let _el = render_launch_modal(&valid_proc, &keymap, &theme);
}

// =========================================================================
// 3. Columns Modal Filtering & Drag Live-Swap
// =========================================================================

#[test]
fn columns_modal_filter_and_live_swap() {
    let mut draft = ColumnModalDraft {
        columns: vec![
            ColumnItem {
                name: "timestamp".to_string(),
                visible: true,
                width: 140.0,
            },
            ColumnItem {
                name: "level".to_string(),
                visible: true,
                width: 80.0,
            },
            ColumnItem {
                name: "service".to_string(),
                visible: false,
                width: 120.0,
            },
            ColumnItem {
                name: "message".to_string(),
                visible: true,
                width: 400.0,
            },
        ],
        filter_query: String::new(),
        dragged_index: Some(0),
        animations: Default::default(),
        did_reset: false,
    };

    // Unfiltered returns all 4 indices
    let all_idx = filter_column_draft_indices(&draft);
    assert_eq!(all_idx, vec![0, 1, 2, 3]);

    // Case-insensitive query matches subset
    draft.filter_query = "SERV".to_string();
    assert_eq!(filter_column_draft_indices(&draft), vec![2]);
    draft.filter_query.clear();

    // Live swap dragging row 0 ("timestamp") downward past row 1 ("level") top + threshold
    let row_y_spans = vec![
        (0, 0.0, 28.0),
        (1, 28.0, 56.0),
        (2, 56.0, 84.0),
        (3, 84.0, 112.0),
    ];
    let swapped = check_and_apply_modal_swap(&mut draft, &all_idx, &row_y_spans, Some(42.0));
    assert!(swapped, "Dragging downward across next row must swap");
    assert_eq!(draft.columns[0].name, "level");
    assert_eq!(draft.columns[1].name, "timestamp");
    assert_eq!(draft.dragged_index, Some(1));

    // Live swap dragging back upward
    let swapped_up = check_and_apply_modal_swap(&mut draft, &all_idx, &row_y_spans, Some(10.0));
    assert!(swapped_up, "Dragging upward across previous row must swap");
    assert_eq!(draft.columns[0].name, "timestamp");
    assert_eq!(draft.dragged_index, Some(0));

    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let keymap = KeymapManager::new();
    let col_state = ColumnState::default();
    let _el = render_columns_modal(&col_state, &keymap, &theme);
}

// =========================================================================
// 4. Keymap Modal Display Rows, Zed Formatting & Key Customizer Conflicts
// =========================================================================

#[test]
fn keymap_modal_rows_formatting_and_customizer_conflict_detection() {
    let mut mgr = KeymapManager::new();
    let all_rows = collect_display_rows(&mgr, "");
    assert!(
        all_rows.len() >= 25,
        "Default keymap must list all active bindings and natural unbound actions"
    );
    assert!(
        all_rows.iter().all(|r| r.action != KeyAction::Unbind),
        "Unbind sentinel must not be listed as a regular display row"
    );

    // Search filters by action name / keystroke / context
    let filtered_zoom = collect_display_rows(&mgr, "zoom");
    assert!(
        filtered_zoom.iter().any(|r| r.action == KeyAction::ZoomIn),
        "Searching 'zoom' must include ZoomIn"
    );

    // Zed-style keystroke formatting
    let chord = Keystroke {
        key: Key::K,
        ctrl: true,
        shift: true,
        alt: false,
        mac_cmd: false,
    };
    assert_eq!(format_keystroke_zed(&chord), "Ctrl-Shift-K");
    assert_eq!(
        format_keystroke_zed(&Keystroke::new(Key::PageDown)),
        "PageDown"
    );
    assert!(!humanize_action_name(&KeyAction::OpenKeymapModal).is_empty());
    assert!(!format_context_path(&KeyContext::Autocomplete).is_empty());

    // Conflict detection: Ctrl+K (or whatever OpenKeymapModal / FocusFilter uses)
    let focus_filter_keys = mgr.keystrokes_for_action(&KeyAction::FocusFilter, &KeyContext::Global);
    let existing_ks = focus_filter_keys
        .first()
        .copied()
        .unwrap_or_else(|| Keystroke::ctrl(Key::F));
    let conflicts = find_keybinding_conflicts(
        &mgr,
        &KeyAction::OpenColumnsModal,
        &KeyContext::Global,
        &existing_ks,
    );
    assert!(
        conflicts.iter().any(|c| c.action == KeyAction::FocusFilter),
        "Rebinding another action onto FocusFilter's keystroke in the same context must report conflict"
    );

    // Self-check should NOT report conflict with itself
    let self_conflicts = find_keybinding_conflicts(
        &mgr,
        &KeyAction::FocusFilter,
        &KeyContext::Global,
        &existing_ks,
    );
    assert!(
        self_conflicts.is_empty(),
        "Checking an action against its own existing keystroke must not self-conflict"
    );

    // Applying customizer binding updates draft KeymapManager cleanly
    let mut customizer =
        KeyCustomizerState::new(KeyAction::OpenKeymapModal, KeyContext::Global, None);
    customizer.pending_keystroke = Some(chord);
    assert!(apply_customizer_binding(&mut mgr, &customizer).is_ok());
    let bound = mgr.keystrokes_for_action(&KeyAction::OpenKeymapModal, &KeyContext::Global);
    assert!(
        bound.contains(&chord),
        "apply_customizer_binding must persist the new chord into draft KeymapManager"
    );

    // Render smoke tests
    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let mut modal_state = KeymapModalState::new(&mgr);
    modal_state.open_customizer(KeyAction::OpenKeymapModal, KeyContext::Global, Some(chord));
    let _km = render_keymap_modal(&modal_state, &theme);
    let _kc = render_key_customizer_popup(&modal_state, &theme);
}

// =========================================================================
// 5. Headless GPUI Shell: Stage 5 Modal Lifecycle & H5.1 Escape Isolation
// =========================================================================

#[gpui::test]
fn gpui_shell_stage5_modals_apply_discard_and_customizer_escape_isolation(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let ws = make_local_workspace("stage5-app", "/tmp/stage5-app");
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
    });

    // LaunchModal: Open -> edit draft -> Apply updates session source_config & closes
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenLaunchModal, cx));
        assert!(root.overlays().is_open(OverlayLayer::LaunchModal));
        assert!(
            root.launch_modal_draft().is_some(),
            "OpenLaunchModal must initialize launch_modal_draft from active session"
        );
        if let Some(draft) = root.launch_modal_draft_mut() {
            draft.command_str = "tail -f /tmp/custom.log".to_string();
        }
        assert!(root.dispatch_action(AppAction::ApplyLaunchModal, cx));
        assert!(!root.overlays().is_open(OverlayLayer::LaunchModal));
        assert!(root.launch_modal_draft().is_none());
        assert_eq!(
            root.active_session()
                .map(|s| s.session.source_config.command_str.as_str()),
            Some("tail -f /tmp/custom.log")
        );
    });

    // ColumnsModal: Open -> mutate draft -> Apply commits & closes
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenColumnsModal, cx));
        assert!(root.overlays().is_open(OverlayLayer::ColumnsModal));
        assert!(
            root.active_session()
                .and_then(|s| s.view.shared.columns.draft.as_ref())
                .is_some(),
            "OpenColumnsModal must open active session's ColumnState draft"
        );
        if let Some(draft) = root
            .active_session_mut()
            .and_then(|s| s.view.shared.columns.draft.as_mut())
        {
            if let Some(first) = draft.columns.first_mut() {
                first.visible = !first.visible;
            }
        }
        let expected_first_vis = root
            .active_session()
            .and_then(|s| s.view.shared.columns.draft.as_ref())
            .and_then(|d| d.columns.first())
            .map(|c| c.visible);
        assert!(root.dispatch_action(AppAction::ApplyColumnsModal, cx));
        assert!(!root.overlays().is_open(OverlayLayer::ColumnsModal));
        assert_eq!(
            root.active_session()
                .and_then(|s| s.view.shared.columns.columns.first())
                .map(|c| c.visible),
            expected_first_vis
        );
    });

    // Holdout H5.1: KeymapModal -> KeyCustomizerPopup Escape cancels customizer WITHOUT closing KeymapModal
    let custom_chord = Keystroke {
        key: Key::K,
        ctrl: true,
        shift: true,
        alt: false,
        mac_cmd: false,
    };
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenKeymapModal, cx));
        assert!(root.overlays().is_open(OverlayLayer::KeymapModal));
        assert!(
            root.keymap_modal_state().is_some(),
            "OpenKeymapModal must initialize KeymapModalState"
        );

        if let Some(state) = root.keymap_modal_state_mut() {
            state.open_customizer(
                KeyAction::OpenKeymapModal,
                KeyContext::Global,
                Some(custom_chord),
            );
        }
        assert!(root
            .keymap_modal_state()
            .is_some_and(|s| s.customizer.is_some()));

        // First Escape cancels customizer only; KeymapModal MUST remain open!
        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert!(
            root.keymap_modal_state()
                .is_some_and(|s| s.customizer.is_none()),
            "First Escape must close KeyCustomizerPopup"
        );
        assert!(
            root.overlays().is_open(OverlayLayer::KeymapModal),
            "Closing KeyCustomizerPopup via Escape must NOT dismiss parent KeymapModal"
        );

        // Apply custom keymap and verify immediate resolution in root.keymap()
        let mut updated = root.keymap().clone();
        updated.bind_keystroke(custom_chord, KeyAction::OpenKeymapModal, KeyContext::Global);
        assert!(root.dispatch_action(AppAction::ApplyKeymapModal(Box::new(updated)), cx));
        assert!(!root.overlays().is_open(OverlayLayer::KeymapModal));
        assert!(root.keymap_modal_state().is_none());
        assert_eq!(
            root.keymap()
                .resolve_keystroke(&custom_chord, &KeyContext::Global),
            Some(&KeyAction::OpenKeymapModal)
        );
    });

    // AboutModal Open & Close
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenAboutModal, cx));
        assert!(root.overlays().is_open(OverlayLayer::AboutModal));
        assert!(root.dispatch_action(AppAction::CloseAboutModal, cx));
        assert!(!root.overlays().is_open(OverlayLayer::AboutModal));
    });
}

// =========================================================================
// 6. Headless GPUI Shell: Modal Focus Trap (H5.2) & All 36 KeyActions + Zoom
// =========================================================================

#[gpui::test]
fn gpui_shell_stage5_modal_focus_trap_and_zoom_keybindings(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let ws = make_local_workspace("focus-trap-ws", "/tmp/focus-trap-ws");
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        if let Some(session) = root.active_session_mut() {
            session.view.stream_mut(ActiveTab::Filtered).cached_logs =
                (1..=20).map(|i| make_log(i, &format!("row {i}"))).collect();
        }
        let first = make_log(1, "row 1");
        assert!(root.dispatch_action(AppAction::SelectLog(Some(Box::new(first))), cx));
    });

    // Holdout H5.2: With ColumnsModal open, table keys (j, k, Space, /) must NOT leak to table or search bar
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenColumnsModal, cx));
        assert_eq!(root.active_context(), KeyContext::Modal);
    });

    for key_str in ["j", "k", "down", "up", "space", "/"] {
        cx.simulate_keystrokes(key_str);
    }

    view.read_with(cx, |root, _cx| {
        assert_eq!(
            root.active_session()
                .and_then(|s| s.view.shared.inspector.selected_log.as_ref())
                .map(|e| e.id),
            Some(1),
            "Table navigation keys while ColumnsModal is open must NOT change selected_log"
        );
        assert!(
            !root.is_search_focused(),
            "FocusFilter shortcut while ColumnsModal is open must NOT focus background search bar"
        );
    });

    // Close modal so Global/Table context resumes, then test ZoomIn / ZoomOut / ResetZoom keystrokes
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::CloseColumnsModal, cx));
        assert!((root.zoom_factor() - 1.0).abs() < 0.001);
    });

    cx.simulate_keystrokes("ctrl-=");
    view.read_with(cx, |root, _cx| {
        assert!(
            root.zoom_factor() > 1.05,
            "ZoomIn shortcut (Ctrl-=) must increase zoom_factor above 1.0"
        );
    });

    cx.simulate_keystrokes("ctrl-- ctrl--");
    view.read_with(cx, |root, _cx| {
        assert!(
            root.zoom_factor() < 0.95,
            "ZoomOut shortcut (Ctrl--) must decrease zoom_factor below 1.0"
        );
    });

    cx.simulate_keystrokes("ctrl-0");
    view.read_with(cx, |root, _cx| {
        assert!(
            (root.zoom_factor() - 1.0).abs() < 0.001,
            "ResetZoom shortcut (Ctrl-0) must restore zoom_factor to 1.0"
        );
    });

    // Verify all 35 bindable KeyAction variants are listed in KeyAction::all() and Unbind is the 36th sentinel
    assert_eq!(
        KeyAction::all().len(),
        35,
        "KeyAction::all() must enumerate all 35 bindable actions (excluding sentinel KeyAction::Unbind)"
    );
    assert!(
        !KeyAction::all().contains(&KeyAction::Unbind),
        "KeyAction::Unbind sentinel must be excluded from KeyAction::all()"
    );
}
