//! Pure GPUI WSL Distro Picker subview (Stage 6).

use super::helpers::{
    calculate_adaptive_scroll_height, render_inline_error_banner, render_remote_empty_state,
    render_remote_list_row, render_remote_subview_header, RemoteListRowProps,
    RemoteRowClickHandler,
};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, px, AnyElement, App, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window,
};
use std::rc::Rc;
use uwu_core_workspace::WorkspaceStore;
use uwu_icons::IconName;

/// Non-blocking async WSL discovery state held by [`crate::GpuiShellRoot`].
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

/// Callback invoked when the user clicks a WSL distribution to add.
pub type WslSelectCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user clicks Back.
pub type WslBackCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_wsl_picker_subview_interactive`].
#[derive(Default)]
pub struct WslPickerCallbacks {
    pub on_select_distro: Option<WslSelectCallback>,
    pub on_back: Option<WslBackCallback>,
}

/// Renders the WSL Distro Picker subview (stateless smoke-render wrapper).
pub fn render_wsl_picker_subview(
    available_distros: &[String],
    store: &WorkspaceStore,
    theme: &GpuiTheme,
) -> AnyElement {
    render_wsl_picker_subview_interactive(
        available_distros,
        false,
        None,
        0,
        store,
        320.0,
        theme,
        WslPickerCallbacks::default(),
    )
}

/// Renders the interactive WSL Distro Picker subview with non-blocking loading/error/empty states.
#[allow(clippy::too_many_arguments)]
pub fn render_wsl_picker_subview_interactive(
    available_distros: &[String],
    in_flight: bool,
    error_message: Option<&str>,
    selected_index: usize,
    store: &WorkspaceStore,
    max_list_height: f32,
    theme: &GpuiTheme,
    callbacks: WslPickerCallbacks,
) -> AnyElement {
    let back_handler = callbacks.on_back.map(|cb| {
        Box::new(
            move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                cb(window, cx);
            },
        ) as RemoteRowClickHandler
    });

    let header = render_remote_subview_header(
        "remote-wsl-picker",
        Some("Back"),
        IconName::ArrowLeft,
        Some(IconName::Linux),
        "Select WSL Distribution",
        theme,
        back_handler,
    );

    let mut root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(6.0))
        .child(header);

    if let Some(err) = error_message {
        root = root.child(render_inline_error_banner("wsl-picker-error", err, theme));
    }

    if in_flight {
        return root
            .child(render_remote_empty_state(
                "Detecting WSL distributions...",
                Some("Scanning installed Windows Subsystem for Linux environments."),
                theme,
            ))
            .into_any_element();
    }

    if available_distros.is_empty() {
        return root
            .child(render_remote_empty_state(
                "No WSL distributions found.",
                Some("Make sure WSL is installed on Windows."),
                theme,
            ))
            .into_any_element();
    }

    let scroll_h =
        calculate_adaptive_scroll_height(available_distros.len(), 30.0, max_list_height.max(120.0));
    let mut list = div().w_full().flex().flex_col();

    for (idx, distro) in available_distros.iter().enumerate() {
        let already_added = store.find_wsl_connection(distro).is_some();
        let click_handler = callbacks.on_select_distro.as_ref().map(|cb| {
            let cb = Rc::clone(cb);
            let distro_name = distro.clone();
            Box::new(
                move |_ev: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    cb(distro_name.clone(), window, cx);
                },
            ) as RemoteRowClickHandler
        });

        list = list.child(render_remote_list_row(
            RemoteListRowProps {
                id: format!("remote-wsl-distro-{idx}"),
                icon: IconName::Linux,
                label: distro,
                end_slot: if already_added { Some("Added") } else { None },
                is_muted: false,
                is_destructive: false,
                is_success: false,
                is_selected: idx == selected_index,
            },
            theme,
            click_handler,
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
