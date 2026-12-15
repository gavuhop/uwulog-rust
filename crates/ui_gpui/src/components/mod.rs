//! Pure GPUI reusable UI components & popups.

pub mod autocomplete_popup;
pub mod history_popup;
pub mod menu_popup;
pub mod ui;

pub use autocomplete_popup::{
    render_autocomplete_popup, render_autocomplete_popup_interactive, AutocompleteDismissCallback,
    AutocompleteHoverCallback, AutocompletePopupModel, AutocompleteSelectCallback,
};
pub use history_popup::{
    render_history_popup, render_history_popup_interactive, HistoryClearCallback,
    HistoryDismissCallback, HistoryPopupModel, HistorySelectCallback,
};
pub use menu_popup::{
    build_main_menu_items, render_main_menu_popup, render_main_menu_popup_interactive,
    MainMenuCallbacks, MenuActionItem, ThemeSubmenuPreviewState,
};
