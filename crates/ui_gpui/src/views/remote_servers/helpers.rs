//! Pure GPUI Remote Servers path, caching, navigation & layout helpers (Stage 6).

use crate::components::ui::{AppButton, ButtonVariant};
use crate::theme::{ui_rem, GpuiTheme};
use crate::views::TITLEBAR_HEIGHT;
use gpui::{
    div, px, AnyElement, App, ClickEvent, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use uwu_core_workspace::{
    clean_path, extract_project_name, ServerConnection, SourceType, Workspace, WorkspaceLocation,
};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::overlay::RemoteModalPlacement;

type DirCacheMap = HashMap<(String, String), Vec<String>>;

/// In-memory cache for remote directory listings so repeated folder navigation is instant (< 1ms).
static DIR_CACHE: LazyLock<Mutex<DirCacheMap>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Joins a Unix base path and child segment (e.g. `"/home/user"` + `"project"` -> `"/home/user/project"`).
pub fn join_unix_path(base: &str, child: &str) -> String {
    let child = child.trim_start_matches('/');
    if base.ends_with('/') {
        format!("{base}{child}")
    } else {
        format!("{base}/{child}")
    }
}

/// Joins a Unix base path and child directory with a trailing slash
/// (e.g. `"/home/user"` + `"project"` -> `"/home/user/project/"`).
pub fn join_unix_dir(base: &str, child: &str) -> String {
    let joined = join_unix_path(base, child);
    if joined.ends_with('/') {
        joined
    } else {
        format!("{joined}/")
    }
}

/// Normalizes a remote directory path and derives a project display name
/// (preferring the folder basename, falling back to the server name for `"/"` or `"~"`).
fn resolve_remote_dir_and_name(fallback_name: &str, target_dir: &str) -> (String, String) {
    let cleaned = clean_path(target_dir);
    let clean_dir = if cleaned.is_empty() {
        "/".to_string()
    } else {
        cleaned
    };
    let project_name = if clean_dir == "/" || clean_dir == "~" {
        fallback_name.to_string()
    } else {
        extract_project_name(&clean_dir)
    };
    (clean_dir, project_name)
}

/// Creates a remote [`Workspace`] for any [`ServerConnection`] (SSH, WSL, or Docker/DevContainer).
pub fn create_server_workspace(server: &ServerConnection, target_dir: &str) -> Workspace {
    let (clean_dir, project_name) = resolve_remote_dir_and_name(server.display_name(), target_dir);
    let location = server.to_options(clean_dir);

    Workspace::new(
        project_name,
        WorkspaceLocation::remote(location),
        SourceType::Process,
    )
}

/// Non-blocking cache lookup for remote directory entries (safe on the GPUI UI thread).
pub fn get_cached_directories(server: &ServerConnection, dir: &str) -> Option<Vec<String>> {
    let key = (server.display_name().to_string(), normalize_cache_dir(dir));
    DIR_CACHE
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
}

/// Populates the in-memory remote directory cache.
pub fn cache_directories(server: &ServerConnection, dir: &str, entries: Vec<String>) {
    let key = (server.display_name().to_string(), normalize_cache_dir(dir));
    if let Ok(mut cache) = DIR_CACHE.lock() {
        cache.insert(key, entries);
    }
}

/// Reads remote directory entries using the cache when available; otherwise invokes the transport.
/// Always run this from a background Tokio `spawn_blocking` task — never call directly on the UI thread!
pub fn get_cached_or_read_directories(server: &ServerConnection, dir: &str) -> Vec<String> {
    if let Some(cached) = get_cached_directories(server, dir) {
        return cached;
    }

    let entries = server.list_remote_directories(dir).unwrap_or_default();
    cache_directories(server, dir, entries.clone());
    entries
}

/// Offloads remote directory listing to a Tokio blocking worker so the GPUI UI thread never blocks.
pub fn spawn_read_directories_async(
    rt: &tokio::runtime::Handle,
    server: ServerConnection,
    dir: String,
) -> tokio::task::JoinHandle<(String, Vec<String>)> {
    rt.spawn_blocking(move || {
        let entries = get_cached_or_read_directories(&server, &dir);
        (dir, entries)
    })
}

/// Clears all cached remote directory listings (used on refresh or in unit tests).
pub fn clear_dir_cache() {
    if let Ok(mut cache) = DIR_CACHE.lock() {
        cache.clear();
    }
}

fn normalize_cache_dir(dir: &str) -> String {
    let trimmed = dir.trim();
    if trimmed.is_empty() || trimmed == "/" {
        "/".to_string()
    } else {
        let stripped = trimmed.trim_end_matches('/');
        if stripped.is_empty() {
            "/".to_string()
        } else {
            stripped.to_string()
        }
    }
}

/// Splits a Unix path query into `(parent_dir, trailing_suffix)`:
/// - `"/home/user/pro"` -> `("/home/user", "pro")`
/// - `"/var/"` -> `("/var", "")`
/// - `"/"` -> `("/", "")`
/// - `""` -> `("/", "")`
pub fn get_dir_and_suffix(query: &str) -> (String, String) {
    let query = query.trim();
    if query.is_empty() {
        return ("/".to_string(), String::new());
    }
    if let Some(index) = query.rfind('/') {
        let raw_dir = &query[..index];
        let dir = if raw_dir.is_empty() {
            "/"
        } else {
            let trimmed = raw_dir.trim_end_matches('/');
            if trimmed.is_empty() {
                "/"
            } else {
                trimmed
            }
        };
        let suffix = &query[index + 1..];
        (dir.to_string(), suffix.to_string())
    } else {
        ("/".to_string(), query.to_string())
    }
}

/// Computes an adaptive scroll container height that expands with item count and clamps cleanly.
pub fn calculate_adaptive_scroll_height(
    item_count: usize,
    item_height: f32,
    max_height: f32,
) -> f32 {
    let safe_max = max_height.max(40.0);
    if item_count == 0 {
        48.0_f32.min(safe_max)
    } else {
        ((item_count as f32 * item_height) + 6.0).clamp(40.0, safe_max)
    }
}

/// Steps `current` through `0..total` with wrap-around Up/Down keyboard navigation.
pub fn step_selected_index(current: &mut usize, total: usize, key_down: bool, key_up: bool) {
    if total == 0 {
        *current = 0;
        return;
    }
    if key_down {
        *current = if *current + 1 >= total {
            0
        } else {
            *current + 1
        };
    }
    if key_up {
        *current = if *current == 0 {
            total - 1
        } else {
            *current - 1
        };
    }
    if *current >= total {
        *current = 0;
    }
}

/// Computes the `(x, y)` origin for the Remote Servers modal based on placement and viewport width.
pub fn compute_remote_picker_origin(
    placement: RemoteModalPlacement,
    viewport_width: f32,
    modal_width: f32,
) -> (f32, f32) {
    match placement {
        RemoteModalPlacement::TopLeft => {
            let max_left = (viewport_width - modal_width - 16.0).max(16.0);
            let x = 38.0_f32.min(max_left);
            let y = TITLEBAR_HEIGHT + 4.0;
            (x, y)
        }
        RemoteModalPlacement::TopCenter => {
            let x = ((viewport_width - modal_width) * 0.5).max(16.0);
            let y = 60.0;
            (x, y)
        }
    }
}

// =========================================================================
// Shared Pure-GPUI Remote Servers UI Building Blocks
// =========================================================================

pub(crate) struct RemoteListRowProps<'a> {
    pub id: String,
    pub icon: IconName,
    pub label: &'a str,
    pub end_slot: Option<&'a str>,
    pub is_muted: bool,
    pub is_destructive: bool,
    pub is_success: bool,
    pub is_selected: bool,
}

pub(crate) type RemoteRowClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub(crate) fn render_remote_list_row(
    props: RemoteListRowProps<'_>,
    theme: &GpuiTheme,
    on_click: Option<RemoteRowClickHandler>,
) -> AnyElement {
    let fg_color = if props.is_destructive {
        theme.status.error
    } else if props.is_success {
        theme.status.success
    } else if props.is_muted {
        theme.text.muted
    } else {
        theme.text.primary
    };

    let base_bg = if props.is_selected {
        theme.log.row_hover
    } else {
        gpui::transparent_black()
    };
    let hover_bg = theme.log.row_hover;

    let debug_id = props.id.clone();
    let mut row = div()
        .id(SharedString::from(props.id))
        .debug_selector(move || debug_id)
        .w_full()
        .min_h(ui_rem(28.0))
        .px(ui_rem(8.0))
        .py(ui_rem(4.0))
        .rounded(px(4.0))
        .bg(base_bg)
        .hover(move |s| s.bg(hover_bg))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap(ui_rem(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(ui_rem(6.0))
                .child(
                    gpui_svg(props.icon)
                        .size(ui_rem(14.0))
                        .text_color(fg_color)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(ui_rem(12.0))
                        .text_color(fg_color)
                        .child(props.label.to_string()),
                ),
        );

    if let Some(end_text) = props.end_slot {
        let end_color = if props.is_success {
            theme.status.success
        } else {
            theme.text.muted
        };
        row = row.child(
            div()
                .max_w(ui_rem(200.0))
                .flex_shrink_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(ui_rem(11.0))
                .text_color(end_color)
                .child(end_text.to_string()),
        );
    }

    if let Some(handler) = on_click {
        row = row.on_click(move |ev, window, cx| {
            cx.stop_propagation();
            handler(ev, window, cx);
        });
    }

    row.into_any_element()
}

pub(crate) fn render_remote_section_title(title: &str, theme: &GpuiTheme) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(4.0))
        .pt(ui_rem(6.0))
        .pb(ui_rem(2.0))
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .child(
            div()
                .px(ui_rem(6.0))
                .text_size(ui_rem(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text.muted)
                .child(title.to_string()),
        )
        .into_any_element()
}

pub(crate) fn render_remote_empty_state(
    text: &str,
    subtitle: Option<&str>,
    theme: &GpuiTheme,
) -> AnyElement {
    let mut box_el = div()
        .w_full()
        .py(ui_rem(14.0))
        .px(ui_rem(8.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(ui_rem(4.0))
        .child(
            div()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child(text.to_string()),
        );

    if let Some(sub) = subtitle {
        box_el = box_el.child(
            div()
                .text_size(ui_rem(11.0))
                .text_color(theme.text.muted)
                .child(sub.to_string()),
        );
    }

    box_el.into_any_element()
}

pub(crate) fn render_remote_subview_header(
    id_prefix: &str,
    back_label: Option<&str>,
    back_icon: IconName,
    title_icon: Option<IconName>,
    title: &str,
    theme: &GpuiTheme,
    on_back: Option<RemoteRowClickHandler>,
) -> AnyElement {
    let mut header_row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(ui_rem(6.0))
        .min_h(ui_rem(24.0));

    if let Some(label) = back_label {
        let mut btn = AppButton::new(format!("{id_prefix}-back-btn"))
            .label(label)
            .icon(back_icon)
            .variant(ButtonVariant::Ghost)
            .small();
        if let Some(handler) = on_back {
            btn = btn.on_click(move |ev, window, cx| {
                cx.stop_propagation();
                handler(ev, window, cx);
            });
        }
        header_row = header_row.child(btn.render(theme));
    }

    if let Some(icon) = title_icon {
        header_row = header_row.child(
            gpui_svg(icon)
                .size(ui_rem(14.0))
                .text_color(theme.text.primary)
                .flex_shrink_0(),
        );
    }

    header_row = header_row.child(
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(ui_rem(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.text.primary)
            .child(title.to_string()),
    );

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(6.0))
        .child(header_row)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle))
        .into_any_element()
}

/// Renders an inline error banner strictly inside the active modal using semantic error tokens.
/// Constrained vertically with scroll so multi-line errors never push modal action buttons off-screen.
pub(crate) fn render_inline_error_banner(
    id: impl Into<String>,
    message: &str,
    theme: &GpuiTheme,
) -> AnyElement {
    let banner_id = id.into();
    let debug_id = banner_id.clone();
    div()
        .id(SharedString::from(banner_id))
        .debug_selector(move || debug_id)
        .w_full()
        .max_h(px(160.0))
        .overflow_y_scroll()
        .px(ui_rem(10.0))
        .py(ui_rem(8.0))
        .rounded(px(6.0))
        .bg(theme.status.error.opacity(0.15))
        .border_1()
        .border_color(theme.status.error)
        .flex()
        .items_start()
        .gap(ui_rem(6.0))
        .child(
            gpui_svg(IconName::AlertTriangle)
                .size(ui_rem(14.0))
                .text_color(theme.status.error)
                .mt(px(1.0))
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(ui_rem(11.5))
                .text_color(theme.status.error)
                .child(message.to_string()),
        )
        .into_any_element()
}
