//! Pure GPUI Card container primitive.

use crate::components::ui::{Label, LabelColor, LineHeightStyle};
use crate::theme::{theme_from_cx, ui_rem, GpuiTheme};
use gpui::{div, AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window};

/// Pure GPUI Card container component (`RenderOnce` + explicit theme support).
#[derive(IntoElement)]
pub struct Card {
    title: Option<String>,
    child: AnyElement,
    theme: Option<GpuiTheme>,
    flex_fill: bool,
}

impl Card {
    /// Creates a new card wrapping `child`.
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            title: None,
            child: child.into_any_element(),
            theme: None,
            flex_fill: false,
        }
    }

    /// Sets an optional card title rendered above `child`.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Allows the card and its inner container to shrink within a height-constrained flex parent
    /// (e.g. a modal body containing a scrollable list).
    pub fn flex_fill(mut self) -> Self {
        self.flex_fill = true;
        self
    }

    /// Overrides the theme used when rendering via [`RenderOnce`].
    pub fn theme(mut self, theme: GpuiTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Renders this card with an explicit [`GpuiTheme`].
    pub fn render_with_theme(self, theme: &GpuiTheme) -> AnyElement {
        if self.flex_fill {
            let content = if let Some(title) = self.title {
                div()
                    .flex_shrink(1.0)
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(ui_rem(4.0))
                    .child(
                        div().flex_shrink_0().child(
                            Label::new(title)
                                .color(LabelColor::Accent)
                                .line_height_style(LineHeightStyle::UiLabel),
                        ),
                    )
                    .child(self.child)
                    .into_any_element()
            } else {
                self.child
            };

            return div()
                .w_full()
                .flex_shrink(1.0)
                .min_h_0()
                .flex()
                .flex_col()
                .bg(theme.surfaces.base)
                .border_1()
                .border_color(theme.borders.border_subtle)
                .rounded(ui_rem(6.0))
                .p(ui_rem(10.0))
                .text_color(theme.text.primary)
                .child(content)
                .into_any_element();
        }

        if let Some(title) = self.title {
            render_titled_card(theme, title, self.child)
        } else {
            render_card(theme, self.child)
        }
    }

    /// Renders this card into a pure GPUI [`AnyElement`].
    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        self.render_with_theme(theme)
    }
}

impl RenderOnce for Card {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.take().unwrap_or_else(|| theme_from_cx(cx));
        self.render_with_theme(&theme)
    }
}

/// Renders a standard bordered card container backed by [`GpuiTheme`] surface/border tokens.
pub fn render_card(theme: &GpuiTheme, child: AnyElement) -> AnyElement {
    div()
        .w_full()
        .bg(theme.surfaces.base)
        .border_1()
        .border_color(theme.borders.border_subtle)
        .rounded(ui_rem(6.0))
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
            Label::new(title.into())
                .color(LabelColor::Accent)
                .line_height_style(LineHeightStyle::UiLabel),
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

    #[gpui::test]
    async fn card_render_once_with_global_theme(cx: &mut gpui::TestAppContext) {
        use crate::components::ui::v_flex;
        use crate::theme::{theme_from_cx, GlobalGpuiTheme};
        use gpui::{Context, Hsla, Render};
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        struct CardHost {
            rendered: Arc<AtomicBool>,
            expected_base: Hsla,
        }
        impl Render for CardHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                assert_eq!(theme_from_cx(cx).surfaces.base, self.expected_base);
                self.rendered.store(true, Ordering::SeqCst);
                v_flex()
                    .child(Card::new(div().child("plain")))
                    .child(Card::new(div().child("titled")).title("Details"))
            }
        }

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let expected_base = theme.surfaces.base;
        let rendered = Arc::new(AtomicBool::new(false));
        let rendered_flag = Arc::clone(&rendered);
        cx.update(|cx| cx.set_global(GlobalGpuiTheme(theme)));
        let (_view, cx) = cx.add_window_view(move |_window, _cx| CardHost {
            rendered: rendered_flag,
            expected_base,
        });
        cx.run_until_parked();
        assert!(rendered.load(Ordering::SeqCst));
    }
}
