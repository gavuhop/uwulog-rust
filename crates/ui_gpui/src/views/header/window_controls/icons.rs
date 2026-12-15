//! Pure GPUI window control glyph & vector icon helpers.

use super::CaptionButtonType;
use crate::theme::GpuiTheme;
use gpui::{
    div, px, AnyElement, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
};
use uwu_icons::{gpui_svg, IconName};

/// Renders a crisp caption icon for `btn` using `theme.text.muted`.
pub fn render_caption_glyph(btn: CaptionButtonType, theme: &GpuiTheme) -> AnyElement {
    render_caption_glyph_colored(btn, theme.text.muted)
}

/// Renders a crisp caption icon for `btn` in the requested `color`.
pub fn render_caption_glyph_colored(btn: CaptionButtonType, color: Hsla) -> AnyElement {
    match btn {
        CaptionButtonType::Close => gpui_svg(IconName::Close)
            .size(px(11.0))
            .text_color(color)
            .into_any_element(),
        CaptionButtonType::Minimize => gpui_svg(IconName::Dash)
            .size(px(11.0))
            .text_color(color)
            .into_any_element(),
        CaptionButtonType::Maximize => div()
            .w(px(9.0))
            .h(px(9.0))
            .border_1()
            .border_color(color)
            .into_any_element(),
        CaptionButtonType::Restore => div()
            .relative()
            .w(px(10.0))
            .h(px(10.0))
            .child(
                div()
                    .absolute()
                    .right(px(0.0))
                    .top(px(0.0))
                    .w(px(7.0))
                    .h(px(7.0))
                    .border_1()
                    .border_color(color),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .bottom(px(0.0))
                    .w(px(7.0))
                    .h(px(7.0))
                    .border_1()
                    .border_color(color),
            )
            .into_any_element(),
    }
}

/// Renders a crisp caption icon that updates its stroke/fill color to `hover_fg` when its parent
/// caption button group (`group_name`) is hovered.
pub fn render_caption_glyph_hoverable(
    btn: CaptionButtonType,
    fg: Hsla,
    hover_fg: Hsla,
    group_name: SharedString,
) -> AnyElement {
    match btn {
        CaptionButtonType::Close => gpui_svg(IconName::Close)
            .size(px(11.0))
            .text_color(fg)
            .group_hover(group_name, move |style| style.text_color(hover_fg))
            .into_any_element(),
        CaptionButtonType::Minimize => gpui_svg(IconName::Dash)
            .size(px(11.0))
            .text_color(fg)
            .group_hover(group_name, move |style| style.text_color(hover_fg))
            .into_any_element(),
        CaptionButtonType::Maximize => div()
            .w(px(9.0))
            .h(px(9.0))
            .border_1()
            .border_color(fg)
            .group_hover(group_name, move |style| style.border_color(hover_fg))
            .into_any_element(),
        CaptionButtonType::Restore => div()
            .relative()
            .w(px(10.0))
            .h(px(10.0))
            .child(
                div()
                    .absolute()
                    .right(px(0.0))
                    .top(px(0.0))
                    .w(px(7.0))
                    .h(px(7.0))
                    .border_1()
                    .border_color(fg)
                    .group_hover(group_name.clone(), move |style| {
                        style.border_color(hover_fg)
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .bottom(px(0.0))
                    .w(px(7.0))
                    .h(px(7.0))
                    .border_1()
                    .border_color(fg)
                    .group_hover(group_name, move |style| style.border_color(hover_fg)),
            )
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn caption_glyphs_render_for_all_variants() {
        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let all = [
            CaptionButtonType::Minimize,
            CaptionButtonType::Maximize,
            CaptionButtonType::Restore,
            CaptionButtonType::Close,
        ];
        for btn in all {
            let _el = render_caption_glyph(btn, &theme);
            assert!(!btn.tooltip().is_empty());
        }
    }
}
