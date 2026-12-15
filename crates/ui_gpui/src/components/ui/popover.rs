//! Pure GPUI PopoverContainer primitive with viewport clamping.

use crate::theme::GpuiTheme;
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Styled, Window,
};
use std::rc::Rc;

const POPOVER_VIEWPORT_MARGIN: f32 = 8.0;
const DEFAULT_POPOVER_ESTIMATED_HEIGHT: f32 = 240.0;

/// Callback invoked when the user clicks outside an open popover.
pub type PopoverDismissHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

pub struct PopoverResponse {
    pub closed: bool,
}

/// Floating popover container positioned near an anchor coordinate with viewport clamping.
pub struct PopoverContainer {
    pub id: String,
    pub width: f32,
    pub max_height: Option<f32>,
    pub anchor_x: f32,
    pub anchor_y: f32,
    backdrop_top: f32,
    viewport_size: Option<(f32, f32)>,
    on_dismiss: Option<PopoverDismissHandler>,
}

impl PopoverContainer {
    pub fn new(id: impl Into<String>, anchor_x: f32, anchor_y: f32) -> Self {
        Self {
            id: id.into(),
            width: 260.0,
            max_height: None,
            anchor_x,
            anchor_y,
            backdrop_top: 0.0,
            viewport_size: None,
            on_dismiss: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self
    }

    /// Sets the top inset (in logical pixels) for the dismiss backdrop so controls above
    /// `top` (such as the header/search bar) remain directly interactive while this popover is open.
    pub fn backdrop_top(mut self, top: f32) -> Self {
        self.backdrop_top = top.max(0.0);
        self
    }

    /// Supplies viewport dimensions so [`Self::render`] clamps the popover origin inside the window.
    pub fn viewport_size(mut self, viewport_width: f32, viewport_height: f32) -> Self {
        self.viewport_size = Some((viewport_width, viewport_height));
        self
    }

    /// Attaches a click-outside dismissal handler.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Clamps `(anchor_x, anchor_y)` so the popover remains fully inside `(viewport_width, viewport_height)`.
    #[inline]
    pub fn clamped_origin(&self, viewport_width: f32, viewport_height: f32) -> (f32, f32) {
        let vw = if viewport_width.is_finite() {
            viewport_width
        } else {
            self.width + POPOVER_VIEWPORT_MARGIN * 2.0
        };
        let vh = if viewport_height.is_finite() {
            viewport_height
        } else {
            DEFAULT_POPOVER_ESTIMATED_HEIGHT + POPOVER_VIEWPORT_MARGIN * 2.0
        };
        let ax = if self.anchor_x.is_finite() {
            self.anchor_x
        } else {
            POPOVER_VIEWPORT_MARGIN
        };
        let ay = if self.anchor_y.is_finite() {
            self.anchor_y
        } else {
            POPOVER_VIEWPORT_MARGIN
        };

        let est_height = self
            .max_height
            .filter(|h| h.is_finite())
            .unwrap_or(DEFAULT_POPOVER_ESTIMATED_HEIGHT)
            .max(0.0);
        let width = if self.width.is_finite() {
            self.width.max(0.0)
        } else {
            0.0
        };
        let min_y = self.backdrop_top.max(POPOVER_VIEWPORT_MARGIN);
        let max_x = (vw - width - POPOVER_VIEWPORT_MARGIN).max(POPOVER_VIEWPORT_MARGIN);
        let max_y = (vh - est_height - POPOVER_VIEWPORT_MARGIN).max(min_y);

        let x = ax.clamp(POPOVER_VIEWPORT_MARGIN, max_x);
        let y = ay.clamp(min_y, max_y);
        (x, y)
    }

    /// Renders this floating popover into a pure GPUI [`AnyElement`].
    pub fn render(self, theme: &GpuiTheme, content: AnyElement) -> AnyElement {
        let min_y = self.backdrop_top.max(POPOVER_VIEWPORT_MARGIN);
        let (left, top) = match self.viewport_size {
            Some((vw, vh)) => self.clamped_origin(vw, vh),
            None => (
                self.anchor_x.max(POPOVER_VIEWPORT_MARGIN),
                self.anchor_y.max(min_y),
            ),
        };

        let panel_top = if self.on_dismiss.is_some() {
            (top - self.backdrop_top).max(0.0)
        } else {
            top
        };

        let mut panel = div()
            .id(SharedString::from(self.id.clone()))
            .absolute()
            .left(px(left))
            .top(px(panel_top))
            .w(px(self.width))
            .bg(theme.surfaces.mantle)
            .border_1()
            .border_color(theme.borders.border)
            .rounded(px(8.0))
            .shadow_lg()
            .p(px(6.0))
            .text_color(theme.text.primary)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .occlude()
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(content);

        if let Some(max_h) = self.max_height {
            panel = panel.max_h(px(max_h));
        }

        if let Some(dismiss_cb) = self.on_dismiss {
            div()
                .id(SharedString::from(format!("{}-backdrop", self.id)))
                .absolute()
                .top(px(self.backdrop_top))
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dismiss_cb(window, cx);
                })
                .child(panel)
                .into_any_element()
        } else {
            panel.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_clamps_negative_and_overflow_origins() {
        let p_neg = PopoverContainer::new("p-neg", -20.0, -10.0)
            .width(200.0)
            .max_height(180.0);
        assert_eq!(p_neg.clamped_origin(1000.0, 800.0), (8.0, 8.0));

        let p_over = PopoverContainer::new("p-over", 950.0, 750.0)
            .width(200.0)
            .max_height(180.0);
        assert_eq!(p_over.clamped_origin(1000.0, 800.0), (792.0, 612.0));

        // Respects backdrop_top so header-anchored popups never clamp upward into the titlebar
        let p_hdr = PopoverContainer::new("p-hdr", 200.0, 10.0)
            .width(200.0)
            .max_height(180.0)
            .backdrop_top(32.0);
        assert_eq!(p_hdr.clamped_origin(800.0, 500.0), (200.0, 32.0));
    }
}
