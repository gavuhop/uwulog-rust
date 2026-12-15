//! Pure GPUI PopoverContainer primitive with viewport clamping.

use crate::theme::{ui_font, ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    anchored, canvas, deferred, div, point, px, Anchor, AnyElement, App, Bounds,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, SharedString, Styled,
    Window,
};
use std::cell::Cell;
use std::rc::Rc;

const POPOVER_VIEWPORT_MARGIN: f32 = 8.0;
const DEFAULT_POPOVER_ESTIMATED_HEIGHT: f32 = 240.0;

/// Callback invoked when the user clicks outside an open popover.
pub type PopoverDismissHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Wraps `element` with a lightweight `canvas` prepaint hook that records its laid-out
/// window `Bounds<Pixels>` into `bounds_cell`.
pub fn track_element_bounds(
    element: AnyElement,
    bounds_cell: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
) -> AnyElement {
    let Some(cell) = bounds_cell else {
        return element;
    };
    div()
        .flex_shrink_0()
        .relative()
        .child(element)
        .child(
            canvas(
                move |bounds, _window, cx| {
                    if cell.replace(Some(bounds)).is_none() {
                        cx.defer(|cx| {
                            cx.refresh_windows();
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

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
    anchor_bounds: Option<Bounds<Pixels>>,
    defer_priority: usize,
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
            anchor_bounds: None,
            defer_priority: 1,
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

    /// Anchors the popover directly below the given trigger bounds (`bottom_left + (0, 4)`).
    pub fn anchor_bounds(mut self, bounds: Option<Bounds<Pixels>>) -> Self {
        self.anchor_bounds = bounds;
        self
    }

    /// Sets the `gpui::deferred` paint priority for this popover (default `1`).
    pub fn defer_priority(mut self, priority: usize) -> Self {
        self.defer_priority = priority;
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

    /// Renders this floating popover into a pure GPUI [`AnyElement`] using `anchored()` + `deferred()`.
    pub fn render(self, theme: &GpuiTheme, content: AnyElement) -> AnyElement {
        let min_y = self.backdrop_top.max(POPOVER_VIEWPORT_MARGIN);
        let (left, top) = if let Some(bounds) = self.anchor_bounds {
            (
                f32::from(bounds.left()).max(POPOVER_VIEWPORT_MARGIN),
                (f32::from(bounds.bottom()) + 4.0).max(min_y),
            )
        } else {
            match self.viewport_size {
                Some((vw, vh)) => self.clamped_origin(vw, vh),
                None => (
                    self.anchor_x.max(POPOVER_VIEWPORT_MARGIN),
                    self.anchor_y.max(min_y),
                ),
            }
        };

        let mut panel = div()
            .id(SharedString::from(self.id.clone()))
            .w(px(self.width))
            .bg(theme.surfaces.mantle)
            .border_1()
            .border_color(theme.borders.border)
            .rounded(px(8.0))
            .shadow_lg()
            .p(px(6.0))
            .font(ui_font())
            .text_ui()
            .ui_label_line_height()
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

        let anchored_panel = deferred(
            anchored()
                .position(point(px(left), px(top)))
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(POPOVER_VIEWPORT_MARGIN))
                .child(panel),
        )
        .with_priority(self.defer_priority);

        if let Some(dismiss_cb) = self.on_dismiss {
            div()
                .id(SharedString::from(format!("{}-layer", self.id)))
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id(SharedString::from(format!("{}-backdrop", self.id)))
                        .absolute()
                        .top(ui_rem(self.backdrop_top))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .block_mouse_except_scroll()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dismiss_cb(window, cx);
                        }),
                )
                .child(anchored_panel)
                .into_any_element()
        } else {
            anchored_panel.into_any_element()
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

    #[gpui::test]
    fn popover_anchored_and_deferred_snaps_within_1280x800_and_800x500_viewports(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::theme::core_theme_to_gpui;
        use gpui::{size, Context, Render, VisualContext};
        use uwu_ui_core::theme::presets;

        struct TestPopoverHost {
            trigger_x: f32,
            trigger_y: f32,
            trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        }

        impl Render for TestPopoverHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let theme = core_theme_to_gpui(&presets::catppuccin_mocha());
                let trigger = div()
                    .id("test-popover-trigger")
                    .w(px(80.0))
                    .h(px(24.0))
                    .into_any_element();

                let body = div()
                    .id("test-popover-body")
                    .debug_selector(|| "test-popover-body".to_string())
                    .w_full()
                    .h(px(160.0))
                    .into_any_element();

                let popover = PopoverContainer::new("test-anchored-popover", 0.0, 0.0)
                    .anchor_bounds(self.trigger_bounds.get())
                    .width(240.0)
                    .max_height(200.0)
                    .backdrop_top(32.0)
                    .render(&theme, body);

                div()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .absolute()
                            .left(px(self.trigger_x))
                            .top(px(self.trigger_y))
                            .child(track_element_bounds(
                                trigger,
                                Some(Rc::clone(&self.trigger_bounds)),
                            )),
                    )
                    .child(popover)
            }
        }

        let (view, cx) = cx.add_window_view(|_, _| TestPopoverHost {
            trigger_x: 16.0,
            trigger_y: 4.0,
            trigger_bounds: Rc::new(Cell::new(None)),
        });

        // 1280x800: anchored directly below trigger
        cx.simulate_window_resize(cx.window_handle(), size(px(1280.0), px(800.0)));
        cx.run_until_parked();

        let tb_1280 = view
            .read_with(cx, |host, _| host.trigger_bounds.get())
            .expect("trigger bounds at 1280x800");
        let pb_1280 = cx
            .debug_bounds("test-popover-body")
            .expect("popover body bounds at 1280x800");
        assert!((f32::from(pb_1280.left()) - (f32::from(tb_1280.left()) + 6.0)).abs() <= 2.0);
        assert!(f32::from(pb_1280.top()) >= f32::from(tb_1280.bottom()));
        assert!(f32::from(pb_1280.right()) <= 1280.0 - 8.0);
        assert!(f32::from(pb_1280.bottom()) <= 800.0 - 8.0);

        // 800x500 near right/bottom edge: trigger bounds update dynamically and anchored() snaps inside viewport
        view.update(cx, |host, cx| {
            host.trigger_x = 700.0;
            host.trigger_y = 440.0;
            cx.notify();
        });
        cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));
        cx.run_until_parked();

        let tb_800 = view
            .read_with(cx, |host, _| host.trigger_bounds.get())
            .expect("updated trigger bounds at 800x500");
        assert!((f32::from(tb_800.left()) - 700.0).abs() <= 2.0);
        let pb_800 = cx
            .debug_bounds("test-popover-body")
            .expect("popover body bounds at 800x500");
        assert!(f32::from(pb_800.left()) >= 8.0);
        assert!(f32::from(pb_800.right()) <= 800.0 - 8.0);
        assert!(f32::from(pb_800.bottom()) <= 500.0 - 8.0);
    }
}
