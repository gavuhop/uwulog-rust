//! Root shell layout composition for [`GpuiShellRoot`].

use super::GpuiShellRoot;
use crate::components::autocomplete_popup::render_autocomplete_popup_interactive;
use crate::components::history_popup::render_history_popup_interactive;
use crate::views::{
    render_resize_borders, render_toast_stack_interactive, render_welcome_view_interactive,
    ToastItem, TITLEBAR_HEIGHT,
};
use gpui::{
    div, AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
};
use std::rc::Rc;
use uwu_core_keymap::KeyContext;
use uwu_ui_core::overlay::OverlayLayer;

impl GpuiShellRoot {
    /// Composes the root UI shell: title bar, side-by-side Log Table + Detail Inspector
    /// (or Welcome view), search popups, context menus, modal overlays, toasts, and resize borders.
    pub(super) fn render_shell_body(
        &self,
        is_maximized: bool,
        viewport_size: Option<(f32, f32)>,
        visible_toasts: &[ToastItem],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &self.theme;
        let top_overlay = self.overlays.top();
        let active_session = self.active_session();

        let content = if let Some(session) = active_session {
            let table_focus = self.table_focus_handle(cx);
            let focus_table_click = table_focus.clone();
            let table_el = div()
                .id("shell-table-region")
                .debug_selector(|| "shell-table-region".to_string())
                .key_context(KeyContext::Table.gpui_context_name())
                .size_full()
                .overflow_hidden()
                .track_focus(&table_focus)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.focus(&focus_table_click, cx);
                })
                .child(self.log_table.clone())
                .into_any_element();

            if session.view.shared.inspector.selected_log.is_some() {
                let detail_focus = self.detail_focus_handle(cx);
                let focus_detail_click = detail_focus.clone();
                let detail_region = div()
                    .id("shell-detail-region")
                    .debug_selector(|| "shell-detail-region".to_string())
                    .h_full()
                    .flex_shrink_0()
                    .track_focus(&detail_focus)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.focus(&focus_detail_click, cx);
                    })
                    .child(self.detail_inspector.clone());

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
                    .child(detail_region)
                    .into_any_element()
            } else {
                table_el
            }
        } else {
            let weak_welcome = cx.entity().downgrade();
            render_welcome_view_interactive(
                &self.workspace_store,
                theme,
                Some(Rc::new(move |action, window, cx| {
                    let _ = weak_welcome.update(cx, |shell, cx| {
                        shell.dispatch_action_in_window(action.clone(), Some(window), cx);
                    });
                })),
            )
        };

        let body_slot = div()
            .id("shell-workspace-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    shell.blur_search_in_window(Some(window), cx);
                }),
            )
            .child(content);

        let mut container = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surfaces.base)
            .text_color(theme.text.primary)
            .child(self.title_bar.clone())
            .child(body_slot);

        // Search popups (Autocomplete takes priority over Search History when both could be visible)
        if let Some(session) = active_session {
            if top_overlay.is_none() {
                let anchor = if let Some(bounds) = self.search_input_bounds(cx) {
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

                let show_ac = session.view.search.autocomplete.is_open
                    && !session.view.search.autocomplete.suggestions.is_empty();
                let show_hist = session.view.search.history.is_open;

                if show_ac {
                    let weak_ac_select = cx.entity().downgrade();
                    let weak_ac_hover = cx.entity().downgrade();
                    let weak_popup_dismiss = cx.entity().downgrade();
                    if let Some(ac_popup) = render_autocomplete_popup_interactive(
                        session,
                        theme,
                        anchor,
                        viewport_size,
                        Some(Rc::new(move |idx, _item, window, cx| {
                            let _ = weak_ac_select.update(cx, |shell, cx| {
                                shell.apply_autocomplete_selection_in_window(idx, Some(window), cx);
                            });
                        })),
                        Some(Rc::new(move |idx, _window, cx| {
                            let _ = weak_ac_hover.update(cx, |shell, cx| {
                                shell.set_autocomplete_hovered_index(idx, cx);
                            });
                        })),
                        Some(Rc::new(move |_window, cx| {
                            let _ = weak_popup_dismiss.update(cx, |shell, cx| {
                                shell.dismiss_search_popups(cx);
                                shell.blur_search(cx);
                            });
                        })),
                        Some(&self.autocomplete_scroll_handle),
                    ) {
                        container = container.child(ac_popup);
                    }
                } else if show_hist {
                    let weak_hist_select = cx.entity().downgrade();
                    let weak_hist_clear = cx.entity().downgrade();
                    let weak_popup_dismiss = cx.entity().downgrade();
                    if let Some(history_popup) = render_history_popup_interactive(
                        session,
                        theme,
                        anchor,
                        viewport_size,
                        Some(Rc::new(move |query, _window, cx| {
                            let _ = weak_hist_select.update(cx, |shell, cx| {
                                shell.apply_history_selection(query.clone(), cx);
                            });
                        })),
                        Some(Rc::new(move |_window, cx| {
                            let _ = weak_hist_clear.update(cx, |shell, cx| {
                                shell.clear_search_history(cx);
                            });
                        })),
                        Some(Rc::new(move |_window, cx| {
                            let _ = weak_popup_dismiss.update(cx, |shell, cx| {
                                shell.dismiss_search_popups(cx);
                                shell.blur_search(cx);
                            });
                        })),
                    ) {
                        container = container.child(history_popup);
                    }
                }
            }
        }

        if top_overlay.is_none() {
            if let Some(cell_menu) = self.render_cell_menu_overlay(viewport_size, cx) {
                container = container.child(cell_menu);
            }
            if let Some(field_menu) = self.render_field_menu_overlay(viewport_size, cx) {
                container = container.child(field_menu);
            }
        }

        if let Some(layer) = top_overlay {
            let overlay_ctx = match layer {
                OverlayLayer::RemoteServersModal => KeyContext::RemoteServers,
                _ => KeyContext::Modal,
            };
            let mut modal_region = div()
                .id("shell-modal-region")
                .absolute()
                .inset_0()
                .key_context(overlay_ctx.gpui_context_name())
                .track_focus(&self.modal_focus_handle);
            if let Some(overlay_el) = self.render_overlay_content(viewport_size, cx) {
                modal_region = modal_region.child(overlay_el);
            }
            container = container.child(modal_region);
        }

        if !visible_toasts.is_empty() {
            let weak_toast_action = cx.entity().downgrade();
            let weak_toast_dismiss = cx.entity().downgrade();
            container = container.child(render_toast_stack_interactive(
                visible_toasts,
                theme,
                Some(Rc::new(move |action, window, cx| {
                    let _ = weak_toast_action.update(cx, |shell, cx| {
                        shell.dispatch_action_in_window(action.clone(), Some(window), cx);
                    });
                })),
                Some(Rc::new(move |id, dismiss, _window, cx| {
                    let _ = weak_toast_dismiss.update(cx, |shell, cx| {
                        shell.dismiss_toast(id, dismiss.clone(), cx);
                    });
                })),
            ));
        }

        for zone in render_resize_borders(self.platform, is_maximized) {
            container = container.child(zone);
        }

        container.into_any_element()
    }
}
