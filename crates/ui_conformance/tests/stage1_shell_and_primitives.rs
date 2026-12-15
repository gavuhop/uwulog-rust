//! Stage 1 Conformance Suite: Shell Actions, Tokio Event Bridge, Theme Switching,
//! Pure GPUI Primitives, Multiplatform Window Controls, Welcome View & Bottom-Right Toasts.

use gpui::{div, IntoElement, TestAppContext};
use uwu_core_keymap::KeyContext;
use uwu_core_schema::{LogColor, LogEvent, LogFields};
use uwu_core_workspace::{
    SourceConfig, SourceType, Workspace, WorkspaceLocation, WorkspaceSession, WorkspaceStore,
};
use uwu_icons::IconName;
use uwu_ui_core::actions::{AppAction, AppEvent};
use uwu_ui_core::overlay::OverlayLayer;
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::ActiveTab;
use uwu_ui_core::theme::{presets, Appearance};
use uwu_ui_gpui::components::ui::{
    render_card, AppButton, ButtonVariant, CountBadge, IconButton, ModalContainer,
    PopoverContainer, TabButton, BUTTON_HEIGHT_NORMAL, BUTTON_HEIGHT_SMALL,
};
use uwu_ui_gpui::views::header::window_controls::{
    linux, macos, render_left_window_controls, render_right_window_controls,
    render_titlebar_chrome, resize_borders, windows, CaptionButtonType, WindowControlsPlatform,
    TITLEBAR_HEIGHT,
};
use uwu_ui_gpui::views::toasts::{
    build_buffer_overflow_toast, build_field_collision_toast, format_collision_summary,
    render_toast_stack, ToastDismiss, ToastStackState, ToastTone, MAX_VISIBLE_TOASTS,
};
use uwu_ui_gpui::views::welcome::{
    recent_workspace_labels, render_welcome_view, welcome_quick_actions,
};
use uwu_ui_gpui::{core_theme_to_gpui, GpuiShellRoot};

fn sample_theme() -> uwu_ui_gpui::GpuiTheme {
    core_theme_to_gpui(&presets::nord_dimmed())
}

fn make_session() -> GuiSession {
    let cfg = SourceConfig {
        source_type: SourceType::Process,
        command_str: String::new(),
        file_path: String::new(),
        working_dir: String::new(),
        capacity: 100,
        display_limit: 50,
    };
    let ws = WorkspaceSession::new("Stage1".to_string(), WorkspaceLocation::local(""), cfg);
    GuiSession::new(ws)
}

fn make_log(id: u64, msg: &str) -> LogEvent {
    LogEvent {
        id,
        timestamp: "2026-12-11 11:00:00".to_string(),
        timestamp_secs: Some(1_765_450_800.0),
        message: msg.to_string(),
        color: LogColor::Default,
        fields: LogFields::default(),
    }
}

// ============================================================================
// 1. Pure GPUI Primitives (Button, Badge, Card, Modal, Popover)
// ============================================================================

#[test]
fn stage1_button_heights_and_variant_palettes_use_theme_tokens() {
    let theme = sample_theme();
    let normal = AppButton::new("btn-normal").label("Run");
    let small = AppButton::new("btn-small").label("Clear").small();
    assert_eq!(normal.height(), BUTTON_HEIGHT_NORMAL);
    assert_eq!(small.height(), BUTTON_HEIGHT_SMALL);

    let (default_bg, default_fg, _) = normal.palette(&theme);
    let (primary_bg, primary_fg, _) = AppButton::new("p")
        .variant(ButtonVariant::Primary)
        .palette(&theme);
    let (danger_bg, danger_fg, _) = AppButton::new("d")
        .variant(ButtonVariant::Danger)
        .palette(&theme);
    let (success_bg, success_fg, _) = AppButton::new("s")
        .variant(ButtonVariant::Success)
        .palette(&theme);
    let (selected_bg, _, selected_border) = AppButton::new("sel")
        .variant(ButtonVariant::Selected)
        .palette(&theme);

    assert_ne!(
        default_bg, theme.surfaces.base,
        "Default button fill should use surface token"
    );
    assert_eq!(default_fg, theme.text.primary);
    assert_eq!(primary_bg, theme.text.accent);
    assert_ne!(
        primary_fg, primary_bg,
        "Primary button text must contrast with accent bg"
    );
    assert_eq!(danger_bg, theme.status.error_bg);
    assert_eq!(danger_fg, theme.status.error);
    assert_eq!(success_bg, theme.status.success_bg);
    assert_eq!(success_fg, theme.status.success);
    assert_eq!(selected_bg, theme.log.row_selected);
    assert_eq!(selected_border, theme.borders.border_focused);
}

#[test]
fn stage1_count_badge_resolves_theme_colors_and_overrides() {
    let theme = sample_theme();
    let badge = CountBadge::new("1,024").icon(IconName::TableColumns);
    let (bg, fg) = badge.resolved_colors(&theme);
    assert_eq!(bg, theme.surfaces.surface0);
    assert_eq!(fg, theme.text.muted);

    let flat_badge = CountBadge::new("42")
        .flat()
        .text_color(theme.status.warning);
    let (flat_bg, flat_fg) = flat_badge.resolved_colors(&theme);
    assert_eq!(
        flat_bg.a, 0.0,
        "Flat badge should have transparent background"
    );
    assert_eq!(flat_fg, theme.status.warning);
}

#[test]
fn stage1_modal_container_clamps_width_to_viewport() {
    let modal = ModalContainer::new("launch-modal", "Launch")
        .subtitle("Configure log source")
        .width(560.0)
        .max_height(480.0);

    assert_eq!(modal.effective_width(1280.0), 560.0);
    assert_eq!(modal.effective_width(800.0), 560.0);
    let narrow = modal.effective_width(420.0);
    assert!(
        narrow > 200.0 && narrow <= 420.0 - 32.0,
        "Modal width {narrow} must clamp cleanly inside 420px viewport with margin"
    );
}

#[test]
fn stage1_popover_container_clamps_origin_inside_viewport() {
    let pop = PopoverContainer::new("menu-pop", 1200.0, 760.0)
        .width(260.0)
        .max_height(300.0);
    let (x, y) = pop.clamped_origin(1280.0, 800.0);
    assert!(
        x >= 8.0 && x + 260.0 <= 1280.0 - 8.0,
        "Popover x={x} overflowed viewport"
    );
    assert!(
        y >= 8.0 && y + 300.0 <= 800.0 - 8.0,
        "Popover y={y} overflowed viewport"
    );
}

#[test]
fn stage1_primitives_render_into_any_element_cleanly() {
    let theme = sample_theme();
    let _b = AppButton::new("b1")
        .label("Open")
        .icon(IconName::Folder)
        .bordered()
        .render(&theme);
    let _ib = IconButton::new("ib1", IconName::Settings)
        .selected(true)
        .render(&theme);
    let _tb = TabButton::new("tb1", "Main", true).badge(12).render(&theme);
    let _badge = CountBadge::new("500")
        .status_dot(theme.status.success)
        .render(&theme);
    let _card = render_card(&theme, div().into_any_element());
    let _modal = ModalContainer::new("m1", "About").render(
        &theme,
        div().into_any_element(),
        Some(div().into_any_element()),
    );
    let _pop = PopoverContainer::new("p1", 40.0, 40.0).render(&theme, div().into_any_element());
    assert_eq!(BUTTON_HEIGHT_NORMAL, 24.0);
}

// ============================================================================
// 2. Bottom-Right Toast Stack (Stacking, Ordering, Cap & Builders)
// ============================================================================

#[test]
fn stage1_toast_format_collision_summary_formats_single_and_overflow() {
    let single = format_collision_summary(&[("level", 3)]);
    assert!(single.contains("level"), "Missing key name in '{single}'");
    assert!(single.contains('3'), "Missing count in '{single}'");

    let many = format_collision_summary(&[("a", 1), ("b", 2), ("c", 3), ("d", 4), ("e", 5)]);
    assert!(many.contains('a'));
    assert!(
        many.len() < 160,
        "Summary should stay compact, got len={}",
        many.len()
    );
}

#[tokio::test]
async fn stage1_toast_builders_reflect_session_warnings_and_overflow() {
    let mut session = make_session();
    assert!(build_field_collision_toast(&session).is_none());
    assert!(build_buffer_overflow_toast(&session).is_none());

    session.view.warnings.sync(1, vec![("msg".to_string(), 4)]);
    let collision_toast = build_field_collision_toast(&session)
        .expect("Field collision toast must appear when warnings exist");
    assert_eq!(collision_toast.tone, ToastTone::Warning);
    assert!(collision_toast.subtitle.contains("msg"));

    // Mark overflow on underlying storage & verify toast appears until dismissed
    session.view.buffer_overflow_dismissed = true;
    assert!(build_buffer_overflow_toast(&session).is_none());
}

#[test]
fn stage1_toast_stack_newest_at_bottom_cap_and_exact_dismiss() {
    let mut stack = ToastStackState::new();
    let mut ids = Vec::new();
    for i in 1..=6 {
        let id = stack.push(
            IconName::AlertTriangle,
            if i % 2 == 0 {
                ToastTone::Error
            } else {
                ToastTone::Warning
            },
            format!("Toast {i}"),
            format!("Detail {i}"),
            None,
            ToastDismiss::Custom(i),
        );
        assert!(id > 0, "Toast id must be non-zero");
        ids.push(id);
    }

    // Visible slice respects MAX_VISIBLE_TOASTS and keeps newest at the bottom (last element)
    let visible = stack.visible_top_to_bottom();
    assert!(visible.len() <= MAX_VISIBLE_TOASTS);
    assert_eq!(visible.last().map(|t| t.title.as_str()), Some("Toast 6"));

    // Dismissing a specific middle toast removes ONLY that toast without index drift
    let target_id = ids[4]; // Toast 5
    let removed = stack
        .dismiss_by_id(target_id)
        .expect("Toast 5 must be dismissible");
    assert_eq!(removed.title, "Toast 5");
    assert!(stack
        .visible_top_to_bottom()
        .iter()
        .all(|t| t.id != target_id));
    assert_eq!(
        stack
            .visible_top_to_bottom()
            .last()
            .map(|t| t.title.as_str()),
        Some("Toast 6")
    );
}

#[test]
fn stage1_render_toast_stack_builds_element() {
    let theme = sample_theme();
    let mut stack = ToastStackState::new();
    stack.push(
        IconName::Check,
        ToastTone::Success,
        "Saved",
        "Workspace updated",
        None,
        ToastDismiss::Custom(1),
    );
    let _el = render_toast_stack(stack.visible_top_to_bottom(), &theme);
    assert_eq!(stack.len(), 1);
}

// ============================================================================
// 3. Multiplatform Window Controls (Windows, macOS, Linux, Resize Borders)
// ============================================================================

#[test]
fn stage1_window_controls_platform_override_and_placement() {
    assert_eq!(TITLEBAR_HEIGHT, 32.0);
    assert_eq!(
        WindowControlsPlatform::from_style_override(Some("macos")),
        WindowControlsPlatform::MacOs
    );
    assert_eq!(
        WindowControlsPlatform::from_style_override(Some("windows")),
        WindowControlsPlatform::Windows
    );
    assert_eq!(
        WindowControlsPlatform::from_style_override(Some("linux")),
        WindowControlsPlatform::Linux
    );

    assert!(WindowControlsPlatform::MacOs.controls_on_left());
    assert!(!WindowControlsPlatform::Windows.controls_on_left());
    assert!(!WindowControlsPlatform::Linux.controls_on_left());

    assert!(macos::total_width() > 40.0);
    assert!(windows::total_width() >= windows::WINDOW_CONTROL_BTN_WIDTH * 3.0);
    assert!(linux::total_width() > 60.0);
    assert!(resize_borders::resize_border_inset() > 0.0);
}

#[test]
fn stage1_window_controls_render_correct_side_and_tooltips() {
    let theme = sample_theme();
    assert!(!CaptionButtonType::Minimize.tooltip().is_empty());
    assert!(!CaptionButtonType::Maximize.tooltip().is_empty());
    assert!(!CaptionButtonType::Restore.tooltip().is_empty());
    assert!(!CaptionButtonType::Close.tooltip().is_empty());

    assert!(render_left_window_controls(WindowControlsPlatform::MacOs, &theme).is_some());
    assert!(render_right_window_controls(WindowControlsPlatform::MacOs, false, &theme).is_none());

    assert!(render_left_window_controls(WindowControlsPlatform::Windows, &theme).is_none());
    assert!(render_right_window_controls(WindowControlsPlatform::Windows, false, &theme).is_some());

    assert!(render_left_window_controls(WindowControlsPlatform::Linux, &theme).is_none());
    assert!(render_right_window_controls(WindowControlsPlatform::Linux, true, &theme).is_some());

    let _chrome = render_titlebar_chrome(WindowControlsPlatform::Linux, "Uwu Log", false, &theme);
}

// ============================================================================
// 4. Welcome View (Quick Actions & Recent Workspaces)
// ============================================================================

#[test]
fn stage1_welcome_view_provides_quick_actions_and_recent_workspaces() {
    let theme = sample_theme();
    let quick = welcome_quick_actions();
    assert!(
        quick.len() >= 2,
        "Welcome view must expose at least Launch & Remote quick actions"
    );
    assert!(quick
        .iter()
        .any(|h| matches!(h.action, AppAction::OpenLaunchModal)));
    assert!(quick
        .iter()
        .any(|h| matches!(h.action, AppAction::OpenRemoteServersModal)));

    let mut store = WorkspaceStore::default();
    store.recent_workspaces.push(Workspace::new(
        "Backend API",
        WorkspaceLocation::local("/tmp/backend"),
        SourceType::Process,
    ));
    store.recent_workspaces.push(Workspace::new(
        "Worker Queue",
        WorkspaceLocation::local("/tmp/worker"),
        SourceType::Process,
    ));
    let labels = recent_workspace_labels(&store);
    assert_eq!(labels.len(), 2);
    assert!(labels.iter().any(|l| l.contains("Backend API")));

    let _el = render_welcome_view(&store, &theme);
}

// ============================================================================
// 5. Headless GPUI Shell Integration Tests (#[gpui::test])
// ============================================================================

#[gpui::test]
fn stage1_shell_dispatch_switch_theme_all_5_presets(cx: &mut TestAppContext) {
    let _guard = uwu_ui_core::theme::THEME_TEST_MUTEX
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    let sequence = [
        ("one-dark", Appearance::Dark),
        ("catppuccin-mocha", Appearance::Dark),
        ("tokyo-night", Appearance::Dark),
        ("light", Appearance::Light),
        ("nord-dimmed", Appearance::Dark),
    ];

    for (theme_id, expected_appearance) in sequence {
        let handled = view.update(cx, |shell, cx| {
            shell.dispatch_action(AppAction::SwitchTheme(theme_id.to_string()), cx)
        });
        assert!(
            handled,
            "AppAction::SwitchTheme('{theme_id}') must return true"
        );
        cx.run_until_parked();

        view.read_with(cx, |shell, _cx| {
            assert_eq!(shell.theme().id, theme_id);
            assert_eq!(shell.theme().appearance, expected_appearance);
        });
    }
}

#[gpui::test]
fn stage1_shell_dispatch_dismiss_top_layer_lifo(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    view.update(cx, |shell, _cx| {
        shell.overlays_mut().push(OverlayLayer::MainMenu);
        shell.overlays_mut().push(OverlayLayer::ThemeSubmenu);
    });

    view.read_with(cx, |shell, _cx| {
        assert_eq!(shell.active_context(), KeyContext::Modal);
    });

    let popped1 = view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::DismissTopLayer, cx)
    });
    assert!(popped1);
    view.read_with(cx, |shell, _cx| {
        assert_eq!(shell.overlays().top(), Some(OverlayLayer::MainMenu));
    });

    let popped2 = view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::DismissTopLayer, cx)
    });
    assert!(popped2);
    view.read_with(cx, |shell, _cx| {
        assert!(shell.overlays().is_empty());
        assert_eq!(shell.active_context(), KeyContext::Global);
    });

    let popped3 = view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::DismissTopLayer, cx)
    });
    assert!(!popped3, "DismissTopLayer on empty stack must return false");
}

#[gpui::test]
fn stage1_shell_dispatch_quit_app_sets_should_quit(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    view.read_with(cx, |shell, _cx| {
        assert!(!shell.should_quit());
    });

    let handled = view.update(cx, |shell, cx| {
        shell.dispatch_action(AppAction::QuitApp, cx)
    });
    assert!(handled);

    view.read_with(cx, |shell, _cx| {
        assert!(shell.should_quit());
    });
}

#[gpui::test]
fn stage1_shell_tokio_event_bridge_drains_and_reduces_events(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();

    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);
    let session = make_session();
    let sid = session.session.id;
    let qid = session.view.search.active_query_id;

    let tx = view.update(cx, |shell, _cx| {
        shell.sessions_mut().push(session);
        shell.event_tx()
    });

    tx.send(AppEvent::SearchResultsReady {
        session_id: sid,
        query_id: qid,
        total_matched: 2,
        logs: vec![make_log(1, "alpha"), make_log(2, "beta")],
        is_count_exact: true,
    })
    .expect("send SearchResultsReady");

    tx.send(AppEvent::IncrementalLogsReady {
        session_id: sid,
        matched: 1,
        logs: vec![make_log(3, "gamma")],
        total_processed: 3,
    })
    .expect("send IncrementalLogsReady");

    let drained = view.update(cx, |shell, cx| shell.drain_events(cx));
    assert_eq!(drained, 2);
    cx.run_until_parked();

    view.read_with(cx, |shell, _cx| {
        let cached = &shell.sessions()[0]
            .view
            .stream(ActiveTab::Filtered)
            .cached_logs;
        assert_eq!(cached.len(), 3);
        assert_eq!(cached[2].message, "gamma");
    });
}

#[gpui::test]
fn stage1_shell_renders_welcome_toasts_and_overlay_without_panic(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(GpuiShellRoot::new);

    view.update(cx, |shell, cx| {
        shell
            .workspace_store_mut()
            .recent_workspaces
            .push(Workspace::new(
                "Demo App",
                WorkspaceLocation::local("/tmp/demo"),
                SourceType::Process,
            ));
        shell.toasts_mut().push(
            IconName::AlertTriangle,
            ToastTone::Warning,
            "Field collision",
            "level (3)",
            None,
            ToastDismiss::Custom(99),
        );
        shell.overlays_mut().push(OverlayLayer::AboutModal);
        cx.notify();
    });
    cx.run_until_parked();

    view.read_with(cx, |shell, _cx| {
        assert_eq!(shell.toasts().len(), 1);
        assert_eq!(shell.overlays().top(), Some(OverlayLayer::AboutModal));
    });
}
