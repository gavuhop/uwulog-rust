//! Pure GPUI Search History Popup component rendered below the header search bar.

use crate::components::ui::{AppButton, ButtonVariant, PopoverContainer};
use crate::theme::{ui_rem, GpuiTheme};
use crate::views::TITLEBAR_HEIGHT;
use gpui::{
    div, px, transparent_black, AnyElement, App, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::rc::Rc;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::session::GuiSession;

const DEFAULT_POPUP_ANCHOR_X: f32 = 220.0;
const DEFAULT_POPUP_ANCHOR_Y: f32 = TITLEBAR_HEIGHT + 6.0;
const DEFAULT_POPUP_WIDTH: f32 = 380.0;
const ROW_HEIGHT: f32 = 26.0;

/// Callback invoked when the user clicks a recorded search history entry.
pub type HistorySelectCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;

/// Callback invoked when the user clicks the "Clear" button inside the history popup.
pub type HistoryClearCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callback invoked when the user clicks outside the history popup.
pub type HistoryDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// View model projected from [`GuiSession::view::search::history`].
#[derive(Debug, Clone)]
pub struct HistoryPopupModel {
    pub is_open: bool,
    pub entries: Vec<String>,
}

impl HistoryPopupModel {
    pub fn from_session(session: &GuiSession) -> Self {
        Self {
            is_open: session.view.search.history.is_open,
            entries: session.view.search.history.entries.clone(),
        }
    }
}

/// Renders the pure GPUI search history dropdown popup when open in `session`.
pub fn render_history_popup(session: &GuiSession, theme: &GpuiTheme) -> Option<AnyElement> {
    render_history_popup_interactive(session, theme, None, None, None, None, None)
}

/// Renders the interactive pure GPUI search history popup with viewport clamping and click callbacks.
#[allow(clippy::too_many_arguments)]
pub fn render_history_popup_interactive(
    session: &GuiSession,
    theme: &GpuiTheme,
    anchor: Option<(f32, f32, f32)>,
    viewport_size: Option<(f32, f32)>,
    on_select: Option<HistorySelectCallback>,
    on_clear: Option<HistoryClearCallback>,
    on_dismiss: Option<HistoryDismissCallback>,
) -> Option<AnyElement> {
    let model = HistoryPopupModel::from_session(session);
    if !model.is_open {
        return None;
    }

    let (anchor_x, anchor_y, width) = anchor.unwrap_or((
        DEFAULT_POPUP_ANCHOR_X,
        DEFAULT_POPUP_ANCHOR_Y,
        DEFAULT_POPUP_WIDTH,
    ));
    let clamped_width = match viewport_size {
        Some((vw, _)) => width.min((vw - 16.0).max(180.0)),
        None => width,
    };

    let entry_count = model.entries.len().max(1);
    let approx_height = ((entry_count as f32) * (ROW_HEIGHT + 2.0) + 52.0).min(340.0);

    let mut header = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(
                    gpui_svg(IconName::History)
                        .size(px(13.0))
                        .text_color(theme.text.accent)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .text_size(ui_rem(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text.accent)
                        .child("Search History"),
                ),
        );

    if !model.entries.is_empty() {
        let mut clear_btn = AppButton::new("history-clear-all-btn")
            .label("Clear")
            .small()
            .variant(ButtonVariant::Danger);
        if let Some(clear_cb) = on_clear {
            clear_btn = clear_btn.on_click(move |_, window, cx| clear_cb(window, cx));
        }
        header = header.child(clear_btn.render(theme));
    }

    let mut body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(header)
        .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle));

    if model.entries.is_empty() {
        body = body.child(
            div()
                .px(px(6.0))
                .py(px(4.0))
                .text_size(ui_rem(11.0))
                .text_color(theme.text.muted)
                .child("No search history yet."),
        );
    } else {
        let hover_bg = theme.log.row_selected;
        let mut list = div()
            .id("history-popup-entries")
            .w_full()
            .max_h(px(260.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0));

        for (idx, entry) in model.entries.into_iter().enumerate() {
            let mut row = div()
                .id(SharedString::from(format!("history-entry-{idx}")))
                .w_full()
                .h(px(ROW_HEIGHT))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .bg(transparent_black())
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg));

            if let Some(ref cb) = on_select {
                let select_cb = Rc::clone(cb);
                let chosen = entry.clone();
                row = row.on_click(move |_, window, cx| {
                    select_cb(chosen.clone(), window, cx);
                });
            }

            row = row
                .child(
                    gpui_svg(IconName::MagnifyingGlass)
                        .size(px(12.0))
                        .text_color(theme.text.muted)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(ui_rem(12.0))
                        .text_color(theme.text.primary)
                        .child(entry),
                );

            list = list.child(row);
        }

        body = body.child(list);
    }

    let mut popover = PopoverContainer::new("search-history-popup", anchor_x, anchor_y)
        .width(clamped_width)
        .max_height(approx_height)
        .backdrop_top(TITLEBAR_HEIGHT);

    if let Some((vw, vh)) = viewport_size {
        popover = popover.viewport_size(vw, vh);
    }
    if let Some(dismiss_cb) = on_dismiss {
        popover = popover.on_dismiss(move |window, cx| dismiss_cb(window, cx));
    }

    Some(popover.render(theme, body.into_any_element()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::theme::presets;

    #[tokio::test]
    async fn history_popup_renders_empty_and_newest_first_entries() {
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: String::new(),
            file_path: String::new(),
            working_dir: String::new(),
            capacity: 100,
            display_limit: 50,
        };
        let mut session = GuiSession::new(WorkspaceSession::new(
            "HistoryTest",
            WorkspaceLocation::local("/tmp"),
            cfg,
        ));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        assert!(render_history_popup(&session, &theme).is_none());

        session.view.search.history.is_open = true;
        assert!(render_history_popup(&session, &theme).is_some());

        session.view.search.history.record("first:query");
        session.view.search.history.record("second:query");
        let model = HistoryPopupModel::from_session(&session);
        assert_eq!(model.entries, vec!["second:query", "first:query"]);
        assert!(render_history_popup(&session, &theme).is_some());
    }
}
