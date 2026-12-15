//! Pure GPUI DevContainer & Source Switcher header popup (Stage 4).

use crate::components::ui::{
    track_element_bounds, AppButton, ButtonVariant, IconButton, PopoverContainer,
};
use crate::theme::{ui_rem, GpuiTheme};
use crate::views::TITLEBAR_HEIGHT;
use gpui::{
    div, px, AnyElement, App, Bounds, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use uwu_core_workspace::{
    DockerConnectionOptions, RemoteConnectionOptions, SourceType, Workspace, WorkspaceLocation,
};
use uwu_driver_transport::docker::DockerContainerInfo;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::{OverlayLayer, OverlayStack};
use uwu_ui_core::session::GuiSession;

const SWITCHER_MIN_WIDTH: f32 = 260.0;
const SWITCHER_MAX_WIDTH: f32 = 380.0;
const SWITCHER_MIN_HEIGHT: f32 = 72.0;
const SWITCHER_MAX_HEIGHT: f32 = 420.0;
const SWITCHER_ROW_HEIGHT: f32 = 28.0;

/// Callback invoked when Source Switcher controls emit an [`AppAction`].
pub type SwitcherActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user dismisses the Source Switcher popup.
pub type SwitcherDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Summary of an already-open container log session belonging to the active Docker project.
#[derive(Debug, Clone)]
pub struct ActiveContainerSessionInfo {
    pub session_index: usize,
    pub container_name: String,
    pub short_label: String,
    pub source_summary: String,
    pub is_active: bool,
}

/// Tracks dismissed local `.devcontainer` probe suggestions by directory path.
#[derive(Default)]
pub struct LocalDevContainerProbeCache {
    dismissed_paths: HashSet<String>,
}

impl LocalDevContainerProbeCache {
    pub fn dismiss(&mut self, dir_key: &str) {
        self.dismissed_paths.insert(dir_key.to_string());
    }

    pub fn is_dismissed(&self, dir_key: &str) -> bool {
        self.dismissed_paths.contains(dir_key)
    }
}

/// Asynchronous Docker container scan state for the Source Switcher popup.
#[derive(Default, Debug, Clone)]
pub struct SwitcherContainersState {
    pub in_flight: bool,
    pub loaded: Option<Vec<DockerContainerInfo>>,
    pub error: Option<String>,
}

impl SwitcherContainersState {
    pub fn reset(&mut self) {
        self.in_flight = false;
        self.loaded = None;
        self.error = None;
    }
}

/// Filters running Docker containers belonging to the same compose project (or local folder
/// when `compose_project` is `None`), deduplicating already-active container names case-insensitively.
pub fn filter_project_candidate_containers<'a>(
    docker_opts: &DockerConnectionOptions,
    active_containers: &[ActiveContainerSessionInfo],
    containers: &'a [DockerContainerInfo],
) -> Vec<&'a DockerContainerInfo> {
    let mut seen_names: HashSet<String> = active_containers
        .iter()
        .map(|ac| ac.container_name.to_ascii_lowercase())
        .collect();

    let project_compose = docker_opts
        .compose_project
        .as_deref()
        .filter(|s| !s.is_empty());
    let project_folder = docker_opts
        .local_folder
        .as_deref()
        .filter(|s| !s.is_empty());

    let mut result = Vec::new();
    for c in containers {
        let lower_name = c.name.to_ascii_lowercase();
        if !seen_names.insert(lower_name) {
            continue;
        }

        let candidate_compose = c.compose_project.as_deref().filter(|s| !s.is_empty());
        let matches_project = if let Some(proj) = project_compose {
            candidate_compose == Some(proj)
        } else if let Some(folder) = project_folder {
            candidate_compose.is_none()
                && c.local_folder
                    .as_deref()
                    .is_some_and(|cf| cf.eq_ignore_ascii_case(folder))
        } else {
            false
        };

        if matches_project {
            result.push(c);
        }
    }
    result
}

/// Computes clamped `(width, height)` dimensions for the Source Switcher popup.
pub fn compute_switcher_popup_dimensions(item_count: usize) -> (f32, f32) {
    let count = item_count.max(1) as f32;
    let width =
        (SWITCHER_MIN_WIDTH + (count - 1.0) * 2.0).clamp(SWITCHER_MIN_WIDTH, SWITCHER_MAX_WIDTH);
    let height =
        (count * SWITCHER_ROW_HEIGHT + 44.0).clamp(SWITCHER_MIN_HEIGHT, SWITCHER_MAX_HEIGHT);
    (width, height)
}

/// Renders the stateless Docker Source Switcher pill button in the header.
/// Returns `None` when `session` is not a Docker workspace.
pub fn render_docker_source_switcher_pill(
    session: &GuiSession,
    overlays: &OverlayStack,
    theme: &GpuiTheme,
) -> Option<AnyElement> {
    render_docker_source_switcher_pill_interactive(
        session,
        overlays.is_open(OverlayLayer::SourceSwitcher),
        theme,
        None,
    )
}

/// Renders the interactive Docker Source Switcher pill button placed after the project button.
/// Returns `None` for non-Docker sessions.
pub fn render_docker_source_switcher_pill_interactive(
    session: &GuiSession,
    is_open: bool,
    theme: &GpuiTheme,
    on_action: Option<SwitcherActionCallback>,
) -> Option<AnyElement> {
    render_docker_source_switcher_pill_with_bounds(session, is_open, theme, on_action, None)
}

/// Renders the interactive Docker Source Switcher pill button with optional bounds tracking.
pub(crate) fn render_docker_source_switcher_pill_with_bounds(
    session: &GuiSession,
    is_open: bool,
    theme: &GpuiTheme,
    on_action: Option<SwitcherActionCallback>,
    bounds_cell: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
) -> Option<AnyElement> {
    let WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(ref docker_opts)) =
        session.session.location
    else {
        return None;
    };

    let label = session
        .session
        .active_docker_short_label()
        .unwrap_or_else(|| {
            docker_opts
                .compose_service
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&docker_opts.container_name)
                .to_string()
        });

    let mut btn = AppButton::new("header-source-switcher-pill")
        .icon(IconName::Docker)
        .label(label)
        .small()
        .variant(if is_open {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Ghost
        });

    if let Some(cb) = on_action {
        btn = btn.on_click(move |_, window, cx| {
            cb(AppAction::ToggleSourceSwitcher, window, cx);
        });
    }

    Some(track_element_bounds(
        div()
            .max_w(px(110.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .child(btn.render(theme))
            .into_any_element(),
        bounds_cell,
    ))
}

fn build_container_log_workspace(
    session_name: &str,
    docker_opts: &DockerConnectionOptions,
    container: &DockerContainerInfo,
) -> Workspace {
    let mut opts = DockerConnectionOptions::new(&container.name, &docker_opts.working_dir)
        .with_container_id(&container.id)
        .with_devcontainer(container.is_devcontainer)
        .with_follow_container_logs(true);

    if let Some(ref folder) = container.local_folder {
        opts = opts.with_local_folder(folder);
    } else if let Some(ref folder) = docker_opts.local_folder {
        opts = opts.with_local_folder(folder);
    }
    if let Some(ref proj) = container.compose_project {
        opts = opts.with_compose_project(proj);
    } else if let Some(ref proj) = docker_opts.compose_project {
        opts = opts.with_compose_project(proj);
    }
    if let Some(ref svc) = container.compose_service {
        opts = opts.with_compose_service(svc);
    }

    Workspace::new(
        session_name,
        WorkspaceLocation::remote(opts),
        SourceType::Process,
    )
}

/// Renders a standalone empty Source Switcher popup when no active session is bound.
pub fn render_source_switcher_empty_popup(
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    on_dismiss: Option<SwitcherDismissCallback>,
) -> AnyElement {
    let (popup_width, popup_max_height) = compute_switcher_popup_dimensions(1);
    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .px(px(4.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(
                    gpui_svg(IconName::Docker)
                        .size(px(13.0))
                        .text_color(theme.text.accent)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .text_size(ui_rem(12.0))
                        .text_color(theme.text.accent)
                        .child("Containers"),
                ),
        )
        .child(
            div()
                .px(px(6.0))
                .py(px(6.0))
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child("No active Docker container session"),
        );

    let mut popover =
        PopoverContainer::new("docker-source-switcher-popup", 140.0, TITLEBAR_HEIGHT + 4.0)
            .width(popup_width)
            .max_height(popup_max_height)
            .backdrop_top(TITLEBAR_HEIGHT);
    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    popover.render(theme, body.into_any_element())
}

/// Renders the stateless Source Switcher popup for tests and snapshots.
pub fn render_source_switcher_popup(
    session: &GuiSession,
    active_containers: &[ActiveContainerSessionInfo],
    scan_state: &SwitcherContainersState,
    theme: &GpuiTheme,
) -> AnyElement {
    render_source_switcher_popup_interactive(
        session,
        active_containers,
        scan_state,
        None,
        theme,
        None,
        None,
    )
}

/// Renders the interactive Source Switcher popup displaying open container sessions,
/// project candidate containers, and async scan/error states.
#[allow(clippy::too_many_arguments)]
pub fn render_source_switcher_popup_interactive(
    session: &GuiSession,
    active_containers: &[ActiveContainerSessionInfo],
    scan_state: &SwitcherContainersState,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    on_action: Option<SwitcherActionCallback>,
    on_dismiss: Option<SwitcherDismissCallback>,
) -> AnyElement {
    render_source_switcher_popup_with_bounds(
        session,
        active_containers,
        scan_state,
        None,
        viewport_size,
        theme,
        on_action,
        on_dismiss,
    )
}

/// Renders the interactive Source Switcher popup anchored to `anchor_bounds` when available.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_source_switcher_popup_with_bounds(
    session: &GuiSession,
    active_containers: &[ActiveContainerSessionInfo],
    scan_state: &SwitcherContainersState,
    anchor_bounds: Option<Bounds<Pixels>>,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    on_action: Option<SwitcherActionCallback>,
    on_dismiss: Option<SwitcherDismissCallback>,
) -> AnyElement {
    let docker_opts = match &session.session.location {
        WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(opts)) => Some(opts),
        _ => None,
    };

    let mut seen_active = HashSet::new();
    let deduped_active: Vec<&ActiveContainerSessionInfo> = active_containers
        .iter()
        .filter(|c| seen_active.insert(c.container_name.to_ascii_lowercase()))
        .collect();

    let candidates: Vec<&DockerContainerInfo> = match (docker_opts, scan_state.loaded.as_deref()) {
        (Some(opts), Some(containers)) => {
            filter_project_candidate_containers(opts, active_containers, containers)
        }
        _ => Vec::new(),
    };

    let total_items = deduped_active.len() + candidates.len();
    let (popup_width, popup_max_height) = compute_switcher_popup_dimensions(total_items);

    let mut body = div().w_full().flex().flex_col().gap(px(6.0));

    body = body.child(
        div()
            .w_full()
            .px(px(4.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        gpui_svg(IconName::Docker)
                            .size(px(13.0))
                            .text_color(theme.text.accent)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .text_size(ui_rem(12.0))
                            .text_color(theme.text.accent)
                            .child("Containers"),
                    ),
            ),
    );

    if let Some(ref err_msg) = scan_state.error {
        body = body.child(
            div()
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(4.0))
                .bg(theme.status.error_bg)
                .border_1()
                .border_color(theme.status.error)
                .text_size(ui_rem(12.0))
                .text_color(theme.status.error)
                .child(err_msg.clone()),
        );
    }

    if scan_state.in_flight && deduped_active.is_empty() {
        body = body.child(
            div()
                .px(px(6.0))
                .py(px(6.0))
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child("Scanning containers..."),
        );
    } else {
        let mut list = div()
            .id("source-switcher-containers-scroll")
            .w_full()
            .max_h(px((popup_max_height - 48.0).max(80.0)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0));

        if !deduped_active.is_empty() {
            list = list.child(
                div()
                    .px(px(4.0))
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.muted)
                    .child("This Window"),
            );
            for c in &deduped_active {
                let hover_bg = theme.log.row_hover;
                let mut close_btn = IconButton::new(
                    format!("switcher-close-session-{}", c.session_index),
                    IconName::Close,
                )
                .size(20.0)
                .variant(ButtonVariant::Ghost);
                if let Some(ref cb) = on_action {
                    let cb = Rc::clone(cb);
                    let idx = c.session_index;
                    close_btn = close_btn.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(AppAction::CloseSession(idx), window, cx);
                    });
                }

                let mut left = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(ui_rem(12.0))
                            .text_color(if c.is_active {
                                theme.text.accent
                            } else {
                                theme.text.primary
                            })
                            .child(c.short_label.clone()),
                    );
                if c.is_active {
                    left = left.child(
                        gpui_svg(IconName::Check)
                            .size(px(12.0))
                            .text_color(theme.text.accent)
                            .flex_shrink_0(),
                    );
                }

                let close_wrap = div()
                    .id(SharedString::from(format!(
                        "switcher-close-wrap-{}",
                        c.session_index
                    )))
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(close_btn.render(theme));

                let mut row = div()
                    .id(SharedString::from(format!(
                        "switcher-active-{}",
                        c.session_index
                    )))
                    .w_full()
                    .h(px(SWITCHER_ROW_HEIGHT))
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .child(left)
                    .child(close_wrap);

                if let Some(ref cb) = on_action {
                    let cb = Rc::clone(cb);
                    let idx = c.session_index;
                    row = row.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cb(AppAction::SwitchSession(idx), window, cx);
                        cb(AppAction::CloseSourceSwitcher, window, cx);
                    });
                }
                list = list.child(row);
            }
        }

        if let Some(opts) = docker_opts {
            if !candidates.is_empty() {
                if !deduped_active.is_empty() {
                    list = list.child(
                        div()
                            .w_full()
                            .h(px(1.0))
                            .my(px(2.0))
                            .bg(theme.borders.border_subtle),
                    );
                }
                list = list.child(
                    div()
                        .px(px(4.0))
                        .text_size(ui_rem(12.0))
                        .text_color(theme.text.muted)
                        .child("Available Containers"),
                );

                for (idx, c) in candidates.iter().enumerate() {
                    let hover_bg = theme.log.row_hover;
                    let mut row = div()
                        .id(SharedString::from(format!("switcher-candidate-{idx}")))
                        .w_full()
                        .h(px(SWITCHER_ROW_HEIGHT))
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(ui_rem(12.0))
                                .text_color(theme.text.primary)
                                .child(c.short_label().to_string()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(ui_rem(12.0))
                                .text_color(theme.text.muted)
                                .child(c.status.clone()),
                        );

                    if let Some(ref cb) = on_action {
                        let cb = Rc::clone(cb);
                        let ws = build_container_log_workspace(&session.session.name, opts, c);
                        row = row.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            cb(
                                AppAction::OpenContainerLogSession(Box::new(ws.clone())),
                                window,
                                cx,
                            );
                        });
                    }
                    list = list.child(row);
                }
            }
        }

        if deduped_active.is_empty() && candidates.is_empty() && scan_state.error.is_none() {
            list = list.child(
                div()
                    .px(px(6.0))
                    .py(px(6.0))
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.muted)
                    .child("No other project containers found"),
            );
        }

        if scan_state.in_flight {
            list = list.child(
                div()
                    .px(px(6.0))
                    .py(px(3.0))
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.muted)
                    .child("Scanning running containers..."),
            );
        }

        body = body.child(list);
    }

    let mut popover =
        PopoverContainer::new("docker-source-switcher-popup", 140.0, TITLEBAR_HEIGHT + 4.0)
            .anchor_bounds(anchor_bounds)
            .width(popup_width)
            .max_height(popup_max_height)
            .backdrop_top(TITLEBAR_HEIGHT);
    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    popover.render(theme, body.into_any_element())
}
