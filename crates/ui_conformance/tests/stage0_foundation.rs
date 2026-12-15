//! Stage 0 Foundation Conformance Suite (Icons, Keymap GPUI Adapter, ui_core & GPUI Shell Mount).

use gpui::{
    AssetSource, Focusable, Keystroke as GpuiKeystroke, Modifiers as GpuiModifiers, TestAppContext,
};
use uwu_core_keymap::{Key, KeyAction, KeyContext, KeymapManager, Keystroke};
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
use uwu_icons::{IconName, UwuIconAssets};
use uwu_ui_core::actions::AppEvent;
use uwu_ui_core::overlay::{OverlayLayer, OverlayStack};
use uwu_ui_core::reducer::reduce_sessions;
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::{ActiveTab, ScrollAlign, ScrollCommand};
use uwu_ui_core::theme::{self, presets, Rgba8};
use uwu_ui_gpui::{core_theme_to_gpui, rgba8_to_hsla, GpuiShellRoot};

fn make_test_session() -> GuiSession {
    let cfg = SourceConfig {
        source_type: SourceType::Process,
        command_str: String::new(),
        file_path: String::new(),
        working_dir: String::new(),
        capacity: 100,
        display_limit: 50,
    };
    let ws = WorkspaceSession::new("Conformance".to_string(), WorkspaceLocation::local(""), cfg);
    GuiSession::new(ws)
}

fn make_log(id: u64, msg: &str) -> LogEvent {
    LogEvent {
        id,
        timestamp: "2026-12-11 10:00:00".to_string(),
        timestamp_secs: Some(1_765_447_200.0),
        message: msg.to_string(),
        color: LogColor::Default,
        fields: LogFields::default(),
    }
}

// ============================================================================
// 1. uwu-icons GPUI Embedded SVG AssetSource Conformance (36 Icons)
// ============================================================================

#[test]
fn stage0_all_36_icons_have_valid_embedded_svg_bytes() {
    assert_eq!(IconName::ALL.len(), 36);
    for icon in IconName::ALL {
        let bytes = icon.svg_bytes();
        assert!(!bytes.is_empty(), "Icon {:?} has empty SVG bytes", icon);
        let text = std::str::from_utf8(bytes).expect("SVG must be valid UTF-8");
        assert!(text.contains("<svg"), "Icon {:?} missing <svg tag", icon);
    }
}

#[test]
fn stage0_uwu_icon_assets_load_all_36_icons() {
    let assets = UwuIconAssets;
    for icon in IconName::ALL {
        let loaded = assets
            .load(icon.path())
            .expect("AssetSource::load must not error")
            .expect("AssetSource::load must find every IconName");
        assert_eq!(loaded.as_ref(), icon.svg_bytes());
    }
}

#[test]
fn stage0_uwu_icon_assets_unknown_path_returns_none() {
    let assets = UwuIconAssets;
    let missing = assets
        .load("icons/does_not_exist.svg")
        .expect("Missing icon must return Ok(None)");
    assert!(missing.is_none());
}

#[test]
fn stage0_uwu_icon_assets_list_returns_all_36_paths() {
    let assets = UwuIconAssets;
    let listed = assets
        .list("icons")
        .expect("AssetSource::list must succeed");
    assert_eq!(listed.len(), 36);
    assert!(listed.iter().any(|p| p.as_ref() == "icons/rocket.svg"));
    assert!(listed
        .iter()
        .any(|p| p.as_ref() == "icons/magnifying_glass.svg"));
}

#[test]
fn stage0_icon_into_gpui_svg_builds_element() {
    let svg_el = IconName::Check.into_gpui_svg();
    let _ = svg_el;
    assert_eq!(IconName::Check.path(), "icons/check.svg");
}

// ============================================================================
// 2. uwu-core-keymap GPUI Adapter Conformance (6 Built-in Contexts & Keys)
// ============================================================================

#[test]
fn stage0_all_6_builtin_key_contexts_have_gpui_names() {
    let builtins = KeyContext::all_builtins();
    assert_eq!(builtins.len(), 6);
    let names: Vec<&str> = builtins.iter().map(|c| c.gpui_context_name()).collect();
    assert_eq!(
        names,
        vec![
            "Global",
            "Table",
            "SearchInput",
            "Autocomplete",
            "Modal",
            "RemoteServers",
        ]
    );
}

#[test]
fn stage0_key_context_hierarchy_parent_chain() {
    assert_eq!(KeyContext::RemoteServers.parent(), Some(KeyContext::Modal));
    assert_eq!(KeyContext::Modal.parent(), Some(KeyContext::Global));
    assert_eq!(
        KeyContext::Autocomplete.parent(),
        Some(KeyContext::SearchInput)
    );
    assert_eq!(KeyContext::SearchInput.parent(), Some(KeyContext::Global));
    assert_eq!(KeyContext::Table.parent(), Some(KeyContext::Global));
    assert_eq!(KeyContext::Global.parent(), None);
}

#[test]
fn stage0_key_gpui_roundtrip_all_categories() {
    let samples = [
        Key::A,
        Key::Z,
        Key::Num0,
        Key::Num9,
        Key::Escape,
        Key::Enter,
        Key::Tab,
        Key::Space,
        Key::Backspace,
        Key::Delete,
        Key::Insert,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::Equals,
        Key::Plus,
        Key::Minus,
        Key::OpenBracket,
        Key::CloseBracket,
        Key::Comma,
        Key::Period,
        Key::Slash,
        Key::Backslash,
        Key::Semicolon,
        Key::Quote,
        Key::F1,
        Key::F12,
    ];
    for key in samples {
        let gpui_name = key.to_gpui_key();
        assert_eq!(
            Key::from_gpui_key(gpui_name),
            Some(key),
            "Failed round-trip for {:?} ({})",
            key,
            gpui_name
        );
    }
}

#[test]
fn stage0_keystroke_gpui_roundtrip_with_modifiers() {
    let ks = Keystroke::ctrl(Key::P).with_shift().with_alt();
    let gpui_ks = ks.to_gpui_keystroke();
    assert!(gpui_ks.modifiers.control);
    assert!(gpui_ks.modifiers.shift);
    assert!(gpui_ks.modifiers.alt);
    assert!(!gpui_ks.modifiers.platform);
    assert_eq!(gpui_ks.key, "p");
    assert_eq!(Keystroke::from_gpui_keystroke(&gpui_ks), Some(ks));
    assert!(ks.matches_gpui(&gpui_ks));
}

#[test]
fn stage0_keymap_manager_resolves_gpui_global_shortcut() {
    let km = KeymapManager::new();
    let gpui_ks = GpuiKeystroke {
        modifiers: GpuiModifiers {
            control: true,
            ..Default::default()
        },
        key: "pageup".to_string(),
        key_char: None,
    };
    assert_eq!(
        km.resolve_gpui_keystroke(&gpui_ks, KeyContext::Global),
        Some(KeyAction::PreviousSession)
    );
}

#[test]
fn stage0_keymap_manager_gpui_context_fallthrough_and_override() {
    let km = KeymapManager::new();
    let esc = GpuiKeystroke {
        modifiers: GpuiModifiers::default(),
        key: "escape".to_string(),
        key_char: None,
    };
    assert_eq!(
        km.resolve_gpui_keystroke(&esc, KeyContext::Modal),
        Some(KeyAction::Dismiss)
    );
    // RemoteServers overrides Modal's Escape with Back
    assert_eq!(
        km.resolve_gpui_keystroke(&esc, KeyContext::RemoteServers),
        Some(KeyAction::Back)
    );
}

#[test]
fn stage0_keymap_manager_gpui_autocomplete_priority() {
    let km = KeymapManager::new();
    let down = GpuiKeystroke {
        modifiers: GpuiModifiers::default(),
        key: "down".to_string(),
        key_char: None,
    };
    let ac_action = km.resolve_gpui_keystroke(&down, KeyContext::Autocomplete);
    let table_action = km.resolve_gpui_keystroke(&down, KeyContext::Table);
    assert_eq!(ac_action, Some(KeyAction::SelectNext));
    assert_eq!(table_action, Some(KeyAction::SelectNext));
}

// ============================================================================
// 3. uwu-ui-core Shared State, Theme & Reducer Conformance
// ============================================================================

#[test]
fn stage0_all_5_theme_presets_convert_to_gpui_hsla() {
    let all = [
        presets::nord_dimmed(),
        presets::one_dark(),
        presets::catppuccin_mocha(),
        presets::tokyo_night(),
        presets::light(),
    ];
    assert_eq!(all.len(), 5);
    for core_t in &all {
        let gpui_t = core_theme_to_gpui(core_t);
        assert_eq!(gpui_t.id, core_t.id);
        assert_eq!(gpui_t.appearance, core_t.appearance);
        assert!(gpui_t.surfaces.base.a > 0.99);
        assert!(gpui_t.text.primary.a > 0.99);
    }
}

#[test]
fn stage0_rgba8_to_hsla_preserves_alpha_and_luminance_order() {
    let dark_bg = rgba8_to_hsla(Rgba8::from_rgb(0x14, 0x16, 0x1f));
    let light_bg = rgba8_to_hsla(Rgba8::from_rgb(0xf5, 0xf7, 0xfa));
    let half_alpha = rgba8_to_hsla(Rgba8::from_rgba_unmultiplied(0xff, 0x00, 0x00, 128));
    assert!(light_bg.l > dark_bg.l);
    assert!((half_alpha.a - (128.0 / 255.0)).abs() < 0.01);
}

#[test]
fn stage0_overlay_stack_lifo_and_main_menu_close() {
    let mut stack = OverlayStack::new();
    stack.push(OverlayLayer::MainMenu);
    stack.push(OverlayLayer::ThemeSubmenu);
    assert_eq!(stack.top(), Some(OverlayLayer::ThemeSubmenu));
    assert_eq!(stack.pop(), Some(OverlayLayer::ThemeSubmenu));
    assert_eq!(stack.top(), Some(OverlayLayer::MainMenu));
    stack.push(OverlayLayer::ThemeSubmenu);
    stack.close_main_menu();
    assert!(stack.is_empty());
}

#[tokio::test]
async fn stage0_scroll_align_and_consume_scroll_request() {
    let mut session = make_test_session();
    session.scroll_to_row(4, Some(ScrollAlign::Center));
    assert_eq!(
        session.consume_scroll_request(ActiveTab::Filtered, 10),
        Some((4, Some(ScrollAlign::Center)))
    );
    session.view.stream_mut(ActiveTab::Filtered).pending_scroll =
        Some(ScrollCommand::MaintainOffset(3));
    assert_eq!(
        session.consume_scroll_request(ActiveTab::Filtered, 10),
        Some((3, Some(ScrollAlign::Min)))
    );
}

#[tokio::test]
async fn stage0_reduce_sessions_handles_search_results_ready() {
    let mut sessions = vec![make_test_session()];
    let sid = sessions[0].session.id;
    let qid = sessions[0].view.search.active_query_id;
    reduce_sessions(
        &mut sessions,
        AppEvent::SearchResultsReady {
            session_id: sid,
            query_id: qid,
            total_matched: 2,
            logs: vec![make_log(1, "hello"), make_log(2, "world")],
            is_count_exact: true,
        },
    );
    assert_eq!(
        sessions[0]
            .view
            .stream(ActiveTab::Filtered)
            .cached_logs
            .len(),
        2
    );
}

#[tokio::test]
async fn stage0_reduce_sessions_handles_search_count_updated() {
    let mut sessions = vec![make_test_session()];
    let sid = sessions[0].session.id;
    let qid = sessions[0].view.search.active_query_id;
    reduce_sessions(
        &mut sessions,
        AppEvent::SearchCountUpdated {
            session_id: sid,
            query_id: qid,
            total_matched: 42,
        },
    );
    assert_eq!(sessions[0].view.main_tab().total_matched(), 42);
}

#[tokio::test]
async fn stage0_reduce_sessions_handles_incremental_logs() {
    let mut sessions = vec![make_test_session()];
    let sid = sessions[0].session.id;
    reduce_sessions(
        &mut sessions,
        AppEvent::IncrementalLogsReady {
            session_id: sid,
            matched: 1,
            logs: vec![make_log(10, "live line")],
            total_processed: 10,
        },
    );
    assert_eq!(
        sessions[0]
            .view
            .stream(ActiveTab::Filtered)
            .cached_logs
            .len(),
        1
    );
}

#[tokio::test]
async fn stage0_reduce_sessions_handles_incremental_unfiltered() {
    let mut sessions = vec![make_test_session()];
    let sid = sessions[0].session.id;
    sessions[0].view.open_raw_tab(None);
    reduce_sessions(
        &mut sessions,
        AppEvent::IncrementalUnfilteredReady {
            session_id: sid,
            logs: vec![make_log(11, "raw line")],
        },
    );
    assert_eq!(
        sessions[0]
            .view
            .stream(ActiveTab::Unfiltered)
            .cached_logs
            .len(),
        1
    );
}

#[tokio::test]
async fn stage0_reduce_sessions_handles_reverse_pagination() {
    let mut sessions = vec![make_test_session()];
    let sid = sessions[0].session.id;
    sessions[0].view.stream_mut(ActiveTab::Filtered).cached_logs = vec![make_log(5, "newer")];
    reduce_sessions(
        &mut sessions,
        AppEvent::ReversePaginationReady {
            session_id: sid,
            logs: vec![make_log(1, "older")],
            is_unfiltered: false,
            reached_oldest: true,
        },
    );
    let stream = sessions[0].view.stream(ActiveTab::Filtered);
    assert_eq!(stream.cached_logs.len(), 2);
    assert_eq!(stream.cached_logs[0].id, 1);
    assert!(stream.reached_oldest);
}

// ============================================================================
// 4. Headless GPUI Window Mount & VisualTestContext Conformance (#[gpui::test])
// ============================================================================

#[gpui::test]
fn stage0_gpui_shell_mounts_in_visual_test_context(cx: &mut TestAppContext) {
    let _guard = theme::THEME_TEST_MUTEX
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    cx.run_until_parked();

    view.read_with(cx, |shell, cx| {
        assert_eq!(shell.active_context(), KeyContext::Global);
        assert_eq!(shell.theme().id, theme::active().id);
        let _fh = shell.focus_handle(cx);
    });
}

#[gpui::test]
fn stage0_gpui_shell_switches_themes_and_notifies(cx: &mut TestAppContext) {
    let _guard = theme::THEME_TEST_MUTEX
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let switched = view.update(cx, |shell, cx| shell.set_theme("tokyo-night", cx));
    assert!(switched);
    cx.run_until_parked();

    view.read_with(cx, |shell, _cx| {
        assert_eq!(shell.theme().id, "tokyo-night");
    });

    // Reject unknown theme id gracefully
    let invalid = view.update(cx, |shell, cx| shell.set_theme("nonexistent-theme", cx));
    assert!(!invalid);

    // Restore default preset
    let restored = view.update(cx, |shell, cx| shell.set_theme("nord-dimmed", cx));
    assert!(restored);
}

#[gpui::test]
fn stage0_gpui_shell_keymap_resolves_default_bindings(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    let ks = GpuiKeystroke {
        modifiers: GpuiModifiers {
            alt: true,
            ..Default::default()
        },
        key: "p".to_string(),
        key_char: None,
    };
    view.read_with(cx, |shell, _cx| {
        let action = shell
            .keymap()
            .resolve_gpui_keystroke(&ks, shell.active_context());
        assert_eq!(action, Some(KeyAction::ToggleProjectPicker));
    });
}
