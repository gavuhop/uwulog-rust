//! Pure GPUI Header Search Bar combining DSL-highlighted `TextInput`, Clear button & History trigger.

use crate::components::ui::{ButtonVariant, IconButton, TextInputEntity, TextInputState};
use crate::theme::GpuiTheme;
use gpui::{
    div, px, AnyElement, App, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Styled, Window,
};
use std::rc::Rc;
use uwu_core_keymap::KeyContext;
use uwu_icons::IconName;
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::session::GuiSession;

/// Placeholder prompt shown when the search query buffer is empty.
pub const SEARCH_BAR_PLACEHOLDER: &str =
    "Filter query (e.g. level:error, status:500, time:now..10m)...";

/// Callback invoked when a search bar control emits an [`AppAction`].
pub type SearchBarActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;

/// Renders the interactive header search bar with an `Entity<TextInputEntity>`.
pub(crate) fn render_search_bar_with_entity(
    session: &GuiSession,
    input: &TextInputState,
    _focused: bool,
    theme: &GpuiTheme,
    on_action: Option<SearchBarActionCallback>,
    input_entity: Option<Entity<TextInputEntity>>,
) -> AnyElement {
    let input_el = input_entity
        .map(|entity| entity.into_any_element())
        .unwrap_or_else(|| div().flex_1().min_w_0().into_any_element());

    let autocomplete_open = session.view.search.autocomplete.is_open
        && !session.view.search.autocomplete.suggestions.is_empty();
    let search_key_context = if autocomplete_open {
        KeyContext::Autocomplete
    } else {
        KeyContext::SearchInput
    };

    let mut row = div()
        .id("header-search-bar")
        .key_context(search_key_context.gpui_context_name())
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(input_el);

    let has_query = !input.text().is_empty() || !session.view.search.query.is_empty();
    if has_query {
        let mut clear_btn = IconButton::new("header-search-clear-btn", IconName::Close)
            .size(22.0)
            .variant(ButtonVariant::Ghost)
            .tooltip("Clear Search Query");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            clear_btn = clear_btn.on_click(move |_, window, cx| {
                cb(AppAction::ClearQuery, window, cx);
            });
        }
        row = row.child(
            div()
                .flex_shrink_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(clear_btn.render(theme)),
        );
    }

    let mut history_btn = IconButton::new("header-search-history-btn", IconName::History)
        .size(22.0)
        .variant(ButtonVariant::Ghost)
        .selected(session.view.search.history.is_open)
        .tooltip("Search History (Ctrl+H)");
    if let Some(ref cb) = on_action {
        let cb = Rc::clone(cb);
        history_btn = history_btn.on_click(move |_, window, cx| {
            cb(AppAction::ToggleSearchHistory, window, cx);
        });
    }
    row = row.child(
        div()
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(history_btn.render(theme)),
    );

    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::theme::presets;

    #[tokio::test]
    async fn search_bar_renders_empty_and_populated_states() {
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: "echo hi".to_string(),
            file_path: String::new(),
            working_dir: "/tmp".to_string(),
            capacity: 100,
            display_limit: 50,
        };
        let mut session = GuiSession::new(WorkspaceSession::new(
            "SearchBarTest",
            WorkspaceLocation::local("/tmp"),
            cfg,
        ));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        let empty_input = TextInputState::default();
        let _empty =
            render_search_bar_with_entity(&session, &empty_input, false, &theme, None, None);

        session.view.search.query = "level:error".to_string();
        session.view.search.history.is_open = true;
        let filled_input = TextInputState::new("level:error");
        let _filled =
            render_search_bar_with_entity(&session, &filled_input, true, &theme, None, None);
        assert_eq!(filled_input.text(), "level:error");
    }
}
