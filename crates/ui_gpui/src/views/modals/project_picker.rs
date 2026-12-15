//! Pure GPUI Zed-style Project Picker popup (Stage 4).

use crate::components::ui::{
    ButtonVariant, IconButton, ListItem, ListSeparator, ListSubHeader, PopoverContainer,
    ScrollableList,
};
use crate::theme::StyledTypography;
use crate::views::TITLEBAR_HEIGHT;
use crate::GpuiShellRoot;
use gpui::{
    div, px, AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Styled,
};
use std::collections::HashSet;
use uwu_core_workspace::{
    extract_project_name, normalize_workdir, RemoteConnectionOptions, ServerConnection, SourceType,
    Workspace, WorkspaceLocation, WorkspaceStore,
};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;

const PICKER_WIDTH: f32 = 320.0;
const PICKER_MAX_HEIGHT: f32 = 500.0;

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

impl GpuiShellRoot {
    fn set_project_picker_hover(&mut self, hovered_idx: Option<usize>, cx: &mut Context<Self>) {
        if let Some(idx) = hovered_idx {
            self.project_picker_selected_index = idx;
        }
        if self.project_picker_show_selection {
            self.project_picker_show_selection = false;
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_project_picker_row(
        &self,
        id: impl Into<String>,
        row_index: usize,
        icon: IconName,
        label: &str,
        subtitle: &str,
        close_tooltip: &'static str,
        is_active: bool,
        is_selected: bool,
        on_select: AppAction,
        on_new_window: AppAction,
        on_close: AppAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &self.theme;
        let row_id = id.into();

        let mut label_row = div()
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
                    .text_ui()
                    .ui_label_line_height()
                    .text_color(theme.text.primary)
                    .child(label.to_string()),
            );

        if is_active {
            label_row = label_row.child(
                gpui_svg(IconName::Check)
                    .size(px(12.0))
                    .text_color(theme.text.accent)
                    .flex_shrink_0(),
            );
        }

        let new_win_btn = IconButton::new(format!("{row_id}-new-win"), IconName::ThisWindow)
            .size(20.0)
            .variant(ButtonVariant::Ghost)
            .tooltip("Open in New Window")
            .on_click(cx.listener(move |shell, _, _window, cx| {
                cx.stop_propagation();
                shell.dispatch_action(on_new_window.clone(), cx);
            }))
            .render(theme);

        let close_btn = IconButton::new(format!("{row_id}-close"), IconName::Close)
            .size(20.0)
            .variant(ButtonVariant::Ghost)
            .tooltip(close_tooltip)
            .on_click(cx.listener(move |shell, _, _window, cx| {
                cx.stop_propagation();
                shell.dispatch_action(on_close.clone(), cx);
            }))
            .render(theme);

        let trailing = div()
            .id(SharedString::from(format!("{row_id}-trailing")))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(new_win_btn)
            .child(close_btn);

        let mut row = ListItem::new(row_id)
            .selected(is_selected)
            .gap(px(8.0))
            .start_slot(
                gpui_svg(icon)
                    .size(px(14.0))
                    .text_color(if is_active {
                        theme.text.accent
                    } else {
                        theme.text.muted
                    })
                    .flex_shrink_0(),
            )
            .child(label_row)
            .end_hover_slot(trailing)
            .on_hover(cx.listener(move |shell, hovered: &bool, _window, cx| {
                if *hovered {
                    shell.set_project_picker_hover(Some(row_index), cx);
                }
            }))
            .on_click(cx.listener(move |shell, _, _window, cx| {
                cx.stop_propagation();
                shell.dispatch_action(on_select.clone(), cx);
            }));

        if !subtitle.is_empty() {
            row = row.tooltip_with_meta(label.to_string(), format!("Location: {subtitle}"));
        }

        row.render(theme)
    }

    /// Renders the interactive Zed-style Project Picker popup with live search input,
    /// "This Window" open sessions, "Recent Projects", and quick footer actions.
    pub(crate) fn render_project_picker_popup(
        &self,
        viewport_size: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picker_sessions = self.build_project_picker_sessions();
        let query = self.project_picker_input.read(cx).text().to_string();
        let (filtered_open, filtered_recent) =
            filter_project_picker_entries(&picker_sessions, &self.workspace_store, &query);
        let selected_index = self
            .project_picker_show_selection
            .then_some(self.project_picker_selected_index);
        let anchor_bounds = self.project_button_bounds(cx);
        let theme = &self.theme;

        let mut open_list = ScrollableList::new("project-picker-open-scroll", px(156.0));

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
                let row = self.render_project_picker_row(
                    format!("picker-open-{}", s.session_index),
                    flat_idx,
                    s.icon,
                    &label,
                    &s.target_summary,
                    "Close and stop project from this window",
                    s.is_active,
                    selected_index == Some(flat_idx),
                    AppAction::SwitchSession(s.session_index),
                    AppAction::OpenSessionInNewWindow(s.session_index),
                    AppAction::CloseSession(s.session_index),
                    cx,
                );
                flat_idx += 1;
                open_list = open_list.child(row);
            }
        }

        let mut recent_list = ScrollableList::new("project-picker-recent-scroll", px(156.0));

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
                let row = self.render_project_picker_row(
                    format!("picker-recent-{idx}"),
                    flat_idx,
                    ws_icon,
                    &label,
                    &summary,
                    "Remove from recent list",
                    false,
                    selected_index == Some(flat_idx),
                    AppAction::OpenWorkspace(Box::new(ws.clone())),
                    AppAction::OpenWorkspaceInNewWindow(Box::new(ws.clone())),
                    AppAction::DeleteWorkspace(ws.id),
                    cx,
                );
                flat_idx += 1;
                recent_list = recent_list.child(row);
            }
        }

        let open_folder_row = ListItem::new("picker-open-folder-btn")
            .start_slot(
                gpui_svg(IconName::FolderOpen)
                    .size(px(14.0))
                    .text_color(theme.text.muted)
                    .flex_shrink_0(),
            )
            .child("Open Local Folder")
            .on_hover(cx.listener(|shell, hovered: &bool, _window, cx| {
                if *hovered {
                    shell.set_project_picker_hover(None, cx);
                }
            }))
            .on_click(cx.listener(|shell, _, _window, cx| {
                shell.dispatch_action(AppAction::CloseProjectPicker, cx);
                shell.dispatch_action(AppAction::OpenLocalFolder, cx);
            }));

        let remote_row = ListItem::new("picker-remote-servers-btn")
            .start_slot(
                gpui_svg(IconName::Server)
                    .size(px(14.0))
                    .text_color(theme.text.muted)
                    .flex_shrink_0(),
            )
            .child("Open Remote Folder")
            .on_hover(cx.listener(|shell, hovered: &bool, _window, cx| {
                if *hovered {
                    shell.set_project_picker_hover(None, cx);
                }
            }))
            .on_click(cx.listener(|shell, _, _window, cx| {
                shell.dispatch_action(AppAction::CloseProjectPicker, cx);
                shell.dispatch_action(AppAction::OpenRemoteServersModal, cx);
            }));

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(self.project_picker_input.clone())
            .child(ListSeparator::new().render(theme))
            .child(ListSubHeader::new("This Window").render(theme))
            .child(open_list.render())
            .child(ListSeparator::new().render(theme))
            .child(ListSubHeader::new("Recent Projects").render(theme))
            .child(recent_list.render())
            .child(ListSeparator::new().render(theme))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(open_folder_row.render(theme))
                    .child(remote_row.render(theme)),
            );

        let weak_dismiss = cx.entity().downgrade();
        let mut popover =
            PopoverContainer::new("zed-project-picker-popup", 34.0, TITLEBAR_HEIGHT + 4.0)
                .anchor_bounds(anchor_bounds)
                .width(PICKER_WIDTH)
                .max_height(PICKER_MAX_HEIGHT)
                .backdrop_top(TITLEBAR_HEIGHT)
                .on_dismiss(move |_window, cx| {
                    let _ = weak_dismiss.update(cx, |shell, cx| {
                        shell.dispatch_action(AppAction::CloseProjectPicker, cx);
                    });
                });
        if let Some((vw, vh)) = viewport_size {
            popover = popover.viewport_size(vw, vh);
        }

        popover.render(theme, body.into_any_element())
    }
}
