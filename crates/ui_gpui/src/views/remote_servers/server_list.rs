//! Pure GPUI Remote Servers List subview (Stage 6).

use super::helpers::{
    calculate_adaptive_scroll_height, render_remote_empty_state, render_remote_list_row,
    render_remote_section_title, RemoteListRowProps,
};
use crate::components::ui::{TextInput, TextInputEntity, TextInputPaintHandler, TextInputState};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window,
};
use std::rc::Rc;
use uwu_core_workspace::{RemoteProject, ServerConnection, Workspace, WorkspaceStore};
use uwu_icons::IconName;

#[derive(Debug, Clone, PartialEq)]
pub enum ServerListAction {
    ConnectSsh,
    ConnectDevContainer,
    AddWslDistro,
    OpenWorkspace(Box<Workspace>),
    OpenServerPath {
        server: ServerConnection,
        path: String,
    },
    OpenFolder(ServerConnection),
    ViewServerOptions(ServerConnection),
}

#[derive(Debug, Clone)]
pub struct ServerListItem {
    pub icon: IconName,
    pub label: String,
    pub tooltip: Option<String>,
    pub section_title: Option<String>,
    pub action: ServerListAction,
}

/// Callback invoked when the user activates an item in the Remote Server List.
pub type ServerListSelectCallback = Rc<dyn Fn(ServerListAction, &mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_remote_list_subview_interactive`].
#[derive(Default)]
pub struct RemoteListCallbacks {
    pub on_select: Option<ServerListSelectCallback>,
    pub on_search_paint: Option<TextInputPaintHandler>,
    pub search_input_entity: Option<gpui::Entity<TextInputEntity>>,
}

/// Collects top-level connect actions and saved SSH/WSL/Docker connections filtered case-insensitively.
pub fn collect_server_list_items(filter: &str, store: &WorkspaceStore) -> Vec<ServerListItem> {
    let mut items = Vec::new();
    let filter = filter.trim().to_lowercase();

    // 1. Top connect actions
    if filter.is_empty()
        || "connect ssh server".contains(&filter)
        || "connect via ssh".contains(&filter)
    {
        items.push(ServerListItem {
            icon: IconName::Plus,
            label: "Connect SSH Server".to_string(),
            tooltip: Some("Connect to a remote server over SSH".to_string()),
            section_title: None,
            action: ServerListAction::ConnectSsh,
        });
    }

    if filter.is_empty()
        || "connect dev container".contains(&filter)
        || "open in dev container".contains(&filter)
    {
        items.push(ServerListItem {
            icon: IconName::Plus,
            label: "Connect Dev Container".to_string(),
            tooltip: Some("Connect to this project's Dev Container".to_string()),
            section_title: None,
            action: ServerListAction::ConnectDevContainer,
        });
    }

    #[cfg(target_os = "windows")]
    if filter.is_empty() || "add wsl distro".contains(&filter) {
        items.push(ServerListItem {
            icon: IconName::Plus,
            label: "Add WSL Distro".to_string(),
            tooltip: Some("Detect and add a local WSL distribution".to_string()),
            section_title: None,
            action: ServerListAction::AddWslDistro,
        });
    }

    // 2. Saved remote server connections (WSL on Windows and SSH; Dev Containers are not listed here)
    let mut connections: Vec<ServerConnection> = Vec::new();
    #[cfg(target_os = "windows")]
    connections.extend(
        store
            .wsl_connections
            .iter()
            .cloned()
            .map(ServerConnection::Wsl),
    );
    connections.extend(
        store
            .ssh_connections
            .iter()
            .cloned()
            .map(ServerConnection::Ssh),
    );

    for conn in &connections {
        append_connection_items(&mut items, &filter, conn);
    }

    items
}

fn append_connection_items(items: &mut Vec<ServerListItem>, filter: &str, conn: &ServerConnection) {
    let title = conn.title();
    let title_lower = title.to_lowercase();
    let display_lower = conn.display_name().to_lowercase();
    let extra_match = match conn {
        ServerConnection::Ssh(ssh) => {
            ssh.host.to_lowercase().contains(filter)
                || ssh
                    .nickname
                    .as_deref()
                    .is_some_and(|n| n.to_lowercase().contains(filter))
                || ssh.target_string().to_lowercase().contains(filter)
        }
        ServerConnection::Wsl(wsl) => wsl.distro.to_lowercase().contains(filter),
        ServerConnection::Docker(docker) => {
            docker.container_name.to_lowercase().contains(filter)
                || docker
                    .compose_service
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(filter))
        }
    };

    let title_matches = !filter.is_empty()
        && (title_lower.contains(filter) || display_lower.contains(filter) || extra_match);
    let open_folder_matches = filter.is_empty() || "open folder".contains(filter) || title_matches;
    let options_matches = filter.is_empty()
        || "view server options".contains(filter)
        || "server options".contains(filter)
        || title_matches;

    let matching_projects: Vec<&RemoteProject> = conn
        .projects()
        .iter()
        .filter(|p| filter.is_empty() || title_matches || p.path.to_lowercase().contains(filter))
        .collect();

    if matching_projects.is_empty() && !open_folder_matches && !options_matches {
        return;
    }

    let mut is_first = true;
    let mut take_section = || {
        if is_first {
            is_first = false;
            Some(title.clone())
        } else {
            None
        }
    };

    for proj in matching_projects {
        items.push(ServerListItem {
            icon: IconName::Folder,
            label: proj.path.clone(),
            tooltip: Some(format!("Open project in {title}")),
            section_title: take_section(),
            action: ServerListAction::OpenServerPath {
                server: conn.clone(),
                path: proj.path.clone(),
            },
        });
    }

    if open_folder_matches {
        items.push(ServerListItem {
            icon: IconName::FolderOpen,
            label: "Open Folder".to_string(),
            tooltip: Some(format!("Open a directory path in {title}")),
            section_title: take_section(),
            action: ServerListAction::OpenFolder(conn.clone()),
        });
    }

    if options_matches {
        items.push(ServerListItem {
            icon: IconName::Settings,
            label: "View Server Options".to_string(),
            tooltip: Some("View server options".to_string()),
            section_title: take_section(),
            action: ServerListAction::ViewServerOptions(conn.clone()),
        });
    }
}

/// Renders the Remote Servers list subview (stateless smoke-render wrapper).
pub fn render_remote_list_subview(
    search_query: &str,
    selected_index: usize,
    store: &WorkspaceStore,
    theme: &GpuiTheme,
) -> AnyElement {
    let input_state = TextInputState::new(search_query);
    render_remote_list_subview_interactive(
        &input_state,
        selected_index,
        store,
        360.0,
        theme,
        RemoteListCallbacks::default(),
    )
}

/// Renders the interactive Remote Servers list subview with search input, sections, and row callbacks.
pub fn render_remote_list_subview_interactive(
    search_input: &TextInputState,
    selected_index: usize,
    store: &WorkspaceStore,
    max_list_height: f32,
    theme: &GpuiTheme,
    callbacks: RemoteListCallbacks,
) -> AnyElement {
    let mut search_field = TextInput::new("remote-servers-search-input")
        .placeholder("Search remote projects...")
        .leading_icon(IconName::MagnifyingGlass)
        .height(28.0);
    if let Some(paint_cb) = callbacks.on_search_paint {
        search_field = search_field.on_paint(paint_cb);
    }

    let items = collect_server_list_items(search_input.text(), store);
    let section_count = items.iter().filter(|i| i.section_title.is_some()).count();
    let scroll_h = calculate_adaptive_scroll_height(
        items.len() + section_count,
        30.0,
        max_list_height.max(120.0),
    );

    let mut list_container = div().w_full().flex().flex_col();

    if items.is_empty() {
        list_container = list_container.child(render_remote_empty_state(
            "No matching remote projects",
            None,
            theme,
        ));
    } else {
        for (idx, item) in items.iter().enumerate() {
            if let Some(ref title) = item.section_title {
                list_container = list_container.child(render_remote_section_title(title, theme));
            }
            let click_handler = callbacks.on_select.as_ref().map(|cb| {
                let cb = Rc::clone(cb);
                let action = item.action.clone();
                Box::new(
                    move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        cb(action.clone(), window, cx);
                    },
                ) as super::helpers::RemoteRowClickHandler
            });

            list_container = list_container.child(render_remote_list_row(
                RemoteListRowProps {
                    id: format!("remote-list-item-{idx}"),
                    icon: item.icon,
                    label: &item.label,
                    end_slot: None,
                    is_muted: false,
                    is_destructive: false,
                    is_success: false,
                    is_selected: idx == selected_index,
                },
                theme,
                click_handler,
            ));
        }
    }

    let search_el = if let Some(entity) = callbacks.search_input_entity {
        entity.into_any_element()
    } else {
        search_field.render(search_input, true, theme)
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(6.0))
        .child(search_el)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .child(
            div()
                .id("remote-servers-list-scroll")
                .w_full()
                .max_h(px(scroll_h))
                .overflow_y_scroll()
                .child(list_container),
        )
        .into_any_element()
}
