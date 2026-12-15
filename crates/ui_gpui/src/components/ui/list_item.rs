//! Unified Zed-style Ghost List primitives (`ListItem`, `ListSubHeader`, `ListSeparator`,
//! `ScrollableList`) styled strictly with [`GpuiTheme`] tokens.
//!
//! Provides sensible, consistent defaults (transparent rest state, unified `surfaces.surface1`
//! active/hover highlight pill, `4px` corner radius, `27px` height, `flex_shrink_0`) while
//! allowing any view or modal to opt out of or override background, hover background, border,
//! corner radius, height, padding, slots, tooltips, and interactions.

use crate::components::ui::{tooltip_view, tooltip_with_meta_view};
use crate::theme::{theme_from_cx, GpuiTheme, StyledTypography};
use gpui::{
    div, px, transparent_black, AnyElement, App, ClickEvent, DefiniteLength, Hsla,
    InteractiveElement, IntoElement, Length, MouseButton, MouseDownEvent, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};

/// Default single-line list/menu item height (`28px`, matching the Main Menu proportion).
pub const LIST_ITEM_HEIGHT: f32 = 28.0;

type ListClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type ListHoverHandler = Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>;
type ListMouseDownHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

/// Reusable Zed-style list/menu/picker row with unified base defaults and per-property overrides.
#[derive(IntoElement)]
pub struct ListItem {
    id: SharedString,
    debug_selector: Option<String>,
    selected: bool,
    bg_override: Option<Hsla>,
    hover_bg_override: Option<Hsla>,
    border_color: Option<Hsla>,
    rounded: Pixels,
    height: Option<Length>,
    min_height: Option<Length>,
    pad_x: DefiniteLength,
    pad_y: Option<DefiniteLength>,
    gap: DefiniteLength,
    relative: bool,
    disabled: bool,
    start_slot: Option<AnyElement>,
    child: Option<AnyElement>,
    end_slot: Option<AnyElement>,
    end_hover_slot: Option<AnyElement>,
    overlay_child: Option<AnyElement>,
    tooltip: Option<(SharedString, Option<SharedString>)>,
    on_click: Option<ListClickHandler>,
    on_hover: Option<ListHoverHandler>,
    on_mouse_down: Option<ListMouseDownHandler>,
}

impl ListItem {
    /// Creates a new `ListItem` with standard Zed Ghost List defaults.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            debug_selector: None,
            selected: false,
            bg_override: None,
            hover_bg_override: None,
            border_color: None,
            rounded: px(4.0),
            height: Some(px(LIST_ITEM_HEIGHT).into()),
            min_height: None,
            pad_x: px(8.0).into(),
            pad_y: None,
            gap: px(6.0).into(),
            relative: false,
            disabled: false,
            start_slot: None,
            child: None,
            end_slot: None,
            end_hover_slot: None,
            overlay_child: None,
            tooltip: None,
            on_click: None,
            on_hover: None,
            on_mouse_down: None,
        }
    }

    /// Attaches a GPUI `debug_selector` string for deterministic UI tests.
    pub fn debug_selector(mut self, selector: impl Into<String>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    /// Marks this item as active/selected (uses the unified hover/active surface highlight).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Overrides the resting background color (e.g. zebra striping or drag highlight).
    pub fn bg(mut self, color: Hsla) -> Self {
        self.bg_override = Some(color);
        self
    }

    /// Overrides the hover/selected background color (defaults to `theme.surfaces.surface1`).
    pub fn hover_bg(mut self, color: Hsla) -> Self {
        self.hover_bg_override = Some(color);
        self
    }

    /// Enables a `1px` border with the given color (omit for borderless Ghost rows).
    pub fn border_color(mut self, color: Hsla) -> Self {
        self.border_color = Some(color);
        self
    }

    /// Overrides the corner radius (defaults to `px(4.0)`; pass `px(0.0)` for sharp table rows).
    pub fn rounded(mut self, radius: Pixels) -> Self {
        self.rounded = radius;
        self
    }

    /// Overrides the fixed row height (defaults to `px(LIST_ITEM_HEIGHT)`).
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = Some(height.into());
        self.min_height = None;
        self
    }

    /// Switches to a minimum height so multi-line content can grow naturally without clipping.
    pub fn min_height(mut self, min_height: impl Into<Length>) -> Self {
        self.height = None;
        self.min_height = Some(min_height.into());
        self
    }

    /// Overrides horizontal padding (defaults to `px(6.0)`).
    pub fn px(mut self, pad_x: impl Into<DefiniteLength>) -> Self {
        self.pad_x = pad_x.into();
        self
    }

    /// Sets explicit vertical padding (useful with [`Self::min_height`]).
    pub fn py(mut self, pad_y: impl Into<DefiniteLength>) -> Self {
        self.pad_y = Some(pad_y.into());
        self
    }

    /// Overrides the horizontal gap between slots (defaults to `px(6.0)`).
    pub fn gap(mut self, gap: impl Into<DefiniteLength>) -> Self {
        self.gap = gap.into();
        self
    }

    /// Marks the row container `.relative()` so [`Self::overlay_child`] can position absolutely.
    pub fn relative(mut self) -> Self {
        self.relative = true;
        self
    }

    /// Disables hover highlight and pointer cursor.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the leading slot (e.g. icon, grip handle, checkbox).
    pub fn start_slot(mut self, slot: impl IntoElement) -> Self {
        self.start_slot = Some(slot.into_any_element());
        self
    }

    /// Sets the primary flexible content child (`flex_1().min_w_0()`).
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.child = Some(child.into_any_element());
        self
    }

    /// Sets an always-visible trailing slot (e.g. shortcut hint, chevron, status badge).
    pub fn end_slot(mut self, slot: impl IntoElement) -> Self {
        self.end_slot = Some(slot.into_any_element());
        self
    }

    /// Sets a hover-revealed trailing slot (hidden at rest via `opacity(0.0)`, revealed on row
    /// hover or `selected`, while remaining laid out in the tree for deterministic hit-testing).
    pub fn end_hover_slot(mut self, slot: impl IntoElement) -> Self {
        self.end_hover_slot = Some(slot.into_any_element());
        self
    }

    /// Appends an extra child directly to the row (e.g. a bounds-tracking `canvas`).
    pub fn overlay_child(mut self, overlay: impl IntoElement) -> Self {
        self.overlay_child = Some(overlay.into_any_element());
        self
    }

    /// Attaches a plain tooltip displayed on hover.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some((text.into(), None));
        self
    }

    /// Attaches a two-line tooltip (primary title + muted metadata) displayed on hover.
    pub fn tooltip_with_meta(
        mut self,
        text: impl Into<SharedString>,
        meta: impl Into<SharedString>,
    ) -> Self {
        self.tooltip = Some((text.into(), Some(meta.into())));
        self
    }

    /// Attaches a click handler.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Attaches a hover state change handler (used to sync pointer hover with `selected_index`).
    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(handler));
        self
    }

    /// Attaches a left mouse-down handler.
    pub fn on_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down = Some(Box::new(handler));
        self
    }

    /// Renders this `ListItem` into an [`AnyElement`] using the supplied [`GpuiTheme`].
    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        let hover_bg = self.hover_bg_override.unwrap_or(theme.surfaces.surface1);
        let base_bg = if let Some(bg) = self.bg_override {
            bg
        } else if self.selected {
            hover_bg
        } else {
            transparent_black()
        };

        let group_name = self
            .end_hover_slot
            .as_ref()
            .map(|_| SharedString::from(format!("{}-grp", self.id)));

        let mut row = div()
            .id(self.id)
            .flex_shrink_0()
            .w_full()
            .px(self.pad_x)
            .rounded(self.rounded)
            .bg(base_bg)
            .flex()
            .items_center()
            .justify_between()
            .gap(self.gap)
            .text_ui()
            .ui_label_line_height()
            .text_color(theme.text.primary);

        if let Some(dbg) = self.debug_selector {
            row = row.debug_selector(move || dbg);
        }
        if let Some(ref grp) = group_name {
            row = row.group(grp.clone());
        }
        if self.relative {
            row = row.relative();
        }
        if let Some(h) = self.height {
            row = row.h(h);
        }
        if let Some(min_h) = self.min_height {
            row = row.min_h(min_h);
        }
        if let Some(py) = self.pad_y {
            row = row.py(py);
        }
        if let Some(border) = self.border_color {
            row = row.border_1().border_color(border);
        }
        if !self.disabled {
            row = row.cursor_pointer().hover(move |s| s.bg(hover_bg));
        }

        // Left / primary content cluster
        if self.start_slot.is_some() || self.child.is_some() {
            let mut left = div().flex_1().min_w_0().flex().items_center().gap(self.gap);
            if let Some(start) = self.start_slot {
                left = left.child(start);
            }
            if let Some(main) = self.child {
                left = left.child(main);
            }
            row = row.child(left);
        }

        // Always-visible trailing slot
        if let Some(end) = self.end_slot {
            row = row.child(end);
        }

        // Hover-revealed trailing slot
        if let (Some(end_hover), Some(grp)) = (self.end_hover_slot, group_name) {
            let is_selected = self.selected;
            row = row.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .opacity(if is_selected { 1.0 } else { 0.0 })
                    .group_hover(grp, |s| s.opacity(1.0))
                    .child(end_hover),
            );
        }

        // Optional overlay child (e.g. bounds-measuring canvas)
        if let Some(overlay) = self.overlay_child {
            row = row.child(overlay);
        }

        // Optional tooltip
        if let Some((title, meta)) = self.tooltip {
            if let Some(meta_text) = meta {
                row = row.tooltip(tooltip_with_meta_view(title, meta_text));
            } else {
                row = row.tooltip(tooltip_view(title));
            }
        }

        // Optional event handlers
        if let Some(handler) = self.on_mouse_down {
            row = row.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                handler(ev, window, cx);
            });
        }
        if let Some(handler) = self.on_hover {
            row = row.on_hover(move |hovered, window, cx| {
                handler(hovered, window, cx);
            });
        }
        if let Some(handler) = self.on_click {
            row = row.on_click(move |ev, window, cx| {
                handler(ev, window, cx);
            });
        }

        row.into_any_element()
    }
}

impl RenderOnce for ListItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        ListItem::render(self, &theme)
    }
}

/// Muted section sub-header used inside menus and pickers (e.g. `"This Window"`, `"Recent Projects"`).
#[derive(IntoElement)]
pub struct ListSubHeader {
    label: SharedString,
    pad_x: Pixels,
    pad_y: Option<Pixels>,
}

impl ListSubHeader {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            pad_x: px(4.0),
            pad_y: None,
        }
    }

    pub fn px(mut self, pad_x: Pixels) -> Self {
        self.pad_x = pad_x;
        self
    }

    pub fn py(mut self, pad_y: Pixels) -> Self {
        self.pad_y = Some(pad_y);
        self
    }

    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        let mut el = div()
            .flex_shrink_0()
            .px(self.pad_x)
            .text_ui_sm()
            .ui_label_line_height()
            .text_color(theme.text.muted)
            .child(self.label);
        if let Some(py) = self.pad_y {
            el = el.py(py);
        }
        el.into_any_element()
    }
}

impl RenderOnce for ListSubHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        ListSubHeader::render(self, &theme)
    }
}

/// Horizontal `1px` subtle divider for separating sections in menus, pickers, and popovers.
#[derive(IntoElement)]
pub struct ListSeparator {
    margin_y: Option<Pixels>,
}

impl Default for ListSeparator {
    fn default() -> Self {
        Self::new()
    }
}

impl ListSeparator {
    pub fn new() -> Self {
        Self { margin_y: None }
    }

    pub fn my(mut self, margin_y: Pixels) -> Self {
        self.margin_y = Some(margin_y);
        self
    }

    pub fn render(self, theme: &GpuiTheme) -> AnyElement {
        let mut el = div()
            .flex_shrink_0()
            .w_full()
            .h(px(1.0))
            .bg(theme.borders.border_subtle);
        if let Some(my) = self.margin_y {
            el = el.my(my);
        }
        el.into_any_element()
    }
}

impl RenderOnce for ListSeparator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        ListSeparator::render(self, &theme)
    }
}

/// Safe scrollable vertical list wrapper: separates the outer `.overflow_y_scroll()` block
/// viewport from the inner `.flex().flex_col()` content column so Taffy never shrinks rows.
pub struct ScrollableList {
    id: SharedString,
    max_height: Pixels,
    gap: Pixels,
    children: Vec<AnyElement>,
}

impl ScrollableList {
    pub fn new(id: impl Into<SharedString>, max_height: Pixels) -> Self {
        Self {
            id: id.into(),
            max_height,
            gap: px(0.0),
            children: Vec::new(),
        }
    }

    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = AnyElement>) -> Self {
        self.children.extend(children);
        self
    }

    pub fn render(self) -> AnyElement {
        let mut inner = div().w_full().flex().flex_col().gap(self.gap);
        for child in self.children {
            inner = inner.child(child);
        }
        let debug_id = self.id.to_string();
        div()
            .id(self.id)
            .debug_selector(move || debug_id.clone())
            .w_full()
            .flex_shrink(1.0)
            .min_h_0()
            .max_h(self.max_height)
            .overflow_y_scroll()
            .child(inner)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{core_theme_to_gpui, GlobalGpuiTheme};
    use uwu_ui_core::theme::presets;

    #[test]
    fn list_item_supports_base_defaults_and_overrides() {
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        let _base = ListItem::new("item-base").child("Base Item").render(&theme);

        let _overridden = ListItem::new("item-override")
            .selected(true)
            .bg(theme.surfaces.mantle)
            .hover_bg(theme.surfaces.surface0)
            .border_color(theme.text.accent)
            .rounded(px(0.0))
            .min_height(px(38.0))
            .px(px(8.0))
            .py(px(5.0))
            .gap(px(10.0))
            .relative()
            .start_slot(div().child("S"))
            .child(div().child("Main"))
            .end_slot(div().child("End"))
            .end_hover_slot(div().child("Hover"))
            .tooltip_with_meta("Title", "Location: /tmp/demo")
            .render(&theme);

        let _header = ListSubHeader::new("This Window").render(&theme);
        let _sep = ListSeparator::new().my(px(3.0)).render(&theme);
        let _scroll = ScrollableList::new("test-scroll", px(160.0))
            .gap(px(2.0))
            .child(div().child("Row 1"))
            .render();
    }

    #[gpui::test]
    fn list_item_render_once_uses_global_theme(cx: &mut gpui::TestAppContext) {
        let theme = core_theme_to_gpui(&presets::light());
        cx.update(|cx| {
            cx.set_global(GlobalGpuiTheme(theme.clone()));
        });
        assert_eq!(LIST_ITEM_HEIGHT, 28.0);
        let _ = ListItem::new("global-item")
            .child("Hello")
            .into_any_element();
        let _ = ListSubHeader::new("Section").into_any_element();
        let _ = ListSeparator::new().into_any_element();
    }
}
