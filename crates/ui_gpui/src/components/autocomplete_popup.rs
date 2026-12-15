//! Pure GPUI Autocomplete Popup component rendered below the header search bar.

use crate::components::ui::{
    Label, LabelColor, LabelSize, LineHeightStyle, ListItem, PopoverContainer,
};
use crate::theme::GpuiTheme;
use crate::views::TITLEBAR_HEIGHT;
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    StatefulInteractiveElement, Styled, Window,
};
use std::rc::Rc;
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::{SuggestionItem, SuggestionKind};

const DEFAULT_POPUP_ANCHOR_X: f32 = 220.0;
const DEFAULT_POPUP_ANCHOR_Y: f32 = TITLEBAR_HEIGHT + 6.0;
const DEFAULT_POPUP_WIDTH: f32 = 380.0;
const ROW_HEIGHT: f32 = 28.0;
const MAX_KEY_LIST_HEIGHT: f32 = 280.0;

/// Callback invoked when the user clicks an autocomplete suggestion row.
pub type AutocompleteSelectCallback =
    Rc<dyn Fn(usize, SuggestionItem, &mut Window, &mut App) + 'static>;

/// Callback invoked when the user hovers an autocomplete suggestion row (Zed Ghost List sync).
pub type AutocompleteHoverCallback = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;

/// Callback invoked when the user dismisses the autocomplete popup by clicking outside.
pub type AutocompleteDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// View model projected from [`GuiSession::view::search::autocomplete`].
#[derive(Debug, Clone)]
pub struct AutocompletePopupModel {
    pub is_open: bool,
    pub items: Vec<SuggestionItem>,
    pub selected_index: usize,
}

impl AutocompletePopupModel {
    pub fn from_session(session: &GuiSession) -> Self {
        let ac = &session.view.search.autocomplete;
        let is_open = ac.is_open && !ac.suggestions.is_empty();
        let selected_index = if ac.suggestions.is_empty() {
            0
        } else {
            ac.selected_index.min(ac.suggestions.len() - 1)
        };
        Self {
            is_open,
            items: ac.suggestions.clone(),
            selected_index,
        }
    }
}

/// Renders the pure GPUI autocomplete dropdown popup when active in `session`.
pub fn render_autocomplete_popup(session: &GuiSession, theme: &GpuiTheme) -> Option<AnyElement> {
    render_autocomplete_popup_interactive(session, theme, None, None, None, None, None, None)
}

/// Renders the interactive pure GPUI autocomplete popup with viewport clamping, hover sync,
/// keyboard scroll tracking, and click callbacks.
#[allow(clippy::too_many_arguments)]
pub fn render_autocomplete_popup_interactive(
    session: &GuiSession,
    theme: &GpuiTheme,
    anchor: Option<(f32, f32, f32)>,
    viewport_size: Option<(f32, f32)>,
    on_select: Option<AutocompleteSelectCallback>,
    on_hover: Option<AutocompleteHoverCallback>,
    on_dismiss: Option<AutocompleteDismissCallback>,
    scroll_handle: Option<&ScrollHandle>,
) -> Option<AnyElement> {
    let model = AutocompletePopupModel::from_session(session);
    if !model.is_open || model.items.is_empty() {
        return None;
    }

    let is_syntax = model
        .items
        .first()
        .is_some_and(|item| item.kind == SuggestionKind::OperatorOrValue);

    let (anchor_x, anchor_y, width) = anchor.unwrap_or((
        DEFAULT_POPUP_ANCHOR_X,
        DEFAULT_POPUP_ANCHOR_Y,
        DEFAULT_POPUP_WIDTH,
    ));
    let clamped_width = match viewport_size {
        Some((vw, _)) => width.min((vw - 16.0).max(180.0)),
        None => width,
    };

    let raw_height = (model.items.len() as f32 * (ROW_HEIGHT + 2.0)) + 16.0;
    let max_height = if is_syntax {
        raw_height
    } else {
        raw_height.min(MAX_KEY_LIST_HEIGHT)
    };

    let mut list = div()
        .id("autocomplete-popup-list")
        .w_full()
        .flex()
        .flex_col();

    if !is_syntax && raw_height > MAX_KEY_LIST_HEIGHT {
        list = list
            .max_h(px(MAX_KEY_LIST_HEIGHT - 16.0))
            .overflow_y_scroll();
    }
    if let Some(handle) = scroll_handle {
        list = list.track_scroll(handle);
    }

    for (idx, item) in model.items.into_iter().enumerate() {
        let is_selected = idx == model.selected_index;

        let mut left = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(6.0));

        if !item.op_symbol.is_empty() {
            left = left.child(
                div().w(px(34.0)).flex_shrink_0().child(
                    Label::new(item.op_symbol)
                        .color(LabelColor::Accent)
                        .line_height_style(LineHeightStyle::UiLabel)
                        .single_line(),
                ),
            );
        }

        left = left.child(
            div().flex_1().min_w_0().child(
                Label::new(item.action_name.clone())
                    .color(LabelColor::Primary)
                    .line_height_style(LineHeightStyle::UiLabel)
                    .truncate(),
            ),
        );

        let right = div().flex_shrink_0().child(
            Label::new(item.example_syntax.clone())
                .size(LabelSize::Small)
                .color(LabelColor::Muted)
                .line_height_style(LineHeightStyle::UiLabel)
                .single_line(),
        );

        let mut row = ListItem::new(format!("autocomplete-item-{idx}"))
            .selected(is_selected)
            .gap(px(8.0))
            .child(left)
            .end_slot(right);

        if let Some(ref cb) = on_select {
            let select_cb = Rc::clone(cb);
            let item_clone = item.clone();
            row = row.on_click(move |_, window, cx| {
                select_cb(idx, item_clone.clone(), window, cx);
            });
        }
        if let Some(ref cb) = on_hover {
            let hover_cb = Rc::clone(cb);
            row = row.on_hover(move |hovered, window, cx| {
                if *hovered {
                    hover_cb(idx, window, cx);
                }
            });
        }

        list = list.child(row.render(theme));
    }

    let mut popover = PopoverContainer::new("search-autocomplete-popup", anchor_x, anchor_y)
        .width(clamped_width)
        .max_height(max_height)
        .backdrop_top(TITLEBAR_HEIGHT);

    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    Some(popover.render(theme, list.into_any_element()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_schema::FieldType;
    use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::state::generate_suggestions;
    use uwu_ui_core::theme::presets;

    #[tokio::test]
    async fn autocomplete_popup_clamps_selected_index_and_hides_when_closed() {
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: String::new(),
            file_path: String::new(),
            working_dir: String::new(),
            capacity: 100,
            display_limit: 50,
        };
        let mut session = GuiSession::new(WorkspaceSession::new(
            "ACTest",
            WorkspaceLocation::local("/tmp"),
            cfg,
        ));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        assert!(render_autocomplete_popup(&session, &theme).is_none());

        session
            .view
            .search
            .sync_schema([("level".to_string(), FieldType::Text)]);
        session.view.search.query = "level:".to_string();
        let fields = session.view.search.get_available_fields();
        let (suggestions, range) = generate_suggestions(&session.view.search.query, &fields);
        session.view.search.autocomplete.suggestions = suggestions;
        session.view.search.autocomplete.active_token_range = range;
        session.view.search.autocomplete.is_open = true;
        session.view.search.autocomplete.selected_index = 999;

        let model = AutocompletePopupModel::from_session(&session);
        assert!(model.is_open);
        assert_eq!(model.selected_index, model.items.len() - 1);
        assert!(render_autocomplete_popup_interactive(
            &session,
            &theme,
            None,
            Some((800.0, 500.0)),
            None,
            None,
            None,
            None,
        )
        .is_some());
    }
}
