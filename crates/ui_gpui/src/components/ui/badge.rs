//! Pure GPUI pill badge component (`CountBadge`).

use crate::components::ui::tooltip::tooltip_view;
use crate::theme::{theme_from_cx, ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    div, px, transparent_black, AnyElement, App, Hsla, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};
use uwu_icons::{gpui_svg, IconName};

/// Compact pill badge displaying numeric counters, optional icon, and status dot.
#[derive(IntoElement)]
pub struct CountBadge {
    pub text: String,
    pub icon: Option<IconName>,
    pub status_dot: Option<Hsla>,
    pub text_color: Option<Hsla>,
    pub bg_color: Option<Hsla>,
    pub framed: bool,
    id: Option<String>,
    tooltip: Option<SharedString>,
    theme: Option<GpuiTheme>,
}

impl CountBadge {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            icon: None,
            status_dot: None,
            text_color: None,
            bg_color: None,
            framed: true,
            id: None,
            tooltip: None,
            theme: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn status_dot(mut self, color: Hsla) -> Self {
        self.status_dot = Some(color);
        self
    }

    pub fn flat(mut self) -> Self {
        self.framed = false;
        self
    }

    pub fn text_color(mut self, color: Hsla) -> Self {
        self.text_color = Some(color);
        self
    }

    pub fn bg_color(mut self, color: Hsla) -> Self {
        self.bg_color = Some(color);
        self
    }

    /// Sets an explicit GPUI element ID (used when attaching interactive tooltips).
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Attaches a native GPUI tooltip to this badge.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// Overrides the theme used when rendering via [`RenderOnce`].
    pub fn theme(mut self, theme: GpuiTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Resolves `(background, foreground)` strictly from overrides or `theme` tokens.
    #[inline]
    pub fn resolved_colors(&self, theme: &GpuiTheme) -> (Hsla, Hsla) {
        let bg = if self.framed {
            self.bg_color.unwrap_or(theme.surfaces.surface0)
        } else {
            transparent_black()
        };
        let fg = self.text_color.unwrap_or(theme.text.muted);
        (bg, fg)
    }

    /// Renders this pill badge into a pure GPUI [`AnyElement`].
    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        self.render_with_theme(theme)
    }

    /// Renders this pill badge with an explicit [`GpuiTheme`].
    pub fn render_with_theme(self, theme: &GpuiTheme) -> AnyElement {
        let (bg, fg) = self.resolved_colors(theme);
        let padding_x = if self.framed { 7.0 } else { 4.0 };

        let mut el = div()
            .h(ui_rem(24.0))
            .px(ui_rem(padding_x))
            .rounded(ui_rem(4.0))
            .flex()
            .items_center()
            .gap(ui_rem(4.0))
            .bg(bg)
            .text_color(fg)
            .text_ui_sm()
            .ui_label_line_height();

        if self.framed {
            el = el.border_1().border_color(theme.surfaces.surface1);
        }

        if let Some(icon) = self.icon {
            let mut icon_wrap = div()
                .relative()
                .w(ui_rem(12.0))
                .h(ui_rem(12.0))
                .flex()
                .items_center()
                .justify_center()
                .child(gpui_svg(icon).size(ui_rem(12.0)).text_color(fg));

            if let Some(dot_color) = self.status_dot {
                let knockout = if self.framed {
                    bg
                } else {
                    theme.surfaces.mantle
                };
                icon_wrap = icon_wrap.child(
                    div()
                        .absolute()
                        .right(px(-1.0))
                        .bottom(px(-1.0))
                        .w(ui_rem(6.0))
                        .h(ui_rem(6.0))
                        .rounded_full()
                        .bg(knockout)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(ui_rem(4.0))
                                .h(ui_rem(4.0))
                                .rounded_full()
                                .bg(dot_color),
                        ),
                );
            }
            el = el.child(icon_wrap);
        } else if let Some(dot_color) = self.status_dot {
            el = el.child(
                div()
                    .w(ui_rem(6.0))
                    .h(ui_rem(6.0))
                    .rounded_full()
                    .bg(dot_color),
            );
        }

        let el = el.child(div().child(self.text.clone()));
        if let Some(tip) = self.tooltip {
            let badge_id = SharedString::from(
                self.id
                    .unwrap_or_else(|| format!("count-badge-{}", self.text)),
            );
            el.id(badge_id)
                .tooltip(tooltip_view(tip))
                .into_any_element()
        } else {
            el.into_any_element()
        }
    }
}

impl RenderOnce for CountBadge {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.take().unwrap_or_else(|| theme_from_cx(cx));
        self.render_with_theme(&theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn badge_bg_override_applies_when_framed_and_ignores_when_flat() {
        let theme = core_theme_to_gpui(&presets::catppuccin_mocha());
        let custom = CountBadge::new("99").bg_color(theme.status.info_bg);
        assert_eq!(custom.resolved_colors(&theme).0, theme.status.info_bg);

        let flat = CountBadge::new("99").bg_color(theme.status.info_bg).flat();
        assert_eq!(flat.resolved_colors(&theme).0.a, 0.0);

        let _with_tip = CountBadge::new("1,024")
            .id("test-badge")
            .tooltip("Total logs: 1,024")
            .render(&theme);
    }

    #[gpui::test]
    async fn badge_render_once_with_global_theme(cx: &mut gpui::TestAppContext) {
        use crate::components::ui::h_flex;
        use crate::theme::{theme_from_cx, GlobalGpuiTheme};
        use gpui::{Context, Render};
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        struct BadgeHost {
            rendered: Arc<AtomicBool>,
            expected_surface: Hsla,
        }
        impl Render for BadgeHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                assert_eq!(theme_from_cx(cx).surfaces.surface0, self.expected_surface);
                self.rendered.store(true, Ordering::SeqCst);
                h_flex().child(CountBadge::new("42").id("ro-badge").tooltip("42 events"))
            }
        }

        let theme = core_theme_to_gpui(&presets::catppuccin_mocha());
        let expected_surface = theme.surfaces.surface0;
        let rendered = Arc::new(AtomicBool::new(false));
        let rendered_flag = Arc::clone(&rendered);
        cx.update(|cx| cx.set_global(GlobalGpuiTheme(theme)));
        let (_view, cx) = cx.add_window_view(move |_window, _cx| BadgeHost {
            rendered: rendered_flag,
            expected_surface,
        });
        cx.run_until_parked();
        assert!(rendered.load(Ordering::SeqCst));
    }
}
