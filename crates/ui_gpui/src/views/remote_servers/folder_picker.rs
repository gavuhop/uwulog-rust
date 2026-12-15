//! Pure GPUI Remote Folder Picker subview (Stage 6).

use super::helpers::{
    calculate_adaptive_scroll_height, get_dir_and_suffix, join_unix_path,
    render_remote_empty_state, render_remote_list_row, render_remote_subview_header,
    RemoteListRowProps, RemoteRowClickHandler,
};
use super::types::FolderPickerState;
use super::{RemoteServersModal, RemoteServersModalEvent};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};
use uwu_icons::IconName;

/// Filters `state.entries` case-insensitively by the trailing path suffix of `state.path_query`.
pub fn filter_folder_entries(state: &FolderPickerState) -> Vec<String> {
    let (_dir, suffix) = get_dir_and_suffix(&state.path_query);
    let filter = suffix.to_lowercase();
    state
        .entries
        .iter()
        .filter(|entry| filter.is_empty() || entry.to_lowercase().contains(&filter))
        .cloned()
        .collect()
}

/// Computes `(dir, suffix, matched_folders, show_open_this_dir, total_items)` consistently
/// for both rendering and keyboard navigation (`Up`/`Down`/`Tab`/`Enter`).
pub fn folder_picker_view_items(
    state: &FolderPickerState,
) -> (String, String, Vec<String>, bool, usize) {
    let (dir, suffix) = get_dir_and_suffix(&state.path_query);
    let matched = filter_folder_entries(state);
    let show_open_this_dir = suffix.trim().is_empty();
    let total = if show_open_this_dir {
        1 + matched.len()
    } else {
        matched.len()
    };
    (dir, suffix, matched, show_open_this_dir, total)
}

impl RemoteServersModal {
    /// Renders the interactive Remote Folder Picker subview with path input, Tab drill-down hints,
    /// and click-to-open directory rows.
    pub(super) fn render_folder_picker_subview(
        &self,
        folder_state: &FolderPickerState,
        max_list_height: f32,
        theme: &GpuiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let back_handler: RemoteRowClickHandler = Box::new(cx.listener(|this, _, _, cx| {
            if !this.step_back(cx) {
                cx.emit(RemoteServersModalEvent::Close);
            }
        }));

        let header = render_remote_subview_header(
            "remote-folder-picker",
            Some("Back"),
            IconName::ArrowLeft,
            Some(folder_state.server.icon()),
            folder_state.server.display_name(),
            theme,
            Some(back_handler),
        );

        let (dir, _suffix, matched_folders, show_open_this_dir, total_items) =
            folder_picker_view_items(folder_state);
        let scroll_h =
            calculate_adaptive_scroll_height(total_items, 29.0, max_list_height.max(110.0));

        let mut list = div().w_full().flex().flex_col();

        let mut current_ix = 0;

        if show_open_this_dir {
            let target = dir.clone();
            let click_handler: RemoteRowClickHandler =
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.handle_folder_open_dir(target.clone(), cx);
                }));

            list = list.child(render_remote_list_row(
                RemoteListRowProps {
                    id: "remote-folder-open-this-dir".to_string(),
                    icon: IconName::Return,
                    label: "open this directory",
                    end_slot: Some(&dir),
                    is_muted: false,
                    is_destructive: false,
                    is_success: false,
                    is_selected: folder_state.selected_index == current_ix,
                },
                theme,
                Some(click_handler),
            ));
            current_ix += 1;
        }

        for (idx, folder) in matched_folders.iter().enumerate() {
            let target = join_unix_path(&dir, folder);
            let click_handler: RemoteRowClickHandler =
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.handle_folder_open_dir(target.clone(), cx);
                }));

            list = list.child(render_remote_list_row(
                RemoteListRowProps {
                    id: format!("remote-folder-entry-{idx}"),
                    icon: IconName::Folder,
                    label: folder,
                    end_slot: Some("Tab to browse"),
                    is_muted: false,
                    is_destructive: false,
                    is_success: false,
                    is_selected: folder_state.selected_index == current_ix,
                },
                theme,
                Some(click_handler),
            ));
            current_ix += 1;
        }

        if total_items == 0 {
            list = list.child(render_remote_empty_state(
                if self.folder_loading {
                    "Loading remote folders..."
                } else {
                    "No matching folders"
                },
                None,
                theme,
            ));
        }

        let mut root = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(6.0))
            .child(header)
            .child(self.folder_path_input.clone())
            .child(div().w_full().h(px(1.0)).bg(theme.borders.border_subtle));

        if self.folder_loading && total_items > 0 {
            root = root.child(
                div()
                    .px(ui_rem(6.0))
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.muted)
                    .child("Loading directories..."),
            );
        }

        root.child(
            div()
                .id("remote-folder-picker-scroll")
                .w_full()
                .max_h(px(scroll_h))
                .overflow_y_scroll()
                .child(list),
        )
        .into_any_element()
    }
}
