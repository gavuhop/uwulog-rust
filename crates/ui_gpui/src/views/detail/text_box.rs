//! Pure GPUI Detail Inspector multiline message & payload text box (Stage 4).

use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use crate::views::detail::fields::{
    render_highlighted_text_inline, FieldContextMenuOpenCallback, OpenFieldContextMenu,
};
use gpui::{
    div, px, AnyElement, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};
use std::collections::HashSet;

const LINE_HEIGHT_PX: f32 = 21.0;

/// Renders a multiline scrollable message box with ANSI parsing/rendering.
pub fn render_text_box(text: &str, theme: &GpuiTheme) -> AnyElement {
    let empty_terms = HashSet::new();
    render_text_box_interactive(
        "detail-text-box",
        text,
        theme.text.primary,
        &empty_terms,
        3,
        None,
        theme,
        None,
    )
}

/// Renders an interactive multiline scrollable text box with ANSI color rendering,
/// term highlighting, and right-click context menu support.
#[allow(clippy::too_many_arguments)]
pub fn render_text_box_interactive(
    id: impl Into<String>,
    text: &str,
    default_color: Hsla,
    highlighted_terms: &HashSet<String>,
    min_rows: usize,
    field_name: Option<&str>,
    theme: &GpuiTheme,
    on_context_menu: Option<FieldContextMenuOpenCallback>,
) -> AnyElement {
    let min_height = (min_rows.max(1) as f32) * LINE_HEIGHT_PX + 12.0;
    let max_height = 240.0_f32.max(min_height);

    let mut lines_col = div().w_full().flex().flex_col().gap(px(2.0));
    if text.is_empty() {
        lines_col = lines_col.child(
            div()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.muted)
                .child("(empty)"),
        );
    } else {
        for (line_idx, line) in text.split('\n').enumerate() {
            let clean_line = line.strip_suffix('\r').unwrap_or(line);
            let line_el = if clean_line.is_empty() {
                div().h(px(LINE_HEIGHT_PX)).into_any_element()
            } else {
                div()
                    .id(SharedString::from(format!("detail-tb-line-{line_idx}")))
                    .w_full()
                    .min_h(px(LINE_HEIGHT_PX))
                    .text_size(ui_rem(14.0))
                    .line_height(gpui::relative(1.5))
                    .text_color(default_color)
                    .child(render_highlighted_text_inline(
                        clean_line,
                        default_color,
                        highlighted_terms,
                        theme,
                    ))
                    .into_any_element()
            };
            lines_col = lines_col.child(line_el);
        }
    }

    let mut container = div()
        .id(SharedString::from(id.into()))
        .w_full()
        .min_h(px(min_height))
        .max_h(px(max_height))
        .overflow_y_scroll()
        .bg(theme.surfaces.crust)
        .border_1()
        .border_color(theme.borders.border_subtle)
        .rounded(px(4.0))
        .p(px(8.0))
        .font_buffer()
        .child(lines_col);

    if let (Some(f_name), Some(cb)) = (field_name, on_context_menu) {
        let key_owned = f_name.to_string();
        let val_owned = text.to_string();
        container = container.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            cb(
                OpenFieldContextMenu {
                    key: key_owned.clone(),
                    value: val_owned.clone(),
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
