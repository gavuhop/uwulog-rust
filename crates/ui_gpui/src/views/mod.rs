//! Pure GPUI top-level views module and root shell composition.

pub mod detail;
pub mod header;
pub mod modals;
pub mod remote_servers;
pub mod table;
pub mod toasts;
pub mod welcome;

pub use detail::{
    cluster_log_fields, extract_parsed_fields, render_detail, render_detail_interactive,
    DetailCallbacks, DetailInspectorEvent, DetailInspectorView, DETAIL_DEFAULT_WIDTH,
    DETAIL_MAX_WIDTH, DETAIL_MIN_WIDTH,
};
pub use header::window_controls::{
    render_resize_borders, render_titlebar_chrome, render_titlebar_chrome_interactive,
    CaptionButtonType, WindowCloseCallback, WindowControlsPlatform, TITLEBAR_HEIGHT,
    WINDOW_CONTROL_BTN_HEIGHT, WINDOW_CONTROL_BTN_WIDTH,
};
pub use header::{
    render_header, render_header_interactive, HeaderActionCallback, TitleBarEvent, TitleBarView,
};
pub use table::{
    compute_scrollbar_geometry, render_log_table, render_log_table_live,
    should_trigger_reverse_pagination, LogTableEvent, LogTableView, OpenCellContextMenu,
    ScrollbarGeometry, TabScrollState, TableCallbacks, TableSessionScrollState, TABLE_ROW_HEIGHT,
};
pub use toasts::{
    build_buffer_overflow_toast, build_field_collision_toast, format_collision_summary,
    render_toast_stack, render_toast_stack_interactive, ToastAction, ToastActionCallback,
    ToastDismiss, ToastDismissCallback, ToastItem, ToastStackState, ToastTone, MAX_VISIBLE_TOASTS,
    TOAST_MAX_WIDTH,
};
pub use welcome::{
    recent_workspace_labels, render_welcome_view, render_welcome_view_interactive,
    welcome_quick_actions, WelcomeActionCallback, WelcomeActionHint,
};

use crate::components::autocomplete_popup::{
    render_autocomplete_popup_interactive, AutocompleteDismissCallback, AutocompleteHoverCallback,
    AutocompleteSelectCallback,
};
use crate::components::history_popup::{
    render_history_popup_interactive, HistoryClearCallback, HistorySelectCallback,
};
use crate::components::menu_popup::{render_main_menu_popup_interactive, MainMenuCallbacks};
use crate::components::ui::{TextInputEntity, TextInputPaintHandler, TextInputState};
use crate::theme::GpuiTheme;
use gpui::{
    div, AnyElement, App, Bounds, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Styled, Window,
};
use header::devcontainer::render_source_switcher_empty_popup;
use header::{render_header_with_paint, HeaderTriggerBounds};
use modals::about::render_about_modal_interactive;
use modals::columns::{render_columns_modal_interactive, ColumnsModalCallbacks};
use modals::keymap::{render_keymap_modal_interactive, KeymapModalCallbacks, KeymapModalState};
use modals::launch::{render_launch_modal_interactive, LaunchModalCallbacks, LaunchModalInputs};
use modals::project_picker::{render_project_picker_popup_interactive, ProjectPickerCallbacks};
use std::rc::Rc;
use uwu_core_keymap::{KeyContext, KeymapManager};
use uwu_core_workspace::{SourceConfig, WorkspaceStore};
use uwu_ui_core::overlay::{OverlayLayer, OverlayStack};
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::ColumnModalDraft;

/// Optional callback invoked when an overlay backdrop / close button requests dismissal.
pub type OverlayDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Bundles interactive callbacks wired from [`crate::GpuiShellRoot`] into [`render_shell_body_interactive`].
#[derive(Default)]
pub struct ShellCallbacks {
    pub on_window_close: Option<WindowCloseCallback>,
    pub on_welcome_action: Option<WelcomeActionCallback>,
    pub on_header_action: Option<HeaderActionCallback>,
    pub on_search_input_paint: Option<TextInputPaintHandler>,
    pub search_input_entity: Option<gpui::Entity<TextInputEntity>>,
    pub on_body_click: Option<OverlayDismissCallback>,
    pub on_autocomplete_select: Option<AutocompleteSelectCallback>,
    pub on_autocomplete_hover: Option<AutocompleteHoverCallback>,
    pub autocomplete_scroll_handle: Option<gpui::ScrollHandle>,
    pub on_history_select: Option<HistorySelectCallback>,
    pub on_history_clear: Option<HistoryClearCallback>,
    pub on_search_popup_dismiss: Option<AutocompleteDismissCallback>,
    pub on_overlay_dismiss: Option<OverlayDismissCallback>,
    pub on_toast_action: Option<ToastActionCallback>,
    pub on_toast_dismiss: Option<ToastDismissCallback>,
    pub table_content: Option<AnyElement>,
    pub detail_content: Option<AnyElement>,
    pub header_content: Option<AnyElement>,
    pub cell_context_menu: Option<AnyElement>,
    pub field_context_menu: Option<AnyElement>,
    pub overlay_content: Option<AnyElement>,
    pub table_focus_handle: Option<gpui::FocusHandle>,
    pub detail_focus_handle: Option<gpui::FocusHandle>,
    pub modal_focus_handle: Option<gpui::FocusHandle>,
    pub(crate) header_trigger_bounds: HeaderTriggerBounds,
}

/// Active header & search state passed into [`render_shell_body_interactive`].
pub struct ShellSearchView<'a> {
    pub active_session_index: usize,
    pub search_input: &'a TextInputState,
    pub search_focused: bool,
    pub is_columns_open: bool,
    pub is_source_switcher_open: bool,
    pub is_remote_servers_open: bool,
    pub search_input_bounds: Option<Bounds<Pixels>>,
}

/// Renders an overlay shell frame for the currently active top [`OverlayLayer`].
/// Exhaustively covers every [`OverlayLayer`] variant with zero wildcards.
pub fn render_overlay_layer(layer: OverlayLayer, theme: &GpuiTheme) -> AnyElement {
    render_overlay_layer_interactive(layer, theme, None, None)
}

/// Renders an overlay shell frame with viewport clamping and backdrop/close dismissal support.
/// Exhaustively covers every [`OverlayLayer`] variant with zero wildcards.
pub fn render_overlay_layer_interactive(
    layer: OverlayLayer,
    theme: &GpuiTheme,
    viewport_size: Option<(f32, f32)>,
    on_dismiss: Option<OverlayDismissCallback>,
) -> AnyElement {
    match layer {
        OverlayLayer::MainMenu => {
            let mut stack = OverlayStack::new();
            stack.push(OverlayLayer::MainMenu);
            render_main_menu_popup_interactive(
                &stack,
                false,
                None,
                viewport_size,
                theme,
                MainMenuCallbacks {
                    on_dismiss,
                    ..Default::default()
                },
            )
        }
        OverlayLayer::ThemeSubmenu => {
            let mut stack = OverlayStack::new();
            stack.push(OverlayLayer::MainMenu);
            stack.push(OverlayLayer::ThemeSubmenu);
            render_main_menu_popup_interactive(
                &stack,
                false,
                None,
                viewport_size,
                theme,
                MainMenuCallbacks {
                    on_dismiss,
                    ..Default::default()
                },
            )
        }
        OverlayLayer::ProjectPicker => {
            let empty_store = WorkspaceStore::default();
            let empty_input = TextInputState::default();
            render_project_picker_popup_interactive(
                &[],
                &empty_store,
                &empty_input,
                None,
                viewport_size,
                theme,
                ProjectPickerCallbacks {
                    on_dismiss,
                    ..Default::default()
                },
            )
        }
        OverlayLayer::SourceSwitcher => {
            render_source_switcher_empty_popup(viewport_size, theme, on_dismiss)
        }
        OverlayLayer::AboutModal => {
            let keymap = KeymapManager::new();
            render_about_modal_interactive(&keymap, viewport_size, theme, on_dismiss)
        }
        OverlayLayer::LaunchModal => {
            let draft = SourceConfig::default();
            let inputs = LaunchModalInputs::from_config(&draft);
            let keymap = KeymapManager::new();
            render_launch_modal_interactive(
                &draft,
                &inputs,
                None,
                &keymap,
                viewport_size,
                theme,
                LaunchModalCallbacks {
                    on_cancel: on_dismiss,
                    ..Default::default()
                },
            )
        }
        OverlayLayer::ColumnsModal => {
            let draft = ColumnModalDraft::default();
            let filter_input = TextInputState::default();
            let keymap = KeymapManager::new();
            render_columns_modal_interactive(
                &draft,
                &filter_input,
                &keymap,
                viewport_size,
                theme,
                ColumnsModalCallbacks {
                    on_cancel: on_dismiss,
                    ..Default::default()
                },
            )
        }
        OverlayLayer::KeymapModal => {
            let keymap = KeymapManager::new();
            let state = KeymapModalState::new(&keymap);
            let search_input = TextInputState::default();
            render_keymap_modal_interactive(
                &state,
                &search_input,
                false,
                viewport_size,
                theme,
                KeymapModalCallbacks {
                    on_cancel: on_dismiss,
                    ..Default::default()
                },
            )
        }
        OverlayLayer::RemoteServersModal => {
            let empty_store = WorkspaceStore::default();
            let modal_state = remote_servers::RemoteModalState::default();
            let empty_input = TextInputState::default();
            let wsl_discovery = remote_servers::WslDiscoveryState::default();
            remote_servers::render_remote_servers_modal_interactive(
                remote_servers::RemoteModalViewProps {
                    state: &modal_state,
                    placement: uwu_ui_core::overlay::RemoteModalPlacement::TopCenter,
                    store: &empty_store,
                    list_search_input: &empty_input,
                    ssh_host_input: &empty_input,
                    ssh_hostkey_input: &empty_input,
                    ssh_password_input: &empty_input,
                    folder_path_input: &empty_input,
                    nickname_input: None,
                    wsl_discovery: &wsl_discovery,
                    wsl_selected_index: 0,
                    folder_loading: false,
                    can_retry_devcontainer: false,
                    viewport_size,
                },
                theme,
                remote_servers::RemoteModalCallbacks {
                    on_dismiss,
                    ..Default::default()
                },
            )
        }
    }
}

/// Composes the root UI shell: header/titlebar, welcome or active workspace content, popups,
/// top overlay, and bottom-right toasts.
pub fn render_shell_body(
    platform: WindowControlsPlatform,
    is_maximized: bool,
    sessions: &[GuiSession],
    store: &WorkspaceStore,
    top_overlay: Option<OverlayLayer>,
    visible_toasts: &[ToastItem],
    theme: &GpuiTheme,
) -> AnyElement {
    let default_input = TextInputState::default();
    let search_view = ShellSearchView {
        active_session_index: 0,
        search_input: &default_input,
        search_focused: false,
        is_columns_open: top_overlay == Some(OverlayLayer::ColumnsModal),
        is_source_switcher_open: top_overlay == Some(OverlayLayer::SourceSwitcher),
        is_remote_servers_open: top_overlay == Some(OverlayLayer::RemoteServersModal),
        search_input_bounds: None,
    };
    render_shell_body_interactive(
        platform,
        is_maximized,
        true,
        None,
        sessions,
        store,
        search_view,
        top_overlay,
        visible_toasts,
        theme,
        ShellCallbacks::default(),
    )
}

/// Composes the interactive root UI shell with wired header, search bar, autocomplete &
/// history popups, side-by-side Log Table + Detail Inspector, interactive overlays, and toasts.
#[allow(clippy::too_many_arguments)]
pub fn render_shell_body_interactive(
    platform: WindowControlsPlatform,
    is_maximized: bool,
    is_window_active: bool,
    viewport_size: Option<(f32, f32)>,
    sessions: &[GuiSession],
    store: &WorkspaceStore,
    search_view: ShellSearchView<'_>,
    top_overlay: Option<OverlayLayer>,
    visible_toasts: &[ToastItem],
    theme: &GpuiTheme,
    callbacks: ShellCallbacks,
) -> AnyElement {
    let active_session = sessions
        .get(search_view.active_session_index)
        .or_else(|| sessions.first());

    let top_bar = callbacks.header_content.unwrap_or_else(|| {
        render_header_with_paint(
            platform,
            active_session,
            search_view.search_input,
            search_view.search_focused,
            search_view.is_columns_open,
            search_view.is_source_switcher_open,
            search_view.is_remote_servers_open,
            is_maximized,
            is_window_active,
            theme,
            callbacks.on_header_action,
            callbacks.on_window_close,
            callbacks.on_search_input_paint,
            callbacks.search_input_entity,
            callbacks.header_trigger_bounds,
            header::HeaderDragTracker::default(),
        )
    });

    let wrap_table_region =
        |raw_table_el: AnyElement, table_focus_handle: Option<&gpui::FocusHandle>| -> AnyElement {
            let mut region = div()
                .id("shell-table-region")
                .debug_selector(|| "shell-table-region".to_string())
                .key_context(KeyContext::Table.gpui_context_name())
                .size_full()
                .overflow_hidden();
            if let Some(handle) = table_focus_handle {
                let focus_target = handle.clone();
                region = region.track_focus(handle).on_mouse_down(
                    MouseButton::Left,
                    move |_, window, cx| {
                        window.focus(&focus_target, cx);
                    },
                );
            }
            region.child(raw_table_el).into_any_element()
        };

    let content = if let Some(session) = active_session {
        let raw_table_el = callbacks
            .table_content
            .unwrap_or_else(|| render_log_table(session, session.view.active_tab, theme));
        let table_el = wrap_table_region(raw_table_el, callbacks.table_focus_handle.as_ref());
        let detail_el = callbacks
            .detail_content
            .or_else(|| render_detail(session, theme));

        if let Some(detail_panel) = detail_el {
            let mut detail_region = div()
                .id("shell-detail-region")
                .debug_selector(|| "shell-detail-region".to_string())
                .h_full()
                .flex_shrink_0();
            if let Some(ref handle) = callbacks.detail_focus_handle {
                let focus_target = handle.clone();
                detail_region = detail_region.track_focus(handle).on_mouse_down(
                    MouseButton::Left,
                    move |_, window, cx| {
                        window.focus(&focus_target, cx);
                    },
                );
            }
            div()
                .size_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .child(table_el),
                )
                .child(detail_region.child(detail_panel))
                .into_any_element()
        } else {
            table_el
        }
    } else if let Some(table_el) = callbacks.table_content {
        wrap_table_region(table_el, callbacks.table_focus_handle.as_ref())
    } else {
        render_welcome_view_interactive(store, theme, callbacks.on_welcome_action)
    };

    let mut body_slot = div()
        .id("shell-workspace-body")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden();
    if let Some(body_cb) = callbacks.on_body_click {
        body_slot = body_slot.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            body_cb(window, cx);
        });
    }
    body_slot = body_slot.child(content);

    let mut container = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(theme.surfaces.base)
        .text_color(theme.text.primary)
        .child(top_bar)
        .child(body_slot);

    // Search popups (Autocomplete takes priority over Search History when both could be visible)
    if let Some(session) = active_session {
        if top_overlay.is_none() {
            let anchor = if let Some(bounds) = search_view.search_input_bounds {
                Some((
                    f32::from(bounds.left()),
                    f32::from(bounds.bottom()) + 4.0,
                    f32::from(bounds.size.width).max(180.0),
                ))
            } else {
                let (anchor_x, popup_w) = match viewport_size {
                    Some((vw, _)) => (
                        (vw * 0.24).clamp(160.0, 260.0),
                        (vw * 0.42).clamp(240.0, 460.0),
                    ),
                    None => (220.0, 380.0),
                };
                Some((anchor_x, TITLEBAR_HEIGHT + 6.0, popup_w))
            };

            if let Some(ac_popup) = render_autocomplete_popup_interactive(
                session,
                theme,
                anchor,
                viewport_size,
                callbacks.on_autocomplete_select,
                callbacks.on_autocomplete_hover,
                callbacks.on_search_popup_dismiss.clone(),
                callbacks.autocomplete_scroll_handle.as_ref(),
            ) {
                container = container.child(ac_popup);
            } else if let Some(history_popup) = render_history_popup_interactive(
                session,
                theme,
                anchor,
                viewport_size,
                callbacks.on_history_select,
                callbacks.on_history_clear,
                callbacks.on_search_popup_dismiss,
            ) {
                container = container.child(history_popup);
            }
        }
    }

    if let Some(cell_menu) = callbacks.cell_context_menu {
        if top_overlay.is_none() {
            container = container.child(cell_menu);
        }
    }

    if let Some(field_menu) = callbacks.field_context_menu {
        if top_overlay.is_none() {
            container = container.child(field_menu);
        }
    }

    if let Some(layer) = top_overlay {
        let overlay_el = callbacks.overlay_content.unwrap_or_else(|| {
            render_overlay_layer_interactive(
                layer,
                theme,
                viewport_size,
                callbacks.on_overlay_dismiss,
            )
        });
        let overlay_ctx = match layer {
            OverlayLayer::RemoteServersModal => KeyContext::RemoteServers,
            _ => KeyContext::Modal,
        };
        let mut modal_region = div()
            .id("shell-modal-region")
            .absolute()
            .inset_0()
            .key_context(overlay_ctx.gpui_context_name());
        if let Some(ref handle) = callbacks.modal_focus_handle {
            modal_region = modal_region.track_focus(handle);
        }
        container = container.child(modal_region.child(overlay_el));
    }

    if !visible_toasts.is_empty() {
        container = container.child(render_toast_stack_interactive(
            visible_toasts,
            theme,
            callbacks.on_toast_action,
            callbacks.on_toast_dismiss,
        ));
    }

    for zone in render_resize_borders(platform, is_maximized) {
        container = container.child(zone);
    }

    container.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn all_overlay_layers_render_without_panic() {
        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let layers = [
            OverlayLayer::MainMenu,
            OverlayLayer::ThemeSubmenu,
            OverlayLayer::AboutModal,
            OverlayLayer::LaunchModal,
            OverlayLayer::ProjectPicker,
            OverlayLayer::ColumnsModal,
            OverlayLayer::KeymapModal,
            OverlayLayer::RemoteServersModal,
            OverlayLayer::SourceSwitcher,
        ];
        for layer in layers {
            let _el = render_overlay_layer(layer, &theme);
        }
        assert_eq!(layers.len(), 9);
    }
}
