//! Core pure-GPUI primitive widgets (no external component library).

use gpui::Styled;

pub mod badge;
pub mod button;
pub mod card;
pub mod input;
pub mod label;
pub mod list_item;
pub mod modal;
pub mod popover;
pub mod tooltip;

pub use badge::CountBadge;
pub use button::{
    AppButton, ButtonIcon, ButtonVariant, IconButton, TabButton, BUTTON_HEIGHT_NORMAL,
    BUTTON_HEIGHT_SMALL,
};
pub use card::{render_card, render_titled_card, Card};
pub use input::{
    sanitize_single_line_text, tokenize_filter_dsl, DslHighlightSpan, DslTokenKind,
    PaintedLineMetrics, TextInput, TextInputEntity, TextInputEvent, TextInputLineElement,
    TextInputPaintHandler, TextInputState,
};
pub use label::{Headline, Label, LabelColor, LabelSize, LineHeightStyle};
pub use list_item::{ListItem, ListSeparator, ListSubHeader, ScrollableList, LIST_ITEM_HEIGHT};
pub use modal::{ModalContainer, ModalResponse};
pub use popover::{track_element_bounds, PopoverContainer, PopoverResponse};
pub use tooltip::{tooltip_view, tooltip_with_meta_view, Tooltip};

/// Horizontally stacks elements. Sets `flex()`, `flex_row()`, `items_center()`.
#[track_caller]
#[inline]
pub fn h_flex() -> gpui::Div {
    gpui::div().flex().flex_row().items_center()
}

/// Vertically stacks elements. Sets `flex()`, `flex_col()`.
#[track_caller]
#[inline]
pub fn v_flex() -> gpui::Div {
    gpui::div().flex().flex_col()
}
