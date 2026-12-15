//! Pure GPUI Card container primitive.

use crate::theme::{ui_rem, GpuiTheme};
use gpui::{div, AnyElement, FontWeight, IntoElement, ParentElement, Styled};

/// Renders a standard bordered card container backed by [`GpuiTheme`] surface/border tokens.
pub fn render_card(theme: &GpuiTheme, child: AnyElement) -> AnyElement {
    div()
        .w_full()
        .bg(theme.surfaces.base)
        .border_1()
        .border_color(theme.borders.border)
        .rounded(ui_rem(4.0))
        .p(ui_rem(10.0))
        .text_color(theme.text.primary)
        .child(child)
        .into_any_element()
}

/// Renders a titled card container matching the egui `render_card(ui, title, ...)` layout.
pub fn render_titled_card(
    theme: &GpuiTheme,
    title: impl Into<String>,
    child: AnyElement,
) -> AnyElement {
    let inner = div()
        .flex()
        .flex_col()
        .gap(ui_rem(4.0))
        .child(
            div()
                .text_size(ui_rem(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text.accent)
                .child(title.into()),
        )
        .child(child)
        .into_any_element();

    render_card(theme, inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn card_renders_for_dark_and_light_themes() {
        for core_t in [presets::nord_dimmed(), presets::light()] {
            let theme = core_theme_to_gpui(&core_t);
            let _c1 = render_card(&theme, div().child("body").into_any_element());
            let _c2 = render_titled_card(&theme, "Details", div().child("body").into_any_element());
            assert_ne!(theme.surfaces.base, theme.text.accent);
        }
    }
}
