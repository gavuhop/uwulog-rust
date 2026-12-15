//! Pure GPUI Zed-style Project Picker popup (Stage 4).

use crate::components::ui::{
    AppButton, ButtonVariant, IconButton, PopoverContainer, TextInput, TextInputEntity,
    TextInputPaintHandler, TextInputState, BUTTON_HEIGHT_NORMAL,
};
use crate::theme::{GpuiTheme, StyledTypography};
use crate::views::TITLEBAR_HEIGHT;
use gpui::{
    div, px, AnyElement, App, Bounds, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::collections::HashSet;
use std::rc::Rc;
use uwu_core_workspace::{
    extract_project_name, normalize_workdir, RemoteConnectionOptions, ServerConnection, SourceType,
    Workspace, WorkspaceLocation, WorkspaceStore,
};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;

const PICKER_WIDTH: f32 = 320.0;
const PICKER_MAX_HEIGHT: f32 = 420.0;

/// Callback invoked when Project Picker emits an [`AppAction`].
pub type ProjectPickerActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user dismisses the Project Picker popup.
pub type ProjectPickerDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_project_picker_popup_interactive`].
#[derive(Default)]
pub struct ProjectPickerCallbacks {
    pub on_action: Option<ProjectPickerActionCallback>,
    pub on_dismiss: Option<ProjectPickerDismissCallback>,
    pub on_search_paint: Option<TextInputPaintHandler>,
    pub search_input_entity: Option<gpui::Entity<TextInputEntity>>,
    pub anchor_bounds: Option<Bounds<Pixels>>,
}

/// Summary descriptor of an open session displayed in the "This Window" section.
#[derive(Debug, Clone)]
pub struct ProjectPickerSessionInfo {
    pub session_index: usize,
    pub id: uuid::Uuid,
    pub name: String,
    pub server_name: Option<String>,
    pub icon: IconName,
    pub target_summary: String,
    pub normalized_dir: String,
    pub is_active: bool,
}

impl ProjectPickerSessionInfo {
    pub fn display_label(&self) -> String {
        format_project_display_label(&self.name, self.server_name.as_deref())
    }
}

/// Formats a project label with an optional remote server suffix (`"{name} ({server})"`),
/// falling back to `"Workspace"` when `name` is empty.
pub fn format_project_display_label(name: &str, server_name: Option<&str>) -> String {
    let base_name = if name.trim().is_empty() {
        "Workspace"
    } else {
        name
    };
    if let Some(server) = server_name {
        if !server.is_empty() {
            return format!("{base_name} ({server})");
        }
    }
    base_name.to_string()
}

fn create_server_workspace(server: &ServerConnection, target_dir: &str) -> Workspace {
    let trimmed = target_dir.trim();
    let clean_dir = if trimmed.is_empty() {
        "/".to_string()
    } else {
        let stripped = trimmed.trim_end_matches(['/', '\\']);
        if stripped.is_empty() {
            "/".to_string()
        } else {
            stripped.to_string()
        }
    };
    let project_name = if clean_dir == "/" {
        server.display_name().to_string()
    } else {
        extract_project_name(&clean_dir)
    };
    let location = server.to_options(clean_dir);
    Workspace::new(
        project_name,
        WorkspaceLocation::remote(location),
        SourceType::Process,
    )
}

/// Filters open sessions and recent workspaces case-insensitively by name, target summary,
/// or server name, deduplicating open sessions from the recent list by `id` or normalized dir.
pub fn filter_project_picker_entries(
    sessions: &[ProjectPickerSessionInfo],
    store: &WorkspaceStore,
    query: &str,
) -> (Vec<ProjectPickerSessionInfo>, Vec<Workspace>) {
    let search_filter = query.trim().to_lowercase();

    let filtered_open: Vec<ProjectPickerSessionInfo> = sessions
        .iter()
        .filter(|s| {
            if search_filter.is_empty() {
                return true;
            }
            let label = s.display_label().to_lowercase();
            let summary = s.target_summary.to_lowercase();
            let dir = s.normalized_dir.to_lowercase();
            label.contains(&search_filter)
                || summary.contains(&search_filter)
                || dir.contains(&search_filter)
        })
        .cloned()
        .collect();

    let open_ids: HashSet<uuid::Uuid> = sessions.iter().map(|s| s.id).collect();
    let open_dirs: HashSet<String> = sessions
        .iter()
        .filter(|s| !s.normalized_dir.is_empty())
        .map(|s| s.normalized_dir.clone())
        .collect();

    let mut all_recent = store.recent_workspaces.clone();
    for conn in store.all_remote_connections() {
        let server_name = conn.display_name();
        for proj in conn.projects() {
            let clean = normalize_workdir(&proj.path);
            let exists = all_recent.iter().any(|ws| {
                ws.location.as_remote().is_some_and(|remote| {
                    remote.display_name().eq_ignore_ascii_case(server_name)
                        && ws.location.normalized_dir() == clean
                })
            });
            if !exists {
                all_recent.push(create_server_workspace(&conn, &proj.path));
            }
        }
    }

    let mut filtered_recent: Vec<Workspace> = Vec::new();
    for ws in all_recent {
        if matches!(
            &ws.location,
            WorkspaceLocation::Remote(RemoteConnectionOptions::Docker(d))
                if d.follow_container_logs
        ) {
            continue;
        }
        if open_ids.contains(&ws.id) {
            continue;
        }
        let ws_dir = ws.location.normalized_dir();
        if !ws_dir.is_empty() && open_dirs.contains(&ws_dir) {
            continue;
        }
        if filtered_recent
            .iter()
            .any(|existing| existing.location.is_same_docker_project(&ws.location))
        {
            continue;
        }

        let matches_search = if search_filter.is_empty() {
            true
        } else {
            let name = ws.name.to_lowercase();
            let remote_info = ws.server_name().unwrap_or("").to_lowercase();
            let dir = ws.location.working_dir().to_lowercase();
            let summary = ws.target_summary().to_lowercase();
            name.contains(&search_filter)
                || remote_info.contains(&search_filter)
                || dir.contains(&search_filter)
                || summary.contains(&search_filter)
        };
        if matches_search {
            filtered_recent.push(ws);
        }
    }

    (filtered_open, filtered_recent)
}

#[allow(clippy::too_many_arguments)]
fn render_picker_row(
    id: impl Into<String>,
    icon: IconName,
    label: &str,
    subtitle: &str,
    is_active: bool,
    is_selected: bool,
    theme: &GpuiTheme,
    on_select: Option<AppAction>,
    on_new_window: Option<AppAction>,
    on_close: Option<AppAction>,
    on_action: Option<&ProjectPickerActionCallback>,
) -> AnyElement {
    let row_id = id.into();
    let hover_bg = theme.log.row_hover;
    let base_bg = if is_selected {
        theme.surfaces.surface0
    } else {
        gpui::transparent_black()
    };

    let mut label_col = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_ui()
                .text_color(theme.text.primary)
                .child(label.to_string()),
        );
    if !subtitle.is_empty() {
        label_col = label_col.child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_buffer()
                .text_ui_sm()
                .text_color(theme.text.muted)
                .child(subtitle.to_string()),
        );
    }

    let mut left_info = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            gpui_svg(icon)
                .size(px(14.0))
                .text_color(if is_active {
                    theme.text.accent
                } else {
                    theme.text.muted
                })
                .flex_shrink_0(),
        )
        .child(label_col);

    if is_active {
        left_info = left_info.child(
            gpui_svg(IconName::Check)
                .size(px(12.0))
                .text_color(theme.text.accent)
                .flex_shrink_0(),
        );
    }

    let mut trailing = div()
        .id(SharedString::from(format!("{row_id}-trailing")))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        });
    if let Some(new_win_action) = on_new_window {
        let mut btn = IconButton::new(format!("{row_id}-new-win"), IconName::ThisWindow)
            .size(20.0)
            .variant(ButtonVariant::Ghost);
        if let Some(cb) = on_action {
            let cb = Rc::clone(cb);
            btn = btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(new_win_action.clone(), window, cx);
            });
        }
        trailing = trailing.child(btn.render(theme));
    }

    if let Some(close_action) = on_close {
        let mut btn = IconButton::new(format!("{row_id}-close"), IconName::Close)
            .size(20.0)
            .variant(ButtonVariant::Ghost);
        if let Some(cb) = on_action {
            let cb = Rc::clone(cb);
            btn = btn.on_click(move |_, window, cx| {
                cx.stop_propagation();
                cb(close_action.clone(), window, cx);
            });
        }
        trailing = trailing.child(btn.render(theme));
    }

    let mut row = div()
        .id(SharedString::from(row_id))
        .w_full()
        .min_h(px(BUTTON_HEIGHT_NORMAL + 4.0))
        .px(px(6.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .bg(base_bg)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(left_info)
        .child(trailing);

    if let (Some(sel_action), Some(cb)) = (on_select, on_action) {
        let cb = Rc::clone(cb);
        row = row.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(sel_action.clone(), window, cx);
        });
    }

    row.into_any_element()
}

/// Renders the stateless Project Picker popup for tests and snapshots.
pub fn render_project_picker_popup(
    sessions: &[ProjectPickerSessionInfo],
    store: &WorkspaceStore,
    query: &str,
    theme: &GpuiTheme,
) -> AnyElement {
    let input_state = TextInputState::new(query);
    render_project_picker_popup_interactive(
        sessions,
        store,
        &input_state,
        0,
        None,
        theme,
        ProjectPickerCallbacks::default(),
    )
}

/// Renders the interactive Zed-style Project Picker popup with live search input,
/// "This Window" open sessions, "Recent Projects", and quick footer actions.
pub fn render_project_picker_popup_interactive(
    sessions: &[ProjectPickerSessionInfo],
    store: &WorkspaceStore,
    search_input: &TextInputState,
    selected_index: usize,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    callbacks: ProjectPickerCallbacks,
) -> AnyElement {
    let (filtered_open, filtered_recent) =
        filter_project_picker_entries(sessions, store, search_input.text());

    let mut search_field = TextInput::new("project-picker-search-input")
        .placeholder("Search projects...")
        .leading_icon(IconName::MagnifyingGlass)
        .bordered()
        .width(PICKER_WIDTH - 16.0);
    if let Some(on_paint) = callbacks.on_search_paint {
        search_field = search_field.on_paint(on_paint);
    }

    let mut open_list = div()
        .id("project-picker-open-scroll")
        .w_full()
        .max_h(px(140.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(2.0));

    let mut flat_idx = 0usize;
    if filtered_open.is_empty() {
        open_list = open_list.child(
            div()
                .px(px(6.0))
                .py(px(4.0))
                .text_ui_sm()
                .text_color(theme.text.muted)
                .child("No matching open sessions"),
        );
    } else {
        for s in &filtered_open {
            let label = s.display_label();
            let row = render_picker_row(
                format!("picker-open-{}", s.session_index),
                s.icon,
                &label,
                &s.target_summary,
                s.is_active,
                flat_idx == selected_index,
                theme,
                Some(AppAction::SwitchSession(s.session_index)),
                Some(AppAction::OpenSessionInNewWindow(s.session_index)),
                Some(AppAction::CloseSession(s.session_index)),
                callbacks.on_action.as_ref(),
            );
            flat_idx += 1;
            open_list = open_list.child(row);
        }
    }

    let mut recent_list = div()
        .id("project-picker-recent-scroll")
        .w_full()
        .max_h(px(140.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(2.0));

    if filtered_recent.is_empty() {
        recent_list = recent_list.child(
            div()
                .px(px(6.0))
                .py(px(4.0))
                .text_ui_sm()
                .text_color(theme.text.muted)
                .child("No other recent projects"),
        );
    } else {
        for (idx, ws) in filtered_recent.iter().enumerate() {
            let label = format_project_display_label(&ws.name, ws.short_server_name());
            let summary = ws.target_summary();
            let ws_icon = if ws.location.is_remote() {
                ws.icon()
            } else {
                IconName::Folder
            };
            let row = render_picker_row(
                format!("picker-recent-{idx}"),
                ws_icon,
                &label,
                &summary,
                false,
                flat_idx == selected_index,
                theme,
                Some(AppAction::OpenWorkspace(Box::new(ws.clone()))),
                Some(AppAction::OpenWorkspaceInNewWindow(Box::new(ws.clone()))),
                Some(AppAction::DeleteWorkspace(ws.id)),
                callbacks.on_action.as_ref(),
            );
            flat_idx += 1;
            recent_list = recent_list.child(row);
        }
    }

    let mut open_folder_btn = AppButton::new("picker-open-folder-btn")
        .label("Open Local Folder")
        .icon(IconName::FolderOpen)
        .variant(ButtonVariant::Default)
        .align_left()
        .full_width();
    if let Some(ref cb) = callbacks.on_action {
        let cb = Rc::clone(cb);
        open_folder_btn = open_folder_btn.on_click(move |_, window, cx| {
            cb(AppAction::CloseProjectPicker, window, cx);
            cb(AppAction::OpenLocalFolder, window, cx);
        });
    }

    let mut remote_btn = AppButton::new("picker-remote-servers-btn")
        .label("Open Remote Folder")
        .icon(IconName::Server)
        .variant(ButtonVariant::Default)
        .align_left()
        .full_width();
    if let Some(ref cb) = callbacks.on_action {
        let cb = Rc::clone(cb);
        remote_btn = remote_btn.on_click(move |_, window, cx| {
            cb(AppAction::CloseProjectPicker, window, cx);
            cb(AppAction::OpenRemoteServersModal, window, cx);
        });
    }

    let search_el = if let Some(entity) = callbacks.search_input_entity {
        entity.into_any_element()
    } else {
        search_field.render(search_input, true, theme)
    };

    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(search_el)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .child(
            div()
                .px(px(4.0))
                .text_ui_sm()
                .text_color(theme.text.muted)
                .child("This Window"),
        )
        .child(open_list)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .child(
            div()
                .px(px(4.0))
                .text_ui_sm()
                .text_color(theme.text.muted)
                .child("Recent Projects"),
        )
        .child(recent_list)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(open_folder_btn.render(theme))
                .child(remote_btn.render(theme)),
        );

    let mut popover =
        PopoverContainer::new("zed-project-picker-popup", 34.0, TITLEBAR_HEIGHT + 4.0)
            .anchor_bounds(callbacks.anchor_bounds)
            .width(PICKER_WIDTH)
            .max_height(PICKER_MAX_HEIGHT)
            .backdrop_top(TITLEBAR_HEIGHT);
    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = callbacks.on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    popover.render(theme, body.into_any_element())
}
