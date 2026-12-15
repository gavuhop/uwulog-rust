//! Pure GPUI Log Detail Inspector panel (Stage 4).

pub mod fields;
pub mod selection;
pub mod text_box;

use crate::components::ui::card::render_titled_card;
use crate::components::ui::{AppButton, ButtonVariant, IconButton, TabButton};
use crate::theme::{ui_rem, ActiveTheme, StyledTypography};
use crate::GpuiShellRoot;
use fields::{
    render_kv_field_interactive, render_meta_field_interactive, FieldContextMenuOpenCallback,
    OpenFieldContextMenu,
};
use gpui::{
    div, px, App, ClipboardItem, Context, Empty, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, StatefulInteractiveElement, Styled, WeakEntity, Window,
};
use selection::{InspectorSelectionState, SelectableTextContext};
use std::collections::HashMap;
use std::rc::Rc;
use text_box::render_text_box_interactive;
use uwu_core_schema::{LogEvent, StandardField};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::state::ActiveTab;

pub const DETAIL_MIN_WIDTH: f32 = 260.0;
pub const DETAIL_MAX_WIDTH: f32 = 720.0;
pub const DETAIL_DEFAULT_WIDTH: f32 = 380.0;

/// Events emitted by [`DetailInspectorView`] to [`GpuiShellRoot`].
#[derive(Debug, Clone)]
pub enum DetailInspectorEvent {
    Action(AppAction),
    OpenFieldContextMenu(OpenFieldContextMenu),
    ToggleBeauty(bool),
    CopyPayload(String),
    BeginResize(f32),
}

/// Independent GPUI Entity for the Log Detail Inspector panel.
pub struct DetailInspectorView {
    shell: WeakEntity<GpuiShellRoot>,
    focus_handle: FocusHandle,
    selection: InspectorSelectionState,
}

impl DetailInspectorView {
    pub fn new(shell: WeakEntity<GpuiShellRoot>, cx: &mut Context<Self>) -> Self {
        Self {
            shell,
            focus_handle: cx.focus_handle(),
            selection: InspectorSelectionState::default(),
        }
    }

    /// Returns the currently selected manual text slice inside the inspector, if any.
    pub fn selected_text(&self) -> Option<&str> {
        self.selection.selected_text()
    }

    /// Clears any active manual text selection inside the inspector.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.active_item_id().is_some() || self.selection.is_dragging() {
            self.selection.clear();
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn layout_bounds_for(&self, item_id: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
        let layouts = self.selection.layouts();
        let map = layouts.borrow();
        map.get(item_id).map(|layout| layout.bounds())
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.update_pointer_selection(event.position) {
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, _event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.end_pointer_selection() {
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let primary_mod = if cfg!(target_os = "macos") {
            event.keystroke.modifiers.platform
        } else {
            event.keystroke.modifiers.control
        };

        if primary_mod && !event.keystroke.modifiers.alt && key.eq_ignore_ascii_case("c") {
            if let Some(selected) = self.selection.selected_text().map(str::to_string) {
                cx.write_to_clipboard(ClipboardItem::new_string(selected));
                cx.stop_propagation();
            }
            return;
        }

        if primary_mod && !event.keystroke.modifiers.alt && key.eq_ignore_ascii_case("a") {
            if self.selection.select_all_active() {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }

        if key.eq_ignore_ascii_case("escape") && self.selection.selected_text().is_some() {
            let has_open_overlay = self.shell.upgrade().is_some_and(|shell_entity| {
                let shell = shell_entity.read(cx);
                shell.open_field_context_menu().is_some()
                    || shell.open_cell_context_menu().is_some()
                    || shell.overlays().top().is_some()
            });
            if !has_open_overlay {
                self.selection.clear();
                cx.stop_propagation();
                cx.notify();
            }
        }
    }
}

impl EventEmitter<DetailInspectorEvent> for DetailInspectorView {}

impl Focusable for DetailInspectorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DetailInspectorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shell_entity) = self.shell.upgrade() else {
            self.selection.sync_log_id(None);
            return Empty.into_any_element();
        };

        let inspected_log_id = shell_entity
            .read(cx)
            .active_session()
            .and_then(|s| s.view.shared.inspector.selected_log.as_ref().map(|e| e.id));
        self.selection.sync_log_id(inspected_log_id);
        let Some(event_id) = inspected_log_id else {
            return Empty.into_any_element();
        };

        let theme = cx.theme();
        let weak_ctx = cx.entity().downgrade();
        let on_field_context_menu: Option<FieldContextMenuOpenCallback> =
            Some(Rc::new(move |mut menu, _window, cx| {
                let _ = weak_ctx.update(cx, |this, cx| {
                    menu.selected_text = this.selection.selected_text().map(str::to_string);
                    cx.emit(DetailInspectorEvent::OpenFieldContextMenu(menu));
                });
            }));

        let weak_sel = cx.entity().downgrade();
        let active_item_id = self.selection.active_item_id().map(str::to_string);
        let selected_range = active_item_id
            .as_deref()
            .and_then(|id| self.selection.selected_range(id));
        let selectable = SelectableTextContext {
            active_item_id,
            selected_range,
            layouts: self.selection.layouts(),
            on_pointer_down: Rc::new(
                move |item_id, text, position, click_count, shift_held, window, cx| {
                    let _ = weak_sel.update(cx, |this, cx| {
                        window.focus(&this.focus_handle, cx);
                        this.selection.begin_pointer_selection(
                            item_id,
                            text,
                            position,
                            click_count,
                            shift_held,
                        );
                        cx.notify();
                    });
                },
            ),
        };

        // Read shell/session once to build data-driven cards & copy small UI flags,
        // then drop the immutable `cx` borrow so buttons/splitter can use `cx.listener(...)`.
        let (
            panel_width,
            is_highlighted,
            is_query_active,
            is_unfiltered_tab,
            is_json,
            is_beauty,
            payload_text,
            meta_card,
            msg_card,
            collision_banner,
            parsed_fields_card,
            raw_box_el,
        ) = {
            let shell = shell_entity.read(cx);
            let Some(session) = shell.active_session() else {
                return Empty.into_any_element();
            };
            let Some(event) = session.view.shared.inspector.selected_log.as_ref() else {
                return Empty.into_any_element();
            };

            let width_px = shell.last_viewport_width() * session.view.shared.inspector.width_ratio;
            let panel_width = if width_px.is_finite() {
                width_px.clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH)
            } else {
                DETAIL_DEFAULT_WIDTH
            };
            let is_highlighted = session.is_row_highlighted(&event_id);
            let is_query_active = !session.view.search.query.trim().is_empty();
            let is_unfiltered_tab = session.view.active_tab == ActiveTab::Unfiltered;
            let log_color = theme.log_color(event.color);
            let highlighted_terms = &session.view.shared.inspector.highlighted_terms;

            // 1. Metadata Card
            let ts_key = event.semantic_key(StandardField::Timestamp);
            let lvl_key = event.semantic_key(StandardField::Level);
            let mut meta_body =
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(render_meta_field_interactive(
                        ts_key,
                        &event.timestamp,
                        theme.text.primary,
                        highlighted_terms,
                        &theme,
                        on_field_context_menu.clone(),
                        Some(&selectable),
                    ));
            if let Some(lvl_val) = event.get_field_cow(lvl_key) {
                meta_body = meta_body.child(render_meta_field_interactive(
                    lvl_key,
                    &lvl_val,
                    log_color,
                    highlighted_terms,
                    &theme,
                    on_field_context_menu.clone(),
                    Some(&selectable),
                ));
            }
            let meta_card = render_titled_card(&theme, "Metadata", meta_body.into_any_element());

            // 2. Message Card
            let msg_key = event.semantic_key(StandardField::Message);
            let msg_card = render_titled_card(
                &theme,
                "Message",
                render_text_box_interactive(
                    "detail-inspector-msg-box",
                    &event.message,
                    log_color,
                    highlighted_terms,
                    1,
                    240.0,
                    Some(msg_key),
                    false,
                    &theme,
                    on_field_context_menu.clone(),
                    Some(&selectable),
                ),
            );

            // 3. Collision warning banner if applicable
            let colliding_keys: Vec<&str> = event
                .fields
                .keys()
                .filter(|k| session.view.warnings.has_collision_key(k))
                .map(|k| k.as_str())
                .collect();
            let collision_banner = if !colliding_keys.is_empty() {
                let banner_msg = format!(
                    "Key path collision on {}: JSON contained both a literal key and a nested path; showing latest value.",
                    colliding_keys.join(", ")
                );
                Some(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .bg(theme.status.warning_bg)
                        .border_1()
                        .border_color(theme.status.warning)
                        .flex()
                        .items_start()
                        .gap(px(6.0))
                        .child(
                            gpui_svg(IconName::AlertTriangle)
                                .size(px(13.0))
                                .text_color(theme.status.warning)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(ui_rem(12.0))
                                .text_color(theme.status.warning)
                                .child(banner_msg),
                        ),
                )
            } else {
                None
            };

            // 4. Parsed Fields Card
            let custom_fields = extract_parsed_fields(event);
            let parsed_fields_card = if !custom_fields.is_empty() {
                let mut fields_col = div().w_full().flex().flex_col().gap(px(2.0));
                for (key, val) in custom_fields {
                    let is_null = val.is_null();
                    let val_str = match val {
                        serde_json::Value::String(s) => s.clone(),
                        serde_json::Value::Null => "null".to_string(),
                        other => other.to_string(),
                    };
                    fields_col = fields_col.child(render_kv_field_interactive(
                        key,
                        &val_str,
                        is_null,
                        highlighted_terms,
                        &theme,
                        on_field_context_menu.clone(),
                        Some(&selectable),
                    ));
                }
                Some(render_titled_card(
                    &theme,
                    "Parsed Fields",
                    fields_col.into_any_element(),
                ))
            } else {
                None
            };

            // 5. Raw / Pretty Payload text box
            let is_json = !event.fields.is_empty();
            let is_beauty = is_json && session.view.shared.inspector.is_beauty_payload;
            let payload_text = if is_beauty {
                event.beauty_display().into_owned()
            } else {
                event.raw_display().into_owned()
            };
            let raw_box_el = render_text_box_interactive(
                "detail-inspector-raw-box",
                &payload_text,
                theme.text.primary,
                highlighted_terms,
                if is_beauty { 8 } else { 4 },
                560.0,
                None,
                true,
                &theme,
                None,
                Some(&selectable),
            );

            (
                panel_width,
                is_highlighted,
                is_query_active,
                is_unfiltered_tab,
                is_json,
                is_beauty,
                payload_text,
                meta_card,
                msg_card,
                collision_banner,
                parsed_fields_card,
                raw_box_el,
            )
        };

        // Header actions cluster
        let mut header_actions = div().flex().items_center().gap(px(4.0));

        let hl_btn = AppButton::new("detail-highlight-row-btn")
            .label(if is_highlighted {
                "Unhighlight"
            } else {
                "Highlight"
            })
            .small()
            .variant(if is_highlighted {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Default
            })
            .tooltip("Highlight Row")
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(DetailInspectorEvent::Action(AppAction::ToggleRowHighlight(
                    event_id,
                )));
            }));
        header_actions = header_actions.child(hl_btn.render(&theme));

        if is_query_active {
            let (ctx_label, ctx_tooltip) = if is_unfiltered_tab {
                ("Back to main", "Back to Main")
            } else {
                ("View context", "View Raw Context")
            };
            let ctx_btn = AppButton::new("detail-view-context-btn")
                .label(ctx_label)
                .small()
                .variant(ButtonVariant::Default)
                .tooltip(ctx_tooltip)
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(DetailInspectorEvent::Action(AppAction::ViewRawContext));
                }));
            header_actions = header_actions.child(ctx_btn.render(&theme));
        }

        let close_btn = IconButton::new("detail-close-btn", IconName::Close)
            .size(22.0)
            .variant(ButtonVariant::Ghost)
            .tooltip("Close Inspector")
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(DetailInspectorEvent::Action(AppAction::SelectLog(None)));
            }));
        header_actions = header_actions.child(close_btn.render(&theme));

        let header = div()
            .w_full()
            .px(px(10.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(theme.borders.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .text_ui()
                    .text_color(theme.text.accent)
                    .whitespace_nowrap()
                    .child("Log Inspector"),
            )
            .child(header_actions);

        let raw_tab = TabButton::new("detail-payload-raw-tab", "Raw", !is_beauty).on_click(
            cx.listener(|this, _, _, cx| {
                this.selection.clear_item("detail-inspector-raw-box");
                cx.emit(DetailInspectorEvent::ToggleBeauty(false));
            }),
        );

        let beauty_tab = TabButton::new("detail-payload-beauty-tab", "Beauty", is_beauty)
            .enabled(is_json)
            .on_click(cx.listener(|this, _, _, cx| {
                this.selection.clear_item("detail-inspector-raw-box");
                cx.emit(DetailInspectorEvent::ToggleBeauty(true));
            }));

        let copy_label = if is_beauty { "Copy Beauty" } else { "Copy Raw" };
        let copy_text = payload_text;
        let copy_btn = AppButton::new("detail-copy-payload-btn")
            .label(copy_label)
            .icon(IconName::Copy)
            .small()
            .variant(ButtonVariant::Default)
            .tooltip(copy_label)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(DetailInspectorEvent::CopyPayload(copy_text.clone()));
            }));

        let payload_controls = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(raw_tab.render(&theme))
                    .child(beauty_tab.render(&theme)),
            )
            .child(copy_btn.render(&theme));

        let payload_body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(payload_controls)
            .child(raw_box_el);

        let mut scroll_content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(10.0))
            .child(meta_card)
            .child(msg_card);
        if let Some(banner) = collision_banner {
            scroll_content = scroll_content.child(banner);
        }
        if let Some(fields_card) = parsed_fields_card {
            scroll_content = scroll_content.child(fields_card);
        }
        scroll_content = scroll_content.child(render_titled_card(
            &theme,
            "Raw Payload",
            payload_body.into_any_element(),
        ));

        let splitter_hover = theme.borders.border_focused;
        let splitter = div()
            .id("detail-inspector-resize-handle")
            .w(px(4.0))
            .h_full()
            .flex_shrink_0()
            .bg(theme.borders.border_subtle)
            .cursor_col_resize()
            .hover(move |s| s.bg(splitter_hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(DetailInspectorEvent::BeginResize(f32::from(
                        event.position.x,
                    )));
                }),
            );

        let panel = div()
            .id("detail-inspector-panel")
            .w(px(panel_width))
            .flex_shrink_0()
            .h_full()
            .bg(theme.surfaces.mantle)
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(splitter)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(header)
                    .child(
                        div()
                            .id("detail-inspector-scroll-area")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .child(scroll_content),
                    ),
            );

        div()
            .id("detail-inspector-view-root")
            .h_full()
            .flex_shrink_0()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    if this.selection.active_item_id().is_some() || this.selection.is_dragging() {
                        this.selection.clear();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(panel)
            .into_any_element()
    }
}

/// Groups dotted log fields by their first-appearance prefix while preserving natural order
/// of top-level keys and sorting nested keys alphabetically within multi-item dotted clusters.
pub fn cluster_log_fields<'a, V>(fields: Vec<(&'a String, V)>) -> Vec<(&'a String, V)> {
    let mut order_of_prefixes = Vec::new();
    let mut groups: HashMap<&str, Vec<(&'a String, V)>> = HashMap::new();

    for item in fields {
        let prefix = if let Some(dot_idx) = item.0.find('.') {
            &item.0[..dot_idx]
        } else {
            item.0.as_str()
        };

        if !groups.contains_key(prefix) {
            order_of_prefixes.push(prefix);
        }
        groups.entry(prefix).or_default().push(item);
    }

    let mut result = Vec::new();
    for prefix in order_of_prefixes {
        if let Some(mut items) = groups.remove(prefix) {
            if items.len() > 1 && items.iter().any(|(k, _)| k.contains('.')) {
                items.sort_unstable_by(|a, b| a.0.cmp(b.0));
            }
            result.extend(items);
        }
    }
    result
}

/// Extracts custom parsed fields for the Detail Inspector card, excluding only the primary
/// semantic keys rendered in the Metadata and Message cards while preserving explicit nulls.
pub fn extract_parsed_fields(event: &LogEvent) -> Vec<(&String, &serde_json::Value)> {
    let ts_key = event.semantic_key(StandardField::Timestamp);
    let lvl_key = event.semantic_key(StandardField::Level);
    let msg_key = event.semantic_key(StandardField::Message);
    let has_lvl = event.get_field_cow(lvl_key).is_some();

    let custom_fields: Vec<(&String, &serde_json::Value)> = event
        .fields
        .iter()
        .filter(|(k, _)| {
            let s = k.as_str();
            s != ts_key && s != msg_key && !(has_lvl && s == lvl_key)
        })
        .collect();
    cluster_log_fields(custom_fields)
}
