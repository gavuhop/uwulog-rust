//! Pure GPUI Log Detail Inspector panel (Stage 4).

pub mod fields;
pub mod selection;
pub mod text_box;

use crate::components::ui::card::render_titled_card;
use crate::components::ui::{AppButton, ButtonVariant, IconButton, TabButton};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use crate::GpuiShellRoot;
use fields::{
    render_kv_field_interactive, render_meta_field_interactive, FieldContextMenuOpenCallback,
    OpenFieldContextMenu,
};
use gpui::{
    div, px, AnyElement, App, ClipboardItem, Context, Empty, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, WeakEntity, Window,
};
use selection::{InspectorSelectionState, SelectableTextContext};
use std::collections::HashMap;
use std::rc::Rc;
use text_box::render_text_box_interactive;
use uwu_core_schema::{LogEvent, StandardField};
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::ActiveTab;

pub const DETAIL_MIN_WIDTH: f32 = 260.0;
pub const DETAIL_MAX_WIDTH: f32 = 720.0;
pub const DETAIL_DEFAULT_WIDTH: f32 = 380.0;

/// Callback invoked when the Detail Inspector dispatches an [`AppAction`].
pub type DetailActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when toggling Raw vs Beauty payload mode in the Detail Inspector.
pub type DetailBeautyToggleCallback = Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;
/// Callback invoked when copying raw/beauty payload text to the clipboard.
pub type DetailCopyPayloadCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callback invoked when dragging the left resize splitter of the Detail Inspector.
pub type DetailResizeStartCallback = Rc<dyn Fn(f32, &mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_detail_interactive`].
#[derive(Default)]
pub struct DetailCallbacks {
    pub on_action: Option<DetailActionCallback>,
    pub on_field_context_menu: Option<FieldContextMenuOpenCallback>,
    pub on_toggle_beauty: Option<DetailBeautyToggleCallback>,
    pub on_copy_payload: Option<DetailCopyPayloadCallback>,
    pub on_resize_start: Option<DetailResizeStartCallback>,
    pub selectable: Option<SelectableTextContext>,
}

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
        let shell = shell_entity.read(cx);
        let Some(session) = shell.active_session() else {
            self.selection.sync_log_id(None);
            return Empty.into_any_element();
        };
        let inspected_log_id = session
            .view
            .shared
            .inspector
            .selected_log
            .as_ref()
            .map(|e| e.id);
        self.selection.sync_log_id(inspected_log_id);
        if inspected_log_id.is_none() {
            return Empty.into_any_element();
        }

        let panel_width = (shell.last_viewport_width() * session.view.shared.inspector.width_ratio)
            .clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH);
        let theme = shell.theme();

        let weak_act = cx.entity().downgrade();
        let weak_ctx = cx.entity().downgrade();
        let weak_beauty = cx.entity().downgrade();
        let weak_copy = cx.entity().downgrade();
        let weak_resize = cx.entity().downgrade();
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

        let Some(content) = render_detail_interactive(
            session,
            panel_width,
            theme,
            DetailCallbacks {
                on_action: Some(Rc::new(move |action, _window, cx| {
                    let _ = weak_act.update(cx, |_, cx| {
                        cx.emit(DetailInspectorEvent::Action(action));
                    });
                })),
                on_field_context_menu: Some(Rc::new(move |mut menu, _window, cx| {
                    let _ = weak_ctx.update(cx, |this, cx| {
                        menu.selected_text = this.selection.selected_text().map(str::to_string);
                        cx.emit(DetailInspectorEvent::OpenFieldContextMenu(menu));
                    });
                })),
                on_toggle_beauty: Some(Rc::new(move |beauty, _window, cx| {
                    let _ = weak_beauty.update(cx, |this, cx| {
                        this.selection.clear_item("detail-inspector-raw-box");
                        cx.emit(DetailInspectorEvent::ToggleBeauty(beauty));
                    });
                })),
                on_copy_payload: Some(Rc::new(move |payload, _window, cx| {
                    let _ = weak_copy.update(cx, |_, cx| {
                        cx.emit(DetailInspectorEvent::CopyPayload(payload));
                    });
                })),
                on_resize_start: Some(Rc::new(move |px_x, _window, cx| {
                    let _ = weak_resize.update(cx, |_, cx| {
                        cx.emit(DetailInspectorEvent::BeginResize(px_x));
                    });
                })),
                selectable: Some(selectable),
            },
        ) else {
            return Empty.into_any_element();
        };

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
            .child(content)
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

/// Renders the stateless Log Detail Inspector panel when `session` has a selected log event.
/// Returns `None` when no log event is selected.
pub fn render_detail(session: &GuiSession, theme: &GpuiTheme) -> Option<AnyElement> {
    render_detail_interactive(
        session,
        DETAIL_DEFAULT_WIDTH,
        theme,
        DetailCallbacks::default(),
    )
}

/// Renders the interactive right-hand Log Detail Inspector panel with resize splitter,
/// Metadata card, Message card, Parsed Fields card, Raw/Beauty Payload card, and field menus.
pub fn render_detail_interactive(
    session: &GuiSession,
    width_px: f32,
    theme: &GpuiTheme,
    callbacks: DetailCallbacks,
) -> Option<AnyElement> {
    let event = session.view.shared.inspector.selected_log.as_ref()?;
    let event_id = event.id;
    let is_highlighted = session.is_row_highlighted(&event_id);
    let is_query_active = !session.view.search.query.trim().is_empty();
    let is_unfiltered_tab = session.view.active_tab == ActiveTab::Unfiltered;
    let log_color = theme.log_color(event.color);
    let highlighted_terms = &session.view.shared.inspector.highlighted_terms;
    let panel_width = if width_px.is_finite() {
        width_px.clamp(DETAIL_MIN_WIDTH, DETAIL_MAX_WIDTH)
    } else {
        DETAIL_DEFAULT_WIDTH
    };

    // Header actions cluster
    let mut header_actions = div().flex().items_center().gap(px(4.0));

    let hl_label = if is_highlighted {
        "Unhighlight"
    } else {
        "Highlight"
    };
    let mut hl_btn = AppButton::new("detail-highlight-row-btn")
        .label(hl_label)
        .small()
        .variant(if is_highlighted {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Default
        })
        .tooltip("Highlight Row");
    if let Some(ref cb) = callbacks.on_action {
        let cb = Rc::clone(cb);
        hl_btn = hl_btn.on_click(move |_, window, cx| {
            cb(AppAction::ToggleRowHighlight(event_id), window, cx);
        });
    }
    header_actions = header_actions.child(hl_btn.render(theme));

    if is_query_active {
        let (ctx_label, ctx_tooltip) = if is_unfiltered_tab {
            ("Back to main", "Back to Main")
        } else {
            ("View context", "View Raw Context")
        };
        let mut ctx_btn = AppButton::new("detail-view-context-btn")
            .label(ctx_label)
            .small()
            .variant(ButtonVariant::Default)
            .tooltip(ctx_tooltip);
        if let Some(ref cb) = callbacks.on_action {
            let cb = Rc::clone(cb);
            ctx_btn = ctx_btn.on_click(move |_, window, cx| {
                cb(AppAction::ViewRawContext, window, cx);
            });
        }
        header_actions = header_actions.child(ctx_btn.render(theme));
    }

    let mut close_btn = IconButton::new("detail-close-btn", IconName::Close)
        .size(22.0)
        .variant(ButtonVariant::Ghost)
        .tooltip("Close Inspector");
    if let Some(ref cb) = callbacks.on_action {
        let cb = Rc::clone(cb);
        close_btn = close_btn.on_click(move |_, window, cx| {
            cb(AppAction::SelectLog(None), window, cx);
        });
    }
    header_actions = header_actions.child(close_btn.render(theme));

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

    // 1. Metadata Card
    let selectable = callbacks.selectable.as_ref();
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
                theme,
                callbacks.on_field_context_menu.clone(),
                selectable,
            ));
    if let Some(lvl_val) = event.get_field_cow(lvl_key) {
        meta_body = meta_body.child(render_meta_field_interactive(
            lvl_key,
            &lvl_val,
            log_color,
            highlighted_terms,
            theme,
            callbacks.on_field_context_menu.clone(),
            selectable,
        ));
    }
    let meta_card = render_titled_card(theme, "Metadata", meta_body.into_any_element());

    // 2. Message Card
    let msg_key = event.semantic_key(StandardField::Message);
    let msg_card = render_titled_card(
        theme,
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
            theme,
            callbacks.on_field_context_menu.clone(),
            selectable,
        ),
    );

    let mut scroll_content = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(10.0))
        .child(meta_card)
        .child(msg_card);

    // 3. Collision warning banner if applicable
    let colliding_keys: Vec<&str> = event
        .fields
        .keys()
        .filter(|k| session.view.warnings.has_collision_key(k))
        .map(|k| k.as_str())
        .collect();
    if !colliding_keys.is_empty() {
        let banner_msg = format!(
            "Key path collision on {}: JSON contained both a literal key and a nested path; showing latest value.",
            colliding_keys.join(", ")
        );
        scroll_content = scroll_content.child(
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
        );
    }

    // 4. Parsed Fields Card
    let custom_fields = extract_parsed_fields(event);
    if !custom_fields.is_empty() {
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
                theme,
                callbacks.on_field_context_menu.clone(),
                selectable,
            ));
        }
        scroll_content = scroll_content.child(render_titled_card(
            theme,
            "Parsed Fields",
            fields_col.into_any_element(),
        ));
    }

    // 5. Raw / Pretty Payload Card
    let is_json = !event.fields.is_empty();
    let is_beauty = is_json && session.view.shared.inspector.is_beauty_payload;
    let payload_text = if is_beauty {
        event.beauty_display().into_owned()
    } else {
        event.raw_display().into_owned()
    };

    let mut raw_tab = TabButton::new("detail-payload-raw-tab", "Raw", !is_beauty);
    if let Some(ref toggle_cb) = callbacks.on_toggle_beauty {
        let cb = Rc::clone(toggle_cb);
        raw_tab = raw_tab.on_click(move |_, window, cx| {
            cb(false, window, cx);
        });
    }

    let mut beauty_tab =
        TabButton::new("detail-payload-beauty-tab", "Beauty", is_beauty).enabled(is_json);
    if let Some(ref toggle_cb) = callbacks.on_toggle_beauty {
        let cb = Rc::clone(toggle_cb);
        beauty_tab = beauty_tab.on_click(move |_, window, cx| {
            cb(true, window, cx);
        });
    }

    let copy_label = if is_beauty { "Copy Beauty" } else { "Copy Raw" };
    let mut copy_btn = AppButton::new("detail-copy-payload-btn")
        .label(copy_label)
        .icon(IconName::Copy)
        .small()
        .variant(ButtonVariant::Default)
        .tooltip(copy_label);
    if let Some(ref copy_cb) = callbacks.on_copy_payload {
        let cb = Rc::clone(copy_cb);
        let copy_text = payload_text.clone();
        copy_btn = copy_btn.on_click(move |_, window, cx| {
            cb(copy_text.clone(), window, cx);
        });
    }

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
                .child(raw_tab.render(theme))
                .child(beauty_tab.render(theme)),
        )
        .child(copy_btn.render(theme));

    let payload_body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(payload_controls)
        .child(render_text_box_interactive(
            "detail-inspector-raw-box",
            &payload_text,
            theme.text.primary,
            highlighted_terms,
            if is_beauty { 8 } else { 4 },
            560.0,
            None,
            true,
            theme,
            None,
            selectable,
        ));

    scroll_content = scroll_content.child(render_titled_card(
        theme,
        "Raw Payload",
        payload_body.into_any_element(),
    ));

    // Left resize splitter handle
    let splitter_hover = theme.borders.border_focused;
    let mut splitter = div()
        .id("detail-inspector-resize-handle")
        .w(px(4.0))
        .h_full()
        .flex_shrink_0()
        .bg(theme.borders.border_subtle)
        .cursor_col_resize()
        .hover(move |s| s.bg(splitter_hover));
    if let Some(resize_cb) = callbacks.on_resize_start {
        splitter = splitter.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            resize_cb(f32::from(event.position.x), window, cx);
        });
    }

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

    Some(panel.into_any_element())
}
