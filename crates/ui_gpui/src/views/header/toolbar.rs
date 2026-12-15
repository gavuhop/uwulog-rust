//! Pure GPUI Header Toolbar & Workspace Environment Status indicator.

use crate::components::ui::{AppButton, ButtonVariant, CountBadge, IconButton};
use crate::theme::GpuiTheme;
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, Window,
};
use std::rc::Rc;
use uwu_core_workspace::{EnvLoadStatus, SourceType};
use uwu_icons::IconName;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::session::GuiSession;

/// Callback invoked when a toolbar button triggers an [`AppAction`].
pub type ToolbarActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;

/// Snapshot of toolbar control states derived from [`GuiSession`].
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarControlState {
    pub is_running: bool,
    pub is_columns_open: bool,
    pub can_start: bool,
    pub env_status: EnvLoadStatus,
}

/// Computes the pure toolbar state from `session` and modal open status.
pub fn build_toolbar_state(session: &GuiSession, is_columns_open: bool) -> ToolbarControlState {
    let can_start = match session.session.source_config.source_type {
        SourceType::Process => !session.session.source_config.command_str.trim().is_empty(),
        SourceType::File => !session.session.source_config.file_path.trim().is_empty(),
    };

    ToolbarControlState {
        is_running: session.session.is_source_running,
        is_columns_open,
        can_start,
        env_status: session.session.env_status.clone(),
    }
}

/// Renders the workspace environment load status badge (`Idle`/`Ready` -> `None`; `Loading`/`Failed` -> styled badge),
/// matching `crates/ui_gui/src/views/header/toolbar.rs` parity.
pub fn render_environment_status(session: &GuiSession, theme: &GpuiTheme) -> Option<AnyElement> {
    render_environment_status_interactive(session, theme, None)
}

/// Renders the interactive workspace environment status badge (clicking `Failed` retries via `AppAction::StartSource`).
/// `Idle` and `Ready` are silent (`None`) to match the egui oracle and preserve `800x500` header budget.
pub fn render_environment_status_interactive(
    session: &GuiSession,
    theme: &GpuiTheme,
    on_action: Option<ToolbarActionCallback>,
) -> Option<AnyElement> {
    match &session.session.env_status {
        EnvLoadStatus::Idle | EnvLoadStatus::Ready { .. } => None,
        EnvLoadStatus::Loading { started_at } => {
            let frames = ['◐', '◓', '◑', '◒'];
            let idx = ((started_at.elapsed().as_millis() / 160) as usize) % frames.len();
            let label = format!("{} Env", frames[idx]);
            Some(
                div()
                    .flex_shrink_0()
                    .max_w(px(58.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(
                        CountBadge::new(label)
                            .status_dot(theme.status.info)
                            .text_color(theme.text.muted)
                            .bg_color(theme.surfaces.surface0)
                            .render(theme),
                    )
                    .into_any_element(),
            )
        }
        EnvLoadStatus::Failed { .. } => {
            let mut retry_btn = AppButton::new("toolbar-env-failed-btn")
                .icon(IconName::AlertTriangle)
                .label("env err")
                .small()
                .variant(ButtonVariant::Danger);
            if let Some(cb) = on_action {
                retry_btn = retry_btn.on_click(move |_, window, cx| {
                    cb(AppAction::StartSource, window, cx);
                });
            }
            Some(
                div()
                    .flex_shrink_0()
                    .max_w(px(72.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(retry_btn.render(theme))
                    .into_any_element(),
            )
        }
    }
}

/// Renders the pure GPUI header toolbar (Columns toggle, Launch settings, Start/Stop/Restart source,
/// Live/Paused latch toggle, and environment status indicator).
pub fn render_toolbar(
    session: &GuiSession,
    is_columns_open: bool,
    theme: &GpuiTheme,
) -> AnyElement {
    render_toolbar_interactive(session, is_columns_open, theme, None)
}

/// Renders the interactive pure GPUI header toolbar wired to `on_action`.
pub fn render_toolbar_interactive(
    session: &GuiSession,
    is_columns_open: bool,
    theme: &GpuiTheme,
    on_action: Option<ToolbarActionCallback>,
) -> AnyElement {
    let state = build_toolbar_state(session, is_columns_open);
    let mut bar = div()
        .id("header-toolbar")
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(3.0));

    if let Some(env_badge) =
        render_environment_status_interactive(session, theme, on_action.clone())
    {
        bar = bar.child(env_badge);
    }

    // 1. Columns Modal Toggle Button
    let col_variant = if state.is_columns_open {
        ButtonVariant::Selected
    } else {
        ButtonVariant::Ghost
    };
    let mut cols_btn = IconButton::new("toolbar-columns-btn", IconName::TableColumns)
        .size(24.0)
        .variant(col_variant)
        .selected(state.is_columns_open)
        .tooltip("Toggle Columns (Alt+C)");
    if let Some(ref cb) = on_action {
        let action = if state.is_columns_open {
            AppAction::CloseColumnsModal
        } else {
            AppAction::OpenColumnsModal
        };
        let cb = Rc::clone(cb);
        cols_btn = cols_btn.on_click(move |_, window, cx| cb(action.clone(), window, cx));
    }
    bar = bar.child(cols_btn.render(theme));

    // 2. Source Launch / Settings Button
    let mut settings_btn = IconButton::new("toolbar-settings-btn", IconName::Settings)
        .size(24.0)
        .variant(ButtonVariant::Ghost)
        .tooltip("Run Command & Source Settings (Alt+R)");
    if let Some(ref cb) = on_action {
        let cb = Rc::clone(cb);
        settings_btn = settings_btn.on_click(move |_, window, cx| {
            cb(AppAction::OpenLaunchModal, window, cx);
        });
    }
    bar = bar.child(settings_btn.render(theme));

    // 3. Single Source Lifecycle Control (Stop when running; Start if never started & empty, else Restart)
    if state.is_running {
        let mut stop_btn = IconButton::new("toolbar-stop-btn", IconName::Stop)
            .size(24.0)
            .variant(ButtonVariant::Danger)
            .tooltip("Stop Source");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            stop_btn = stop_btn.on_click(move |_, window, cx| {
                cb(AppAction::StopSource, window, cx);
            });
        }
        bar = bar.child(stop_btn.render(theme));
    } else if state.can_start
        && !session.has_auto_started_source
        && session.session.engine.total_processed() == 0
    {
        let mut start_btn = IconButton::new("toolbar-start-btn", IconName::Play)
            .size(24.0)
            .variant(ButtonVariant::Success)
            .tooltip("Start Source");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            start_btn = start_btn.on_click(move |_, window, cx| {
                cb(AppAction::StartSource, window, cx);
            });
        }
        bar = bar.child(start_btn.render(theme));
    } else {
        let mut restart_btn = IconButton::new("toolbar-restart-btn", IconName::Restart)
            .size(24.0)
            .variant(ButtonVariant::Ghost)
            .tooltip("Restart Source");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            restart_btn = restart_btn.on_click(move |_, window, cx| {
                cb(AppAction::RestartSource, window, cx);
            });
        }
        bar = bar.child(restart_btn.render(theme));
    }

    // 4. Live / Paused Latch Toggle
    let is_live = session.view.stream(session.view.active_tab).is_auto_scroll;
    let (latch_icon, latch_label, latch_variant, latch_tooltip) = if is_live {
        (
            IconName::Anchor,
            "Live",
            ButtonVariant::Selected,
            "Live Auto-Scroll (click to pause)",
        )
    } else {
        (
            IconName::Pause,
            "Paused",
            ButtonVariant::Outline,
            "Paused (click to jump to Live)",
        )
    };
    let mut latch_btn = AppButton::new("toolbar-latch-btn")
        .icon(latch_icon)
        .label(latch_label)
        .small()
        .variant(latch_variant)
        .tooltip(latch_tooltip);
    if let Some(ref cb) = on_action {
        let cb = Rc::clone(cb);
        latch_btn = latch_btn.on_click(move |_, window, cx| {
            cb(AppAction::ToggleLatch, window, cx);
        });
    }
    bar = bar.child(latch_btn.render(theme));

    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use std::time::Instant;
    use uwu_core_workspace::{SourceConfig, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::theme::presets;

    #[tokio::test]
    async fn environment_status_maps_all_four_variants_accurately() {
        let cfg = SourceConfig {
            source_type: SourceType::File,
            command_str: String::new(),
            file_path: "/var/log/app.log".to_string(),
            working_dir: "/tmp".to_string(),
            capacity: 100,
            display_limit: 50,
        };
        let mut session = GuiSession::new(WorkspaceSession::new(
            "ToolbarTest",
            WorkspaceLocation::local("/tmp"),
            cfg,
        ));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        assert!(build_toolbar_state(&session, false).can_start);
        assert!(render_environment_status(&session, &theme).is_none());

        session.session.env_status = EnvLoadStatus::Loading {
            started_at: Instant::now(),
        };
        assert!(render_environment_status(&session, &theme).is_some());

        session.session.env_status = EnvLoadStatus::Ready {
            source_summary: ".env".to_string(),
            updated_at: Instant::now(),
        };
        assert!(
            render_environment_status(&session, &theme).is_none(),
            "EnvLoadStatus::Ready must remain silent matching ui_gui toolbar parity"
        );

        session.session.env_status = EnvLoadStatus::Failed {
            error: "permission denied".to_string(),
        };
        assert!(render_environment_status(&session, &theme).is_some());
    }
}
