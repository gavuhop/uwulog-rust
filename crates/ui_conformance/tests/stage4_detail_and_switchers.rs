//! Stage 4 External Conformance Tests:
//! Log Detail Inspector (`detail/{mod,fields,text_box}`), Project Picker (`modals/project_picker`),
//! DevContainer & Source Switcher (`header/devcontainer`), Main Menu & Theme Submenu
//! (`components/menu_popup`), Stage 4 Overlay Layers, and Stage 4 Session/Workspace `AppAction`s.

use gpui::TestAppContext;
use serde_json::json;
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{
    DockerConnectionOptions, RemoteConnectionOptions, SourceConfig, SourceType, Workspace,
    WorkspaceLocation, WorkspaceSession, WorkspaceStore,
};
use uwu_driver_transport::docker::DockerContainerInfo;
use uwu_icons::IconName;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::{OverlayLayer, OverlayStack};
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::theme::{presets, THEME_TEST_MUTEX};
use uwu_ui_gpui::components::menu_popup::{
    build_main_menu_items, render_main_menu_popup, ThemeSubmenuPreviewState,
};
use uwu_ui_gpui::theme::{active_gpui_theme, core_theme_to_gpui, switch_gpui_theme};
use uwu_ui_gpui::views::detail::fields::{
    build_field_context_menu_items, render_kv_field, render_meta_field,
};
use uwu_ui_gpui::views::detail::text_box::render_text_box;
use uwu_ui_gpui::views::detail::{cluster_log_fields, extract_parsed_fields, render_detail};
use uwu_ui_gpui::views::header::devcontainer::{
    compute_switcher_popup_dimensions, filter_project_candidate_containers,
    render_docker_source_switcher_pill, render_source_switcher_popup, ActiveContainerSessionInfo,
    LocalDevContainerProbeCache, SwitcherContainersState,
};
use uwu_ui_gpui::views::modals::project_picker::{
    filter_project_picker_entries, format_project_display_label, render_project_picker_popup,
    ProjectPickerSessionInfo,
};
use uwu_ui_gpui::GpuiShellRoot;

fn sample_source_config(cmd: &str) -> SourceConfig {
    SourceConfig {
        source_type: SourceType::Process,
        command_str: cmd.to_string(),
        file_path: String::new(),
        working_dir: "/tmp".to_string(),
        capacity: 1_000,
        display_limit: 500,
    }
}

fn make_local_workspace(name: &str, dir: &str) -> Workspace {
    let mut ws = Workspace::new(name, WorkspaceLocation::local(dir), SourceType::Process);
    ws.command_str = "echo hi".to_string();
    ws
}

fn make_docker_workspace(
    name: &str,
    container_name: &str,
    compose_project: Option<&str>,
    local_folder: Option<&str>,
) -> Workspace {
    let mut docker_opts = DockerConnectionOptions::new(container_name, "/workspaces/app")
        .with_container_id(format!("cid-{container_name}"));
    docker_opts.local_folder = local_folder.map(str::to_string);
    docker_opts.compose_project = compose_project.map(str::to_string);
    docker_opts.compose_service = Some(container_name.to_string());
    docker_opts.is_devcontainer = true;
    docker_opts.follow_container_logs = true;
    let mut ws = Workspace::new(
        name,
        WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(docker_opts)),
        SourceType::Process,
    );
    ws.command_str = "docker logs -f".to_string();
    ws
}

fn make_container_info(
    name: &str,
    compose_project: Option<&str>,
    local_folder: Option<&str>,
) -> DockerContainerInfo {
    DockerContainerInfo {
        id: format!("id-{name}"),
        name: name.to_string(),
        image: "img:latest".to_string(),
        status: "Up 2 minutes".to_string(),
        local_folder: local_folder.map(str::to_string),
        config_file: None,
        compose_project: compose_project.map(str::to_string),
        compose_service: Some(name.to_string()),
        is_devcontainer: true,
    }
}

fn make_rich_log_event(id: u64) -> LogEvent {
    let mut fields = LogFields::new();
    fields.insert("timestamp", json!("2026-04-01T12:00:00Z"));
    fields.insert("level", json!("ERROR"));
    fields.insert(
        "message",
        json!("\x1b[31mDatabase connection timeout\x1b[0m"),
    );
    fields.insert("service", json!("auth-api"));
    fields.insert("meta.region", json!("ap-southeast-1"));
    fields.insert("latency_ms", json!(420));
    fields.insert("meta.az", json!("az-1"));
    fields.insert("nullable_field", serde_json::Value::Null);
    fields.insert("meta.cluster.name", json!("prod-01"));

    let mut ev = LogEvent::new(
        "2026-04-01T12:00:00Z",
        LogColor::Red,
        "\x1b[31mDatabase connection timeout\x1b[0m",
        fields,
    );
    ev.id = id;
    ev
}

// =========================================================================
// 1. Detail Inspector: field clustering, extraction, context menu & render
// =========================================================================

#[test]
fn detail_cluster_log_fields_preserves_first_appearance_and_groups_prefixes() {
    let keys = [
        "service".to_string(),
        "meta.region".to_string(),
        "latency_ms".to_string(),
        "meta.az".to_string(),
        "meta.cluster.name".to_string(),
        "request_id".to_string(),
    ];
    let input: Vec<(&String, usize)> = keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let clustered = cluster_log_fields(input);
    let ordered_keys: Vec<&str> = clustered.iter().map(|(k, _)| k.as_str()).collect();

    assert_eq!(
        ordered_keys,
        vec![
            "service",
            "meta.az",
            "meta.cluster.name",
            "meta.region",
            "latency_ms",
            "request_id",
        ],
        "Prefix cluster `meta.*` must group at its first natural appearance and sort nested keys"
    );
}

#[test]
fn detail_extract_parsed_fields_excludes_canonical_metadata_and_keeps_nulls() {
    let event = make_rich_log_event(42);
    let parsed = extract_parsed_fields(&event);
    let keys: Vec<&str> = parsed.iter().map(|(k, _)| k.as_str()).collect();

    assert!(!keys.contains(&"timestamp"));
    assert!(!keys.contains(&"level"));
    assert!(!keys.contains(&"message"));
    assert_eq!(
        keys,
        vec![
            "service",
            "meta.az",
            "meta.cluster.name",
            "meta.region",
            "latency_ms",
            "nullable_field",
        ]
    );
    let null_entry = parsed
        .iter()
        .find(|(k, _)| k.as_str() == "nullable_field")
        .expect("nullable_field must be preserved");
    assert!(null_entry.1.is_null());
}

#[test]
fn detail_field_context_menu_items_include_exclude_and_copy() {
    let items = build_field_context_menu_items("service", "auth-api");
    assert!(
        items.len() >= 3,
        "Field context menu must offer Include, Exclude, and Copy Value actions"
    );

    let has_include = items.iter().any(|item| {
        matches!(
            &item.action,
            Some(AppAction::ApplyFilterTerm(term))
                if term.contains("service") && term.contains("auth-api")
        )
    });
    let has_exclude = items.iter().any(|item| {
        matches!(
            &item.action,
            Some(AppAction::ExcludeFilterTerm(term))
                if term.contains("service") && term.contains("auth-api")
        )
    });
    let has_copy = items
        .iter()
        .any(|item| item.copy_value.as_deref() == Some("auth-api"));

    assert!(has_include, "Expected Include filter action item");
    assert!(has_exclude, "Expected Exclude filter action item");
    assert!(has_copy, "Expected Copy Value action item");
}

#[test]
fn detail_render_requires_selected_log_and_renders_when_selected() {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let mut session = GuiSession::new(WorkspaceSession::new(
        "detail-test",
        WorkspaceLocation::local("/tmp/detail-test"),
        sample_source_config("echo hi"),
    ));

    assert!(
        render_detail(&session, &theme).is_none(),
        "Detail panel must return None when no log event is selected"
    );

    let event = make_rich_log_event(99);
    session.set_selected_log(Some(event));
    assert!(
        render_detail(&session, &theme).is_some(),
        "Detail panel must render when a log event is selected"
    );

    let _meta = render_meta_field("Level", "ERROR", &theme);
    let _kv = render_kv_field("nullable_field", "null", true, &theme);
    let _tb = render_text_box("line 1\nline 2", &theme);
}

// =========================================================================
// 2. Project Picker: label formatting, deduplication, and search filtering
// =========================================================================

#[test]
fn project_picker_label_format_and_entry_deduplication_and_filtering() {
    assert_eq!(format_project_display_label("", None), "Workspace");
    assert_eq!(format_project_display_label("uwulog", None), "uwulog");
    assert_eq!(
        format_project_display_label("uwulog", Some("prod-ssh")),
        "uwulog (prod-ssh)"
    );

    let ws_open = make_local_workspace("alpha-service", "/work/alpha");
    let ws_recent_dup = Workspace {
        id: ws_open.id,
        ..make_local_workspace("alpha-service", "/work/alpha")
    };
    let ws_recent_beta = make_local_workspace("beta-worker", "/work/beta");
    let ws_recent_gamma = make_local_workspace("gamma-api", "/work/gamma");

    let mut store = WorkspaceStore::default();
    store.add_or_update(ws_recent_dup);
    store.add_or_update(ws_recent_beta.clone());
    store.add_or_update(ws_recent_gamma.clone());

    let open_sessions = vec![ProjectPickerSessionInfo {
        session_index: 0,
        id: ws_open.id,
        name: ws_open.name.clone(),
        server_name: None,
        icon: IconName::Folder,
        target_summary: "/work/alpha".to_string(),
        normalized_dir: "/work/alpha".to_string(),
        is_active: true,
    }];

    // Unfiltered: open session must be deduplicated from recent workspaces
    let (open_all, recent_all) = filter_project_picker_entries(&open_sessions, &store, "");
    assert_eq!(open_all.len(), 1);
    assert_eq!(recent_all.len(), 2);
    assert!(recent_all.iter().all(|w| w.id != ws_open.id));

    // Case-insensitive search query filters both lists cleanly
    let (open_beta, recent_beta) = filter_project_picker_entries(&open_sessions, &store, "BETA");
    assert!(open_beta.is_empty());
    assert_eq!(recent_beta.len(), 1);
    assert_eq!(recent_beta[0].name, "beta-worker");

    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let _el = render_project_picker_popup(&open_sessions, &store, "beta", &theme);
}

// =========================================================================
// 3. DevContainer & Source Switcher: candidate filtering, dimensions & pill
// =========================================================================

#[test]
fn devcontainer_candidate_filtering_and_switcher_dimensions_and_pill() {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let mut docker_opts =
        DockerConnectionOptions::new("proj-web-1", "/workspaces/proj").with_container_id("cid-web");
    docker_opts.local_folder = Some("/home/dev/proj".to_string());
    docker_opts.compose_project = Some("my-compose-proj".to_string());
    docker_opts.compose_service = Some("web".to_string());
    docker_opts.is_devcontainer = true;
    let active = vec![ActiveContainerSessionInfo {
        session_index: 0,
        container_name: "proj-web-1".to_string(),
        short_label: "web".to_string(),
        source_summary: "docker logs".to_string(),
        is_active: true,
    }];
    let containers = vec![
        make_container_info("proj-web-1", Some("my-compose-proj"), None),
        make_container_info("proj-db-1", Some("my-compose-proj"), None),
        make_container_info("proj-redis-1", Some("my-compose-proj"), None),
        make_container_info("other-api-1", Some("other-compose"), None),
    ];

    let candidates = filter_project_candidate_containers(&docker_opts, &active, &containers);
    let names: Vec<&str> = candidates.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["proj-db-1", "proj-redis-1"],
        "Must exclude already-active container and unrelated compose projects"
    );

    // Local folder fallback when compose_project is None
    let folder_opts = DockerConnectionOptions {
        compose_project: None,
        local_folder: Some("/home/dev/solo".to_string()),
        ..docker_opts.clone()
    };
    let folder_containers = vec![
        make_container_info("solo-dev", None, Some("/home/dev/solo")),
        make_container_info("solo-compose", Some("unrelated"), Some("/home/dev/solo")),
        make_container_info("other-dev", None, Some("/home/dev/other")),
    ];
    let folder_matches = filter_project_candidate_containers(&folder_opts, &[], &folder_containers);
    assert_eq!(folder_matches.len(), 1);
    assert_eq!(folder_matches[0].name, "solo-dev");

    // Popup dimensions must be sensible and clamped
    let (w_small, h_small) = compute_switcher_popup_dimensions(1);
    let (w_large, h_large) = compute_switcher_popup_dimensions(50);
    assert!(w_small >= 220.0 && h_small > 0.0);
    assert!(h_large >= h_small && h_large <= 480.0);
    assert!(w_large >= w_small);

    // Probe cache dismissal
    let mut probe_cache = LocalDevContainerProbeCache::default();
    assert!(!probe_cache.is_dismissed("/home/dev/proj"));
    probe_cache.dismiss("/home/dev/proj");
    assert!(probe_cache.is_dismissed("/home/dev/proj"));

    // Switcher pill only appears for Docker sessions
    let theme = core_theme_to_gpui(&presets::nord_dimmed());
    let overlays = OverlayStack::new();
    let local_session = GuiSession::from_workspace(
        &make_local_workspace("local-app", "/tmp/local-app"),
        1_000,
        500,
    );
    assert!(
        render_docker_source_switcher_pill(&local_session, &overlays, &theme).is_none(),
        "Local session must not render Docker source switcher pill"
    );

    let docker_ws = make_docker_workspace("proj", "proj-web-1", Some("my-compose-proj"), None);
    let docker_session = GuiSession::from_workspace(&docker_ws, 1_000, 500);
    assert!(
        render_docker_source_switcher_pill(&docker_session, &overlays, &theme).is_some(),
        "Docker session must render Docker source switcher pill"
    );

    let scan_state = SwitcherContainersState {
        in_flight: false,
        loaded: Some(containers),
        error: None,
    };
    let _popup = render_source_switcher_popup(&docker_session, &active, &scan_state, &theme);
}

// =========================================================================
// 4. Main Menu & Theme Submenu Preview State
// =========================================================================

#[test]
fn main_menu_items_and_theme_submenu_hover_preview_restore() {
    let _guard = THEME_TEST_MUTEX.lock().expect("theme mutex poisoned");

    let items_no_session = build_main_menu_items(false);
    let items_with_session = build_main_menu_items(true);
    assert!(
        items_no_session.iter().any(|i| i.opens_theme_submenu),
        "Main menu must expose Theme submenu trigger"
    );
    assert!(
        items_no_session
            .iter()
            .any(|i| matches!(i.action, Some(AppAction::OpenAboutModal))),
        "Main menu must expose About modal action"
    );
    assert!(
        items_no_session
            .iter()
            .any(|i| matches!(i.action, Some(AppAction::QuitApp))),
        "Main menu must expose QuitApp action"
    );
    assert!(
        items_with_session.len() >= items_no_session.len(),
        "Active session menu should include at least as many actions as empty-session menu"
    );

    // Theme preview state: begin -> hover another -> cancel restores original
    let mut preview = ThemeSubmenuPreviewState::default();
    preview.begin_preview("nord-dimmed", "one-dark");
    preview.begin_preview("one-dark", "tokyo-night");
    assert_eq!(
        preview.original_theme_id.as_deref(),
        Some("nord-dimmed"),
        "Original theme must stay anchored to first pre-hover theme across multiple hovers"
    );
    assert_eq!(preview.hovered_theme_id.as_deref(), Some("tokyo-night"));
    assert_eq!(
        preview.cancel_and_restore_id().as_deref(),
        Some("nord-dimmed"),
        "Canceling submenu without clicking must return original theme ID to restore"
    );
    assert!(preview.original_theme_id.is_none());

    // Committing a clicked theme must NOT restore original on subsequent close
    preview.begin_preview("nord-dimmed", "catppuccin-mocha");
    preview.commit();
    assert_eq!(preview.cancel_and_restore_id(), None);

    // Render smoke test
    assert!(switch_gpui_theme("nord-dimmed").is_some());
    let theme = active_gpui_theme();
    let mut overlays = OverlayStack::new();
    overlays.push(OverlayLayer::MainMenu);
    overlays.push(OverlayLayer::ThemeSubmenu);
    let _menu = render_main_menu_popup(&overlays, true, &theme);
}

// =========================================================================
// 5. Headless GPUI Shell Integration: Stage 4 AppActions & Overlay LIFO
// =========================================================================

#[gpui::test]
fn gpui_shell_stage4_session_lifecycle_and_container_switching(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let ws_a = make_local_workspace("alpha", "/tmp/stage4-alpha");
    let ws_b = make_local_workspace("beta", "/tmp/stage4-beta");
    let ws_c = make_local_workspace("gamma", "/tmp/stage4-gamma");

    // Open workspaces A, B, C
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_a.clone())), cx));
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_b.clone())), cx));
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws_c.clone())), cx));
        assert_eq!(root.sessions().len(), 3);
        assert_eq!(root.active_session_index(), 0);
        assert_eq!(
            root.active_session().map(|s| s.session.name.as_str()),
            Some("gamma")
        );
    });

    // SwitchSession closes ProjectPicker and selects target index
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleProjectPicker, cx));
        assert!(root.overlays().is_open(OverlayLayer::ProjectPicker));
        assert!(root.dispatch_action(AppAction::SwitchSession(2), cx));
        assert_eq!(root.active_session_index(), 2);
        assert!(!root.overlays().is_open(OverlayLayer::ProjectPicker));
    });

    // CycleSession forward/backward wraps around cleanly
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::CycleSession(true), cx));
        assert_eq!(root.active_session_index(), 0);
        assert!(root.dispatch_action(AppAction::CycleSession(false), cx));
        assert_eq!(root.active_session_index(), 2);
    });

    // LoadWorkspace updates the active session's configuration
    let mut updated_ws = ws_a.clone();
    updated_ws.command_str = "tail -f /var/log/app.log".to_string();
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::LoadWorkspace(Box::new(updated_ws.clone())), cx));
        assert_eq!(
            root.active_session()
                .map(|s| s.session.source_config.command_str.as_str()),
            Some("tail -f /var/log/app.log")
        );
    });

    // OpenContainerLogSession adds parallel Docker container sessions and closes SourceSwitcher
    let docker_web = make_docker_workspace("stack", "stack-web", Some("stack-compose"), None);
    let docker_db = make_docker_workspace("stack", "stack-db", Some("stack-compose"), None);
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleSourceSwitcher, cx));
        assert!(root.overlays().is_open(OverlayLayer::SourceSwitcher));
        assert!(root.dispatch_action(
            AppAction::OpenContainerLogSession(Box::new(docker_web.clone())),
            cx
        ));
        assert!(!root.overlays().is_open(OverlayLayer::SourceSwitcher));
        let count_after_web = root.sessions().len();
        assert!(root.dispatch_action(
            AppAction::OpenContainerLogSession(Box::new(docker_db.clone())),
            cx
        ));
        assert_eq!(
            root.sessions().len(),
            count_after_web + 1,
            "Distinct containers in the same project must open as parallel sessions"
        );

        // Re-opening an already open container switches to it instead of duplicating
        assert!(root.dispatch_action(
            AppAction::OpenContainerLogSession(Box::new(docker_web.clone())),
            cx
        ));
        assert_eq!(root.sessions().len(), count_after_web + 1);
    });

    // CloseSession on non-active and active sessions keeps active_session_index valid
    view.update(cx, |root, cx| {
        let before = root.sessions().len();
        assert!(root.dispatch_action(AppAction::CloseSession(0), cx));
        assert_eq!(root.sessions().len(), before - 1);
        assert!(root.active_session_index() < root.sessions().len());
    });

    // OpenSessionInNewWindow & OpenWorkspaceInNewWindow handle gracefully without panic
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleProjectPicker, cx));
        let count_before = root.sessions().len();
        assert!(root.dispatch_action(AppAction::OpenSessionInNewWindow(0), cx));
        assert!(!root.overlays().is_open(OverlayLayer::ProjectPicker));
        assert_eq!(
            root.sessions().len(),
            count_before - 1,
            "Moving an open session to a new window should close it in the current window"
        );
    });
}

#[gpui::test]
fn gpui_shell_stage4_overlay_lifo_and_detail_selection_preservation(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let ws = make_local_workspace("inspector-ws", "/tmp/inspector-ws");
    let event = make_rich_log_event(777);

    // Select a log so Detail inspector is active
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::OpenWorkspace(Box::new(ws)), cx));
        assert!(root.dispatch_action(AppAction::SelectLog(Some(Box::new(event))), cx));
        assert_eq!(
            root.active_session()
                .and_then(|s| s.view.shared.inspector.selected_log.as_ref())
                .map(|e| e.id),
            Some(777)
        );
    });

    // Holdout H4.2 part 1: MainMenu -> ThemeSubmenu LIFO pop via DismissTopLayer
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleMainMenu, cx));
        root.overlays_mut().push(OverlayLayer::ThemeSubmenu);
        assert_eq!(root.overlays().top(), Some(OverlayLayer::ThemeSubmenu));

        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert_eq!(
            root.overlays().top(),
            Some(OverlayLayer::MainMenu),
            "First Escape must close only ThemeSubmenu"
        );

        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert_eq!(
            root.overlays().top(),
            None,
            "Second Escape must close MainMenu"
        );
    });

    // Holdout H4.2 part 2: ProjectPicker Escape preserves selected log in Detail inspector
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleProjectPicker, cx));
        assert!(root.overlays().is_open(OverlayLayer::ProjectPicker));

        assert!(root.dispatch_action(AppAction::DismissTopLayer, cx));
        assert!(!root.overlays().is_open(OverlayLayer::ProjectPicker));
        assert_eq!(
            root.active_session()
                .and_then(|s| s.view.shared.inspector.selected_log.as_ref())
                .map(|e| e.id),
            Some(777),
            "Dismissing ProjectPicker must preserve the currently selected log in Detail Inspector"
        );
    });

    // CloseMainMenu closes both MainMenu and ThemeSubmenu together
    view.update(cx, |root, cx| {
        assert!(root.dispatch_action(AppAction::ToggleMainMenu, cx));
        root.overlays_mut().push(OverlayLayer::ThemeSubmenu);
        assert!(root.dispatch_action(AppAction::CloseMainMenu, cx));
        assert!(!root.overlays().is_open(OverlayLayer::MainMenu));
        assert!(!root.overlays().is_open(OverlayLayer::ThemeSubmenu));
    });
}
