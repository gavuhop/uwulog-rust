//! Pure GPUI Button primitives (`AppButton`, `IconButton`, `TabButton`).

use crate::components::ui::tooltip::tooltip_view;
use crate::theme::{theme_from_cx, ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    div, transparent_black, AnyElement, App, ClickEvent, Hsla, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};
use uwu_icons::{gpui_svg, IconName};

/// Click callback type attached to interactive pure-GPUI button primitives.
pub type ButtonClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Visual style variant for [`AppButton`] and [`IconButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Default,
    Primary,
    Ghost,
    Outline,
    Selected,
    Success,
    Danger,
}

pub const BUTTON_HEIGHT_NORMAL: f32 = 24.0;
pub const BUTTON_HEIGHT_SMALL: f32 = 20.0;

/// Icon rendered inside a button (standardized SVG [`IconName`] or text glyph).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ButtonIcon {
    Named(IconName),
    Glyph(String),
}

impl From<IconName> for ButtonIcon {
    fn from(name: IconName) -> Self {
        Self::Named(name)
    }
}

impl From<&str> for ButtonIcon {
    fn from(glyph: &str) -> Self {
        Self::Glyph(glyph.to_string())
    }
}

/// Resolves `(bg, fg, border)` and `(hover_bg, hover_fg)` strictly from [`GpuiTheme`] tokens.
fn resolve_variant_colors(
    variant: ButtonVariant,
    bordered: bool,
    theme: &GpuiTheme,
) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
    let transparent = transparent_black();
    let (bg, fg, mut border, hover_bg, hover_fg) = match variant {
        ButtonVariant::Default => (
            theme.surfaces.surface0,
            theme.text.primary,
            if bordered {
                theme.surfaces.surface1
            } else {
                transparent
            },
            theme.surfaces.surface1,
            theme.text.primary,
        ),
        ButtonVariant::Primary => (
            theme.text.accent,
            theme.surfaces.base,
            theme.text.accent,
            theme.selection.stroke,
            theme.surfaces.base,
        ),
        ButtonVariant::Ghost => (
            transparent,
            theme.text.muted,
            transparent,
            theme.surfaces.surface0,
            theme.text.primary,
        ),
        ButtonVariant::Outline => (
            transparent,
            theme.text.muted,
            theme.borders.border,
            theme.surfaces.surface0,
            theme.text.primary,
        ),
        ButtonVariant::Selected => (
            theme.log.row_selected,
            theme.text.accent,
            if bordered {
                theme.borders.border_focused
            } else {
                transparent
            },
            theme.surfaces.surface1,
            theme.text.accent,
        ),
        ButtonVariant::Success => (
            theme.status.success_bg,
            theme.status.success,
            theme.controls.restart_border,
            theme.controls.restart_bg,
            theme.status.success,
        ),
        ButtonVariant::Danger => (
            theme.status.error_bg,
            theme.status.error,
            theme.controls.stop_border,
            theme.controls.stop_bg,
            theme.status.error,
        ),
    };

    if bordered && border.a == 0.0 {
        border = theme.surfaces.surface1;
    }

    (bg, fg, border, hover_bg, hover_fg)
}

/// General-purpose pure GPUI button builder matching Zed/uwulog sizing & tokens.
#[derive(IntoElement)]
pub struct AppButton {
    pub id: String,
    pub label: Option<String>,
    pub icon: Option<ButtonIcon>,
    pub variant: ButtonVariant,
    pub small: bool,
    pub full_width: bool,
    pub align_left: bool,
    pub bordered: bool,
    tooltip: Option<SharedString>,
    theme: Option<GpuiTheme>,
    on_click: Option<ButtonClickHandler>,
}

impl AppButton {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: None,
            icon: None,
            variant: ButtonVariant::Default,
            small: false,
            full_width: false,
            align_left: false,
            bordered: false,
            tooltip: None,
            theme: None,
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<ButtonIcon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Left-aligns icon and label content inside the button (used in menus and Welcome actions).
    pub fn align_left(mut self) -> Self {
        self.align_left = true;
        self
    }

    pub fn bordered(mut self) -> Self {
        self.bordered = true;
        self
    }

    /// Attaches a native GPUI tooltip to this button.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// Overrides the theme used when rendering via [`RenderOnce`].
    pub fn theme(mut self, theme: GpuiTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Attaches an interactive click callback to this button.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Returns the standardized button height (`20px` small, `24px` normal).
    #[inline]
    pub fn height(&self) -> f32 {
        if self.small {
            BUTTON_HEIGHT_SMALL
        } else {
            BUTTON_HEIGHT_NORMAL
        }
    }

    /// Returns `(background, foreground, border)` resolved from `theme` tokens.
    #[inline]
    pub fn palette(&self, theme: &GpuiTheme) -> (Hsla, Hsla, Hsla) {
        let (bg, fg, border, _, _) = resolve_variant_colors(self.variant, self.bordered, theme);
        (bg, fg, border)
    }

    /// Renders this button into a pure GPUI [`AnyElement`].
    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        self.render_with_theme(theme)
    }

    /// Renders this button with an explicit [`GpuiTheme`].
    pub fn render_with_theme(self, theme: &GpuiTheme) -> AnyElement {
        let height = self.height();
        let (font_size, padding_x, radius, icon_size) = if self.small {
            (14.0, 7.0, 4.0, 12.0)
        } else {
            (14.0, 10.0, 4.0, 14.0)
        };
        let (bg, fg, border, hover_bg, hover_fg) =
            resolve_variant_colors(self.variant, self.bordered, theme);
        let group_name = SharedString::from(format!("btn-grp-{}", self.id));

        let debug_id = self.id.clone();
        let mut el = div()
            .id(SharedString::from(self.id))
            .debug_selector(move || debug_id)
            .group(group_name.clone())
            .flex_shrink_0()
            .h(ui_rem(height))
            .px(ui_rem(padding_x))
            .rounded(ui_rem(radius))
            .flex()
            .items_center()
            .gap(ui_rem(5.0))
            .bg(bg)
            .text_color(fg)
            .text_size(ui_rem(font_size))
            .ui_label_line_height()
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg).text_color(hover_fg));

        el = if self.align_left {
            el.justify_start()
        } else {
            el.justify_center()
        };

        if self.full_width {
            el = el.w_full();
        }
        if border.a > 0.0 {
            let rendered_border = match self.variant {
                ButtonVariant::Success | ButtonVariant::Danger if !self.bordered => {
                    border.opacity(0.45)
                }
                _ => border,
            };
            el = el.border_1().border_color(rendered_border);
        }
        if let Some(handler) = self.on_click {
            el = el.on_click(handler);
        }

        if let Some(icon) = self.icon {
            match icon {
                ButtonIcon::Named(name) => {
                    el = el.child(
                        gpui_svg(name)
                            .size(ui_rem(icon_size))
                            .text_color(fg)
                            .group_hover(group_name, move |style| style.text_color(hover_fg)),
                    );
                }
                ButtonIcon::Glyph(glyph) => {
                    el = el.child(div().text_size(ui_rem(font_size)).child(glyph));
                }
            }
        }

        if let Some(label) = self.label {
            el = el.child(div().child(label));
        }
        if let Some(tip) = self.tooltip {
            el = el.tooltip(tooltip_view(tip));
        }

        el.into_any_element()
    }
}

impl RenderOnce for AppButton {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.take().unwrap_or_else(|| theme_from_cx(cx));
        self.render_with_theme(&theme)
    }
}

/// Square icon-only button primitive (`IconButton`).
#[derive(IntoElement)]
pub struct IconButton {
    pub id: String,
    pub icon: ButtonIcon,
    pub variant: ButtonVariant,
    pub selected: bool,
    pub size: f32,
    tooltip: Option<SharedString>,
    theme: Option<GpuiTheme>,
    on_click: Option<ButtonClickHandler>,
}

impl IconButton {
    pub fn new(id: impl Into<String>, icon: impl Into<ButtonIcon>) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            variant: ButtonVariant::Ghost,
            selected: false,
            size: BUTTON_HEIGHT_NORMAL,
            tooltip: None,
            theme: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Attaches a native GPUI tooltip to this icon button.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// Overrides the theme used when rendering via [`RenderOnce`].
    pub fn theme(mut self, theme: GpuiTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Attaches an interactive click callback to this icon button.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Renders this square icon button into a pure GPUI [`AnyElement`].
    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        self.render_with_theme(theme)
    }

    /// Renders this square icon button with an explicit [`GpuiTheme`].
    pub fn render_with_theme(self, theme: &GpuiTheme) -> AnyElement {
        let effective_variant = if self.selected {
            ButtonVariant::Selected
        } else {
            self.variant
        };
        let (bg, fg, border, hover_bg, hover_fg) =
            resolve_variant_colors(effective_variant, false, theme);
        let icon_px = (self.size * 0.58).clamp(11.0, 16.0);
        let group_name = SharedString::from(format!("icon-btn-grp-{}", self.id));

        let debug_id = self.id.clone();
        let mut el = div()
            .id(SharedString::from(self.id))
            .debug_selector(move || debug_id)
            .group(group_name.clone())
            .flex_shrink_0()
            .w(ui_rem(self.size))
            .h(ui_rem(self.size))
            .rounded(ui_rem(4.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .text_color(fg)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg).text_color(hover_fg));

        if border.a > 0.0 {
            let rendered_border = match effective_variant {
                ButtonVariant::Success | ButtonVariant::Danger => border.opacity(0.45),
                _ => border,
            };
            el = el.border_1().border_color(rendered_border);
        }
        if let Some(handler) = self.on_click {
            el = el.on_click(handler);
        }

        match self.icon {
            ButtonIcon::Named(name) => {
                el = el.child(
                    gpui_svg(name)
                        .size(ui_rem(icon_px))
                        .text_color(fg)
                        .group_hover(group_name, move |style| style.text_color(hover_fg)),
                );
            }
            ButtonIcon::Glyph(glyph) => {
                el = el.child(div().text_size(ui_rem(icon_px)).child(glyph));
            }
        }
        if let Some(tip) = self.tooltip {
            el = el.tooltip(tooltip_view(tip));
        }

        el.into_any_element()
    }
}

impl RenderOnce for IconButton {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.take().unwrap_or_else(|| theme_from_cx(cx));
        self.render_with_theme(&theme)
    }
}

/// Tab button primitive with optional numeric count badge.
#[derive(IntoElement)]
pub struct TabButton {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub enabled: bool,
    pub badge_count: Option<usize>,
    tooltip: Option<SharedString>,
    theme: Option<GpuiTheme>,
    on_click: Option<ButtonClickHandler>,
}

impl TabButton {
    pub fn new(id: impl Into<String>, label: impl Into<String>, active: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            active,
            enabled: true,
            badge_count: None,
            tooltip: None,
            theme: None,
            on_click: None,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn badge(mut self, count: usize) -> Self {
        self.badge_count = Some(count);
        self
    }

    /// Attaches a native GPUI tooltip to this tab button.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// Overrides the theme used when rendering via [`RenderOnce`].
    pub fn theme(mut self, theme: GpuiTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Attaches an interactive click callback (invoked only when `enabled == true`).
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Renders this tab button into a pure GPUI [`AnyElement`].
    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        self.render_with_theme(theme)
    }

    /// Renders this tab button with an explicit [`GpuiTheme`].
    pub fn render_with_theme(self, theme: &GpuiTheme) -> AnyElement {
        let (bg, fg, border) = if self.active {
            (
                theme.surfaces.surface1,
                theme.text.primary,
                theme.borders.border_subtle,
            )
        } else if !self.enabled {
            (
                transparent_black(),
                theme.text.placeholder,
                transparent_black(),
            )
        } else {
            (transparent_black(), theme.text.muted, transparent_black())
        };

        let hover_bg = if self.enabled {
            theme.surfaces.surface0
        } else {
            bg
        };
        let hover_fg = if self.enabled { theme.text.primary } else { fg };

        let mut el = div()
            .id(SharedString::from(self.id))
            .flex_shrink_0()
            .h(ui_rem(BUTTON_HEIGHT_NORMAL))
            .px(ui_rem(8.0))
            .rounded(ui_rem(4.0))
            .flex()
            .items_center()
            .gap(ui_rem(6.0))
            .bg(bg)
            .text_color(fg)
            .text_ui()
            .ui_label_line_height();

        if self.active {
            el = el.border_1().border_color(border);
        }
        if self.enabled {
            el = el
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg).text_color(hover_fg));
            if let Some(handler) = self.on_click {
                el = el.on_click(handler);
            }
        }

        el = el.child(div().child(self.label));

        if let Some(count) = self.badge_count {
            el = el.child(
                div()
                    .px(ui_rem(5.0))
                    .py(ui_rem(1.0))
                    .rounded(ui_rem(3.0))
                    .bg(theme.surfaces.surface0)
                    .text_color(theme.text.muted)
                    .text_ui_sm()
                    .child(uwu_ui_core::theme::format_number(count)),
            );
        }
        if let Some(tip) = self.tooltip {
            el = el.tooltip(tooltip_view(tip));
        }

        el.into_any_element()
    }
}

impl RenderOnce for TabButton {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.take().unwrap_or_else(|| theme_from_cx(cx));
        self.render_with_theme(&theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use gpui::px;
    use uwu_ui_core::theme::presets;

    #[test]
    fn button_variants_contrast_across_all_5_presets() {
        let all = [
            presets::nord_dimmed(),
            presets::one_dark(),
            presets::catppuccin_mocha(),
            presets::tokyo_night(),
            presets::light(),
        ];
        for core_t in &all {
            let theme = core_theme_to_gpui(core_t);
            let (p_bg, p_fg, _) = AppButton::new("p")
                .variant(ButtonVariant::Primary)
                .palette(&theme);
            assert_ne!(p_bg, p_fg, "Primary contrast failed for {}", core_t.id);

            let (g_bg, g_fg, _) = AppButton::new("g")
                .variant(ButtonVariant::Ghost)
                .palette(&theme);
            assert_eq!(g_bg.a, 0.0);
            assert_eq!(g_fg, theme.text.muted);

            let (o_bg, _, o_border) = AppButton::new("o")
                .variant(ButtonVariant::Outline)
                .palette(&theme);
            assert_eq!(o_bg.a, 0.0);
            assert_eq!(o_border, theme.borders.border);

            let (s_bg, s_fg, s_border) = AppButton::new("s")
                .variant(ButtonVariant::Selected)
                .palette(&theme);
            assert!(s_bg.a > 0.0);
            assert_eq!(s_fg, theme.text.accent);
            assert_eq!(s_border.a, 0.0);
        }
    }

    #[test]
    fn icon_button_and_tab_button_render_variants() {
        let theme = core_theme_to_gpui(&presets::one_dark());
        let _ib = IconButton::new("ib", "X").size(20.0).render(&theme);
        let _tb_disabled = TabButton::new("tb", "Raw", false)
            .enabled(false)
            .badge(1500)
            .render(&theme);
        assert_eq!(BUTTON_HEIGHT_SMALL, 20.0);
    }

    #[gpui::test]
    fn buttons_invoke_on_click_handlers_and_disabled_tab_ignores_clicks(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{point, Context, Modifiers, Render};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        struct ButtonTestHost {
            app_clicks: Arc<AtomicUsize>,
            icon_clicks: Arc<AtomicUsize>,
            enabled_tab_clicks: Arc<AtomicUsize>,
            disabled_tab_clicks: Arc<AtomicUsize>,
            theme: GpuiTheme,
        }

        impl Render for ButtonTestHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let app_c = Arc::clone(&self.app_clicks);
                let icon_c = Arc::clone(&self.icon_clicks);
                let tab_en_c = Arc::clone(&self.enabled_tab_clicks);
                let tab_dis_c = Arc::clone(&self.disabled_tab_clicks);

                div()
                    .w(px(200.0))
                    .h(px(120.0))
                    .flex()
                    .flex_col()
                    .child(
                        AppButton::new("test-app-btn")
                            .label("Run")
                            .icon(IconName::Play)
                            .align_left()
                            .full_width()
                            .on_click(move |_, _, _| {
                                app_c.fetch_add(1, Ordering::SeqCst);
                            })
                            .render(&self.theme),
                    )
                    .child(
                        IconButton::new("test-icon-btn", IconName::Close)
                            .size(24.0)
                            .on_click(move |_, _, _| {
                                icon_c.fetch_add(1, Ordering::SeqCst);
                            })
                            .render(&self.theme),
                    )
                    .child(
                        TabButton::new("test-tab-en", "Main", true)
                            .on_click(move |_, _, _| {
                                tab_en_c.fetch_add(1, Ordering::SeqCst);
                            })
                            .render(&self.theme),
                    )
                    .child(
                        TabButton::new("test-tab-dis", "Raw", false)
                            .enabled(false)
                            .on_click(move |_, _, _| {
                                tab_dis_c.fetch_add(1, Ordering::SeqCst);
                            })
                            .render(&self.theme),
                    )
            }
        }

        let app_clicks = Arc::new(AtomicUsize::new(0));
        let icon_clicks = Arc::new(AtomicUsize::new(0));
        let enabled_tab_clicks = Arc::new(AtomicUsize::new(0));
        let disabled_tab_clicks = Arc::new(AtomicUsize::new(0));

        let a = Arc::clone(&app_clicks);
        let i = Arc::clone(&icon_clicks);
        let te = Arc::clone(&enabled_tab_clicks);
        let td = Arc::clone(&disabled_tab_clicks);

        let (_view, cx) = cx.add_window_view(move |_window, _cx| ButtonTestHost {
            app_clicks: a,
            icon_clicks: i,
            enabled_tab_clicks: te,
            disabled_tab_clicks: td,
            theme: core_theme_to_gpui(&presets::nord_dimmed()),
        });
        cx.run_until_parked();

        // Click each stacked 24px-high row at its vertical center
        cx.simulate_click(point(px(12.0), px(12.0)), Modifiers::default());
        cx.simulate_click(point(px(12.0), px(36.0)), Modifiers::default());
        cx.simulate_click(point(px(12.0), px(60.0)), Modifiers::default());
        cx.simulate_click(point(px(12.0), px(84.0)), Modifiers::default());
        cx.run_until_parked();

        assert_eq!(app_clicks.load(Ordering::SeqCst), 1);
        assert_eq!(icon_clicks.load(Ordering::SeqCst), 1);
        assert_eq!(enabled_tab_clicks.load(Ordering::SeqCst), 1);
        assert_eq!(disabled_tab_clicks.load(Ordering::SeqCst), 0);
    }

    #[gpui::test]
    async fn buttons_render_once_with_tooltips_and_global_theme(cx: &mut gpui::TestAppContext) {
        use crate::components::ui::v_flex;
        use crate::theme::{theme_from_cx, GlobalGpuiTheme};
        use gpui::{Context, Render};

        struct RenderOnceHost {
            expected_accent: Hsla,
        }
        impl Render for RenderOnceHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                assert_eq!(theme_from_cx(cx).text.accent, self.expected_accent);
                v_flex()
                    .child(
                        AppButton::new("ro-app-btn")
                            .label("Run")
                            .tooltip("Run Command"),
                    )
                    .child(IconButton::new("ro-icon-btn", IconName::Settings).tooltip("Settings"))
                    .child(
                        TabButton::new("ro-tab-btn", "Main", true)
                            .badge(4)
                            .tooltip("Filtered Logs"),
                    )
            }
        }

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let expected_accent = theme.text.accent;
        cx.update(|cx| cx.set_global(GlobalGpuiTheme(theme)));
        let (_view, cx) =
            cx.add_window_view(move |_window, _cx| RenderOnceHost { expected_accent });
        cx.run_until_parked();

        assert!(cx.debug_bounds("ro-app-btn").is_some());
        assert!(cx.debug_bounds("ro-icon-btn").is_some());
    }
}
