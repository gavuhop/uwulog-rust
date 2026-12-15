//! Pure GPUI native `Tooltip` component styled strictly with [`GpuiTheme`] tokens.

use crate::components::ui::v_flex;
use crate::theme::{theme_from_cx, GpuiTheme, StyledTypography};
use gpui::{
    div, px, AnyElement, AnyView, App, AppContext, Context, IntoElement, ParentElement, Render,
    RenderOnce, SharedString, Styled, Window,
};

/// Native GPUI tooltip displaying primary text and optional secondary metadata.
#[derive(Clone, IntoElement)]
pub struct Tooltip {
    text: SharedString,
    meta: Option<SharedString>,
}

impl Tooltip {
    /// Creates a new tooltip with primary text.
    pub fn text(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            meta: None,
        }
    }

    /// Attaches optional secondary metadata (e.g. keyboard shortcut hint).
    pub fn meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// Renders this tooltip using an explicit [`GpuiTheme`].
    pub fn render_with_theme(self, theme: &GpuiTheme) -> AnyElement {
        let mut content = v_flex()
            .gap(px(2.0))
            .bg(theme.surfaces.mantle)
            .border_1()
            .border_color(theme.borders.border)
            .rounded(px(6.0))
            .px(px(8.0))
            .py(px(4.0))
            .shadow_md()
            .font_ui()
            .text_ui_sm()
            .text_color(theme.text.primary)
            .max_w(px(420.0))
            .child(div().child(self.text));

        if let Some(meta) = self.meta {
            content = content.child(div().text_ui_sm().text_color(theme.text.muted).child(meta));
        }

        // Offset slightly from the mouse cursor so the tooltip never sits directly under the pointer.
        div()
            .pl(px(8.0))
            .pt(px(10.0))
            .child(content)
            .into_any_element()
    }
}

impl RenderOnce for Tooltip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        self.render_with_theme(&theme)
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        self.clone().render_with_theme(&theme)
    }
}

/// Returns a GPUI `.tooltip(...)` builder closure that constructs a [`Tooltip`] view.
pub fn tooltip_view(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tooltip::text(text.clone())).into()
}

/// Returns a GPUI `.tooltip(...)` builder closure with primary text and secondary metadata.
pub fn tooltip_with_meta_view(
    text: impl Into<SharedString>,
    meta: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    let meta = meta.into();
    move |_, cx| {
        cx.new(|_| Tooltip::text(text.clone()).meta(meta.clone()))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn tooltip_renders_with_and_without_meta() {
        for core_t in [presets::nord_dimmed(), presets::light()] {
            let theme = core_theme_to_gpui(&core_t);
            let _plain = Tooltip::text("Toggle Columns").render_with_theme(&theme);
            let _with_meta = Tooltip::text("Toggle Columns")
                .meta("Alt+C")
                .render_with_theme(&theme);
            assert_ne!(theme.surfaces.mantle, theme.text.primary);
        }
    }

    #[gpui::test]
    async fn tooltip_render_once_and_view_with_global_theme(cx: &mut gpui::TestAppContext) {
        use crate::theme::GlobalGpuiTheme;
        use gpui::Hsla;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let expected_mantle: Hsla = theme.surfaces.mantle;
        let rendered = Arc::new(AtomicBool::new(false));
        let rendered_flag = Arc::clone(&rendered);
        cx.update(|cx| cx.set_global(GlobalGpuiTheme(theme)));

        struct TooltipHost {
            rendered: Arc<AtomicBool>,
            expected_mantle: Hsla,
        }
        impl Render for TooltipHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                assert_eq!(theme_from_cx(cx).surfaces.mantle, self.expected_mantle);
                self.rendered.store(true, Ordering::SeqCst);
                Tooltip::text("Main Menu").meta("Ctrl+M")
            }
        }

        let (_view, cx) = cx.add_window_view(move |_window, _cx| TooltipHost {
            rendered: rendered_flag,
            expected_mantle,
        });
        cx.run_until_parked();
        assert!(rendered.load(Ordering::SeqCst));
    }
}
