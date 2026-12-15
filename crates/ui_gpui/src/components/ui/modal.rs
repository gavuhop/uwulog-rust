//! Pure GPUI ModalContainer primitive with backdrop scrim, header, body, and optional footer.

use crate::components::ui::IconButton;
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, Window,
};
use std::rc::Rc;
use uwu_icons::IconName;

const MODAL_HORIZONTAL_MARGIN: f32 = 32.0;
const MODAL_VERTICAL_MARGIN: f32 = 32.0;
const MODAL_MIN_CLAMPED_HEIGHT: f32 = 240.0;

/// Callback invoked when a modal requests dismissal (backdrop click or header close button).
pub type ModalDismissHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

pub struct ModalResponse {
    pub closed: bool,
}

/// Centered modal container primitive with responsive width and height clamping.
pub struct ModalContainer {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub width: f32,
    pub max_height: Option<f32>,
    viewport_width: Option<f32>,
    viewport_height: Option<f32>,
    on_dismiss: Option<ModalDismissHandler>,
}

impl ModalContainer {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            width: 520.0,
            max_height: None,
            viewport_width: None,
            viewport_height: None,
            on_dismiss: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self
    }

    /// Supplies the current viewport width so [`Self::render`] clamps modal width safely.
    pub fn viewport_width(mut self, viewport_width: f32) -> Self {
        self.viewport_width = Some(viewport_width);
        self
    }

    /// Supplies the current viewport height so [`Self::render`] clamps modal height safely.
    pub fn viewport_height(mut self, viewport_height: f32) -> Self {
        self.viewport_height = Some(viewport_height);
        self
    }

    /// Supplies both viewport dimensions so [`Self::render`] clamps width and height safely.
    pub fn viewport_size(mut self, viewport_width: f32, viewport_height: f32) -> Self {
        self.viewport_width = Some(viewport_width);
        self.viewport_height = Some(viewport_height);
        self
    }

    /// Attaches a dismissal callback triggered on backdrop click or header close button click.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Computes clamped modal width so it stays inside `viewport_width` with safe horizontal margins.
    #[inline]
    pub fn effective_width(&self, viewport_width: f32) -> f32 {
        let requested = self.width.max(0.0);
        if !viewport_width.is_finite() || viewport_width <= 0.0 {
            return requested;
        }
        let max_allowed = (viewport_width - MODAL_HORIZONTAL_MARGIN).max(0.0);
        requested.min(max_allowed)
    }

    /// Computes clamped modal max height so header, scrollable body, and footer fit inside `viewport_height`.
    #[inline]
    pub fn effective_max_height(&self, viewport_height: f32) -> Option<f32> {
        if !viewport_height.is_finite() || viewport_height <= 0.0 {
            return self.max_height.map(|h| h.max(0.0));
        }
        let max_allowed = (viewport_height - MODAL_VERTICAL_MARGIN).max(MODAL_MIN_CLAMPED_HEIGHT);
        Some(match self.max_height {
            Some(requested) => requested.max(0.0).min(max_allowed),
            None => max_allowed,
        })
    }

    /// Renders the modal with a theme-derived backdrop scrim, dialog frame, header, body, and optional footer.
    pub fn render(
        self,
        theme: &GpuiTheme,
        body: AnyElement,
        footer: Option<AnyElement>,
    ) -> AnyElement {
        let backdrop_color = Hsla {
            a: 0.58,
            ..theme.surfaces.crust
        };
        let resolved_max_height = match self.viewport_height {
            Some(vh) => self.effective_max_height(vh),
            None => self.max_height.map(|h| h.max(0.0)),
        };

        let mut panel = div()
            .id(SharedString::from(self.id.clone()))
            .w(ui_rem(self.width.max(0.0)))
            .max_w_full()
            .bg(theme.surfaces.mantle)
            .border_1()
            .border_color(theme.borders.border)
            .rounded(ui_rem(8.0))
            .p(ui_rem(16.0))
            .flex()
            .flex_col()
            .gap(ui_rem(10.0))
            .text_color(theme.text.primary)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .occlude()
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            });

        if let Some(vw) = self.viewport_width {
            let max_w = self.effective_width(vw);
            panel = panel.max_w(px(max_w));
        }
        if let Some(max_h) = resolved_max_height {
            panel = panel.max_h(px(max_h));
        }

        if !self.title.is_empty() {
            let mut title_col = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(ui_rem(2.0))
                .child(
                    div()
                        .text_size(ui_rem(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text.primary)
                        .child(self.title),
                );

            if let Some(subtitle) = self.subtitle {
                title_col = title_col.child(
                    div()
                        .text_size(ui_rem(11.0))
                        .text_color(theme.text.muted)
                        .child(subtitle),
                );
            }

            let mut header_row = div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .items_start()
                .justify_between()
                .gap(ui_rem(8.0))
                .child(title_col);

            if let Some(ref dismiss_cb) = self.on_dismiss {
                let cb = Rc::clone(dismiss_cb);
                header_row = header_row.child(
                    IconButton::new(format!("{}-close", self.id), IconName::Close)
                        .size(22.0)
                        .on_click(move |_, window, cx| cb(window, cx))
                        .render(theme),
                );
            }

            panel = panel.child(header_row).child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .flex_shrink_0()
                    .bg(theme.borders.border_subtle),
            );
        }

        panel = panel.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(body),
        );

        if let Some(footer_el) = footer {
            panel = panel
                .child(
                    div()
                        .h(px(1.0))
                        .w_full()
                        .flex_shrink_0()
                        .bg(theme.borders.border_subtle),
                )
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(ui_rem(8.0))
                        .child(footer_el),
                );
        }

        let mut backdrop = div()
            .id(SharedString::from(format!("{}-backdrop", self.id)))
            .absolute()
            .inset_0()
            .bg(backdrop_color)
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.0))
            .occlude()
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(panel);

        if let Some(dismiss_cb) = self.on_dismiss {
            backdrop = backdrop.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                dismiss_cb(window, cx);
            });
        }

        backdrop.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modal_effective_width_handles_narrow_and_wide_viewports() {
        let m = ModalContainer::new("m", "Title").width(600.0);
        assert_eq!(m.effective_width(1400.0), 600.0);
        assert_eq!(m.effective_width(500.0), 468.0);
        assert_eq!(m.effective_width(0.0), 600.0);
    }

    #[test]
    fn modal_effective_max_height_clamps_to_viewport_height() {
        let m = ModalContainer::new("m", "Title").max_height(640.0);
        assert_eq!(m.effective_max_height(900.0), Some(640.0));
        assert_eq!(m.effective_max_height(500.0), Some(468.0));
        assert_eq!(m.effective_max_height(200.0), Some(240.0));
        assert_eq!(m.effective_max_height(0.0), Some(640.0));

        let uncapped = ModalContainer::new("m2", "Title");
        assert_eq!(uncapped.effective_max_height(500.0), Some(468.0));
        assert_eq!(uncapped.effective_max_height(0.0), None);
    }
}
