//! Pure GPUI Welcome / Empty-State View.

use crate::components::ui::{AppButton, ButtonVariant, IconButton};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::rc::Rc;
use uwu_core_workspace::WorkspaceStore;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;

/// Callback invoked when a Welcome view action (open/delete recent workspace, open local/remote) is triggered.
pub type WelcomeActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;

/// Quick-action entry surfaced in the Welcome view.
#[derive(Debug, Clone)]
pub struct WelcomeActionHint {
    pub label: String,
    pub action: AppAction,
}

/// Returns the standard quick actions exposed on the Welcome empty-state view.
pub fn welcome_quick_actions() -> Vec<WelcomeActionHint> {
    vec![
        WelcomeActionHint {
            label: "Open Local Folder".to_string(),
            action: AppAction::OpenLocalFolder,
        },
        WelcomeActionHint {
            label: "Open Remote Folder".to_string(),
            action: AppAction::OpenRemoteServersModal,
        },
    ]
}

/// Formats display labels for all recent workspaces in `store` matching the egui oracle.
pub fn recent_workspace_labels(store: &WorkspaceStore) -> Vec<String> {
    store
        .recent_workspaces
        .iter()
        .map(|ws| match ws.short_server_name() {
            Some(server) if !server.is_empty() => format!("{} [{}]", ws.name, server),
            _ => ws.name.clone(),
        })
        .collect()
}

/// Renders the Welcome / Empty-State screen when no workspace session is currently open.
pub fn render_welcome_view(store: &WorkspaceStore, theme: &GpuiTheme) -> AnyElement {
    render_welcome_view_interactive(store, theme, None)
}

/// Renders the interactive Welcome / Empty-State screen with wired click handlers and vertical scrolling.
pub fn render_welcome_view_interactive(
    store: &WorkspaceStore,
    theme: &GpuiTheme,
    on_action: Option<WelcomeActionCallback>,
) -> AnyElement {
    let has_recents = !store.recent_workspaces.is_empty();
    let recent_labels = recent_workspace_labels(store);
    let container_width = if has_recents { 420.0 } else { 340.0 };

    let mut card = div()
        .id("uwu-welcome-card")
        .flex_shrink_0()
        .w(px(container_width))
        .max_w_full()
        .bg(theme.surfaces.mantle)
        .border_1()
        .border_color(theme.borders.border_subtle)
        .rounded(px(10.0))
        .shadow_md()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0));

    if has_recents {
        card = card.child(
            div()
                .flex_shrink_0()
                .text_ui_sm()
                .text_color(theme.text.muted)
                .child("RECENT PROJECTS"),
        );

        let mut list = div()
            .id("welcome-recent-projects-scroll")
            .w_full()
            .max_h(px(240.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.0));
        let hover_bg = theme.surfaces.surface0;
        let text_primary = theme.text.primary;

        for (idx, (ws, label)) in store
            .recent_workspaces
            .iter()
            .zip(recent_labels)
            .enumerate()
        {
            let summary = ws.target_summary();
            let row_icon = if ws.location.is_remote() {
                ws.icon()
            } else {
                IconName::Folder
            };
            let mut row = div()
                .id(SharedString::from(format!("welcome-recent-{idx}")))
                .flex_shrink_0()
                .w_full()
                .min_h(px(38.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .text_ui()
                .text_color(text_primary)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg));

            if let Some(ref cb) = on_action {
                let open_cb = Rc::clone(cb);
                let ws_clone = ws.clone();
                row = row.on_click(move |_, window, cx| {
                    open_cb(
                        AppAction::OpenWorkspace(Box::new(ws_clone.clone())),
                        window,
                        cx,
                    );
                });
            }

            let mut remove_btn =
                IconButton::new(format!("welcome-recent-remove-{idx}"), IconName::Close).size(20.0);
            if let Some(ref cb) = on_action {
                let delete_cb = Rc::clone(cb);
                let ws_id = ws.id;
                remove_btn = remove_btn.on_click(move |_, window, cx| {
                    delete_cb(AppAction::DeleteWorkspace(ws_id), window, cx);
                });
            }

            let mut text_col = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_ui()
                        .text_color(text_primary)
                        .child(label),
                );
            if !summary.is_empty() {
                text_col = text_col.child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_buffer()
                        .text_ui_sm()
                        .text_color(theme.text.muted)
                        .child(summary),
                );
            }

            row = row
                .child(
                    gpui_svg(row_icon)
                        .size(px(15.0))
                        .flex_shrink_0()
                        .text_color(theme.text.accent),
                )
                .child(text_col)
                .child(
                    div()
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(remove_btn.render(theme)),
                );

            list = list.child(row);
        }

        let mut open_local_btn = AppButton::new("welcome-open-local")
            .label("Open Local Folder")
            .icon(IconName::Folder)
            .variant(ButtonVariant::Default)
            .align_left()
            .full_width();
        if let Some(ref cb) = on_action {
            let local_cb = Rc::clone(cb);
            open_local_btn = open_local_btn.on_click(move |_, window, cx| {
                local_cb(AppAction::OpenLocalFolder, window, cx);
            });
        }

        let mut open_remote_btn = AppButton::new("welcome-open-remote")
            .label("Open Remote Folder")
            .icon(IconName::Screen)
            .variant(ButtonVariant::Default)
            .align_left()
            .full_width();
        if let Some(ref cb) = on_action {
            let remote_cb = Rc::clone(cb);
            open_remote_btn = open_remote_btn.on_click(move |_, window, cx| {
                remote_cb(AppAction::OpenRemoteServersModal, window, cx);
            });
        }

        card = card
            .child(list)
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(1.0))
                    .w_full()
                    .bg(theme.borders.border_subtle),
            )
            .child(open_local_btn.render(theme))
            .child(open_remote_btn.render(theme));
    } else {
        let mut open_local_btn = AppButton::new("welcome-open-local")
            .label("Open Local Folder")
            .icon(IconName::Folder)
            .variant(ButtonVariant::Default)
            .full_width();
        if let Some(ref cb) = on_action {
            let local_cb = Rc::clone(cb);
            open_local_btn = open_local_btn.on_click(move |_, window, cx| {
                local_cb(AppAction::OpenLocalFolder, window, cx);
            });
        }

        let mut open_remote_btn = AppButton::new("welcome-open-remote")
            .label("Open Remote Folder")
            .icon(IconName::Screen)
            .variant(ButtonVariant::Outline)
            .full_width();
        if let Some(ref cb) = on_action {
            let remote_cb = Rc::clone(cb);
            open_remote_btn = open_remote_btn.on_click(move |_, window, cx| {
                remote_cb(AppAction::OpenRemoteServersModal, window, cx);
            });
        }

        card = card
            .child(open_local_btn.render(theme))
            .child(open_remote_btn.render(theme));
    }

    div()
        .id("uwu-welcome-view")
        .size_full()
        .overflow_y_scroll()
        .bg(theme.surfaces.base)
        .child(
            div()
                .w_full()
                .min_h_full()
                .px(px(24.0))
                .py(px(24.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        .pb(px(12.0))
                        .child(
                            gpui_svg(IconName::Screen)
                                .size(px(36.0))
                                .text_color(theme.text.accent),
                        )
                        .child(
                            div()
                                .text_size(ui_rem(24.0))
                                .text_color(theme.text.primary)
                                .child("Uwu Log"),
                        )
                        .child(
                            div()
                                .text_ui()
                                .text_color(theme.text.muted)
                                .child("High-performance log viewer & workspace monitor"),
                        ),
                )
                .child(card),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use gpui::{size, Context, Render, TestAppContext, VisualContext};
    use std::sync::{Arc, Mutex};
    use uwu_core_workspace::{SourceType, Workspace, WorkspaceLocation};
    use uwu_ui_core::theme::presets;

    #[test]
    fn empty_workspace_store_renders_welcome_cleanly() {
        let store = WorkspaceStore::default();
        assert!(recent_workspace_labels(&store).is_empty());
        let theme = core_theme_to_gpui(&presets::tokyo_night());
        let _el = render_welcome_view(&store, &theme);
        assert_eq!(welcome_quick_actions().len(), 2);
    }

    #[gpui::test]
    fn welcome_recent_list_with_many_long_names_renders_cleanly_at_800x500(
        cx: &mut TestAppContext,
    ) {
        struct WelcomeHost {
            store: WorkspaceStore,
            theme: GpuiTheme,
            actions: Arc<Mutex<Vec<String>>>,
        }

        impl Render for WelcomeHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let actions = Arc::clone(&self.actions);
                let cb: WelcomeActionCallback = Rc::new(move |action, _w, _cx| {
                    if let AppAction::OpenWorkspace(ws) = action {
                        if let Ok(mut guard) = actions.lock() {
                            guard.push(ws.name);
                        }
                    }
                });
                render_welcome_view_interactive(&self.store, &self.theme, Some(cb))
            }
        }

        let mut store = WorkspaceStore::default();
        for i in 0..12 {
            store.recent_workspaces.push(Workspace::new(
                format!(
                    "Very Long Production Microservice Workspace Label Number {i} With Extra Suffix"
                ),
                WorkspaceLocation::local(format!("/tmp/long-workspace-{i}")),
                SourceType::Process,
            ));
        }

        let actions = Arc::new(Mutex::new(Vec::new()));
        let actions_ref = Arc::clone(&actions);
        let (_view, cx) = cx.add_window_view(move |_window, _cx| WelcomeHost {
            store,
            theme: core_theme_to_gpui(&presets::nord_dimmed()),
            actions: actions_ref,
        });
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));
        cx.run_until_parked();

        assert!(actions.lock().expect("actions lock").is_empty());
    }
}
