//! Pure GPUI Detail Inspector multiline message & payload text box (Stage 4).

use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use crate::views::detail::fields::{
    render_selectable_highlighted_text, FieldContextMenuOpenCallback, OpenFieldContextMenu,
};
use crate::views::detail::selection::SelectableTextContext;
use gpui::{
    div, px, AnyElement, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};
use std::collections::HashSet;

const LINE_HEIGHT_PX: f32 = 21.0;
const DEFAULT_MAX_HEIGHT_PX: f32 = 240.0;

/// Renders a multiline scrollable message box with ANSI parsing/rendering.
pub fn render_text_box(text: &str, theme: &GpuiTheme) -> AnyElement {
    let empty_terms = HashSet::new();
    render_text_box_interactive(
        "detail-text-box",
        text,
        theme.text.primary,
        &empty_terms,
        3,
        DEFAULT_MAX_HEIGHT_PX,
        None,
        true,
        theme,
        None,
        None,
    )
}

/// Renders an interactive multiline scrollable text box with ANSI color rendering,
/// term highlighting, manual multiline text selection, and right-click context menu support.
///
/// When `framed` is `true`, renders an inset surface box (`crust` background + border),
/// suitable for Raw/Beauty payload code blocks. When `false`, blends directly with the
/// parent card background.
#[allow(clippy::too_many_arguments)]
pub fn render_text_box_interactive(
    id: impl Into<String>,
    text: &str,
    default_color: Hsla,
    highlighted_terms: &HashSet<String>,
    min_rows: usize,
    max_height_px: f32,
    field_name: Option<&str>,
    framed: bool,
    theme: &GpuiTheme,
    on_context_menu: Option<FieldContextMenuOpenCallback>,
    selectable: Option<&SelectableTextContext>,
) -> AnyElement {
    let id_str = id.into();
    let min_height = (min_rows.max(1) as f32) * LINE_HEIGHT_PX + if framed { 12.0 } else { 0.0 };
    let max_height = max_height_px.max(min_height);

    let body = if text.is_empty() {
        div()
            .w_full()
            .text_size(ui_rem(12.0))
            .text_color(theme.text.muted)
            .child("(empty)")
            .into_any_element()
    } else {
        div()
            .w_full()
            .min_h(px(LINE_HEIGHT_PX))
            .text_size(ui_rem(14.0))
            .line_height(gpui::relative(1.5))
            .text_color(default_color)
            .child(render_selectable_highlighted_text(
                Some(id_str.as_str()),
                text,
                default_color,
                highlighted_terms,
                theme,
                selectable,
                true,
            ))
            .into_any_element()
    };

    let mut container = div()
        .id(SharedString::from(id_str))
        .w_full()
        .max_h(ui_rem(max_height))
        .overflow_y_scroll()
        .font_buffer()
        .child(body);

    if framed {
        container = container
            .min_h(ui_rem(min_height))
            .bg(theme.surfaces.crust)
            .border_1()
            .border_color(theme.borders.border_subtle)
            .rounded(px(4.0))
            .p(px(8.0));
    } else {
        container = container.px(px(4.0)).py(px(2.0));
    }

    if let (Some(f_name), Some(cb)) = (field_name, on_context_menu) {
        let key_owned = f_name.to_string();
        let val_owned = text.to_string();
        container = container.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            cb(
                OpenFieldContextMenu {
                    key: key_owned.clone(),
                    value: val_owned.clone(),
                    selected_text: None,
                    anchor_x: f32::from(event.position.x),
                    anchor_y: f32::from(event.position.y),
                },
                window,
                cx,
            );
        });
    }

    container.into_any_element()
}
