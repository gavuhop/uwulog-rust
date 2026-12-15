//! Pure GPUI WSL Distro Picker subview (Stage 6).

use super::helpers::{
    calculate_adaptive_scroll_height, render_inline_error_banner, render_remote_empty_state,
    render_remote_list_row, render_remote_subview_header, RemoteListRowProps,
    RemoteRowClickHandler,
};
use super::{RemoteServersModal, RemoteServersModalEvent};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};
use uwu_icons::IconName;

/// Non-blocking async WSL discovery state held by [`RemoteServersModal`].
#[derive(Debug, Clone, Default)]
pub struct WslDiscoveryState {
    pub in_flight: bool,
    pub loaded: Option<Vec<String>>,
    pub error: Option<String>,
}

impl WslDiscoveryState {
    pub fn reset(&mut self) {
        self.in_flight = false;
        self.loaded = None;
        self.error = None;
    }

    pub fn distros(&self) -> &[String] {
        self.loaded.as_deref().unwrap_or(&[])
    }
}

impl RemoteServersModal {
    /// Renders the interactive WSL Distro Picker subview with non-blocking loading/error/empty states.
    pub(super) fn render_wsl_picker_subview(
        &self,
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
            "remote-wsl-picker",
            Some("Back"),
            IconName::ArrowLeft,
            Some(IconName::Linux),
            "Select WSL Distribution",
            theme,
            Some(back_handler),
        );

        let mut root = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(6.0))
            .child(header);

        if let Some(err) = self.wsl_state.error.as_deref() {
            root = root.child(render_inline_error_banner("wsl-picker-error", err, theme));
        }

        if self.wsl_state.in_flight {
            return root
                .child(render_remote_empty_state(
                    "Detecting WSL distributions...",
                    Some("Scanning installed Windows Subsystem for Linux environments."),
                    theme,
                ))
                .into_any_element();
        }

        let available_distros = self.wsl_state.distros();
        if available_distros.is_empty() {
            return root
                .child(render_remote_empty_state(
                    "No WSL distributions found.",
                    Some("Make sure WSL is installed on Windows."),
                    theme,
                ))
                .into_any_element();
        }

        let scroll_h = calculate_adaptive_scroll_height(
            available_distros.len(),
            30.0,
            max_list_height.max(120.0),
        );
        let mut list = div().w_full().flex().flex_col();

        for (idx, distro) in available_distros.iter().enumerate() {
            let already_added = self.store.find_wsl_connection(distro).is_some();
            let distro_name = distro.clone();
            let click_handler: RemoteRowClickHandler =
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.handle_wsl_select_distro(distro_name.clone(), cx);
                }));

            list = list.child(render_remote_list_row(
                RemoteListRowProps {
                    id: format!("remote-wsl-distro-{idx}"),
                    icon: IconName::Linux,
                    label: distro,
                    end_slot: if already_added { Some("Added") } else { None },
                    is_muted: false,
                    is_destructive: false,
                    is_success: false,
                    is_selected: idx == self.wsl_selected_index,
                },
                theme,
                Some(click_handler),
            ));
        }

        root.child(
            div()
                .id("remote-wsl-distros-scroll")
                .w_full()
                .max_h(px(scroll_h))
                .overflow_y_scroll()
                .child(list),
        )
        .into_any_element()
    }
}
