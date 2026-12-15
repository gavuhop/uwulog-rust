//! Pure GPUI Launch / Configure Log Source modal (Stage 5).

use crate::components::ui::card::render_titled_card;
use crate::components::ui::{AppButton, ButtonVariant, ModalContainer, TextInput, TextInputState};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, AnyElement, App, Bounds, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, Styled, Window,
};
use std::rc::Rc;
use uwu_core_keymap::{KeyAction, KeyContext, KeymapManager};
use uwu_core_workspace::{SourceConfig, SourceType};
use uwu_icons::{gpui_svg, IconName};

/// Editable field identifier inside the Launch / Configure Source modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchModalField {
    Command,
    FilePath,
    WorkingDir,
    Capacity,
    DisplayLimit,
}

impl LaunchModalField {
    /// Returns the ordered focusable fields for Tab cycling given `source_type`.
    pub const fn ordered_for(source_type: SourceType) -> [Self; 4] {
        match source_type {
            SourceType::Process => [
                Self::Command,
                Self::WorkingDir,
                Self::Capacity,
                Self::DisplayLimit,
            ],
            SourceType::File => [
                Self::FilePath,
                Self::WorkingDir,
                Self::Capacity,
                Self::DisplayLimit,
            ],
        }
    }
}

/// Input states for all editable fields in the Launch modal.
#[derive(Debug, Clone)]
pub struct LaunchModalInputs {
    pub focused_field: LaunchModalField,
    pub command: TextInputState,
    pub file_path: TextInputState,
    pub working_dir: TextInputState,
    pub capacity: TextInputState,
    pub display_limit: TextInputState,
}

impl Default for LaunchModalInputs {
    fn default() -> Self {
        Self::from_config(&SourceConfig::default())
    }
}

impl LaunchModalInputs {
    /// Initializes all modal text inputs from a [`SourceConfig`] snapshot.
    pub fn from_config(config: &SourceConfig) -> Self {
        let focused_field = match config.source_type {
            SourceType::Process => LaunchModalField::Command,
            SourceType::File => LaunchModalField::FilePath,
        };
        Self {
            focused_field,
            command: TextInputState::new(config.command_str.clone()),
            file_path: TextInputState::new(config.file_path.clone()),
            working_dir: TextInputState::new(config.working_dir.clone()),
            capacity: TextInputState::new(config.capacity.to_string()),
            display_limit: TextInputState::new(config.display_limit.to_string()),
        }
    }

    /// Returns an immutable reference to the input state for `field`.
    pub fn field(&self, field: LaunchModalField) -> &TextInputState {
        match field {
            LaunchModalField::Command => &self.command,
            LaunchModalField::FilePath => &self.file_path,
            LaunchModalField::WorkingDir => &self.working_dir,
            LaunchModalField::Capacity => &self.capacity,
            LaunchModalField::DisplayLimit => &self.display_limit,
        }
    }

    /// Returns a mutable reference to the input state for `field`.
    pub fn field_mut(&mut self, field: LaunchModalField) -> &mut TextInputState {
        match field {
            LaunchModalField::Command => &mut self.command,
            LaunchModalField::FilePath => &mut self.file_path,
            LaunchModalField::WorkingDir => &mut self.working_dir,
            LaunchModalField::Capacity => &mut self.capacity,
            LaunchModalField::DisplayLimit => &mut self.display_limit,
        }
    }

    /// Returns an immutable reference to the currently focused input.
    pub fn active(&self) -> &TextInputState {
        self.field(self.focused_field)
    }

    /// Returns a mutable reference to the currently focused input.
    pub fn active_mut(&mut self) -> &mut TextInputState {
        self.field_mut(self.focused_field)
    }
}

/// Callback invoked when the user switches source type tab (`Process` vs `File`).
pub type LaunchSourceTypeCallback = Rc<dyn Fn(SourceType, &mut Window, &mut App) + 'static>;
/// Callback invoked when the user focuses one of the editable text inputs.
pub type LaunchFocusFieldCallback = Rc<dyn Fn(LaunchModalField, &mut Window, &mut App) + 'static>;
/// Callback invoked when stepping capacity or display limit by a signed delta.
pub type LaunchAdjustMetricCallback = Rc<dyn Fn(isize, &mut Window, &mut App) + 'static>;
/// Callback invoked during paint of an input to register IME bounds.
pub type LaunchInputPaintCallback =
    Rc<dyn Fn(LaunchModalField, Bounds<Pixels>, &mut Window, &mut App) + 'static>;
/// Callback invoked when the Launch modal requests Apply or Cancel/Dismiss.
pub type LaunchActionCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_launch_modal_interactive`].
#[derive(Default)]
pub struct LaunchModalCallbacks {
    pub on_select_source_type: Option<LaunchSourceTypeCallback>,
    pub on_focus_field: Option<LaunchFocusFieldCallback>,
    pub on_adjust_capacity: Option<LaunchAdjustMetricCallback>,
    pub on_adjust_display_limit: Option<LaunchAdjustMetricCallback>,
    pub on_input_paint: Option<LaunchInputPaintCallback>,
    pub on_apply: Option<LaunchActionCallback>,
    pub on_cancel: Option<LaunchActionCallback>,
}

/// Minimum allowed ring buffer capacity.
pub const MIN_CAPACITY: usize = 1;
/// Maximum allowed ring buffer capacity.
pub const MAX_CAPACITY: usize = 50_000_000;
/// Minimum allowed table display limit.
pub const MIN_DISPLAY_LIMIT: usize = 1;
/// Maximum allowed table display limit.
pub const MAX_DISPLAY_LIMIT: usize = 50_000;

/// Validates a draft [`SourceConfig`] before applying it to a workspace session.
pub fn validate_launch_draft(draft: &SourceConfig) -> Result<(), String> {
    if draft.capacity < MIN_CAPACITY || draft.capacity > MAX_CAPACITY {
        return Err(format!(
            "RingBuffer capacity must be between {MIN_CAPACITY} and {MAX_CAPACITY}."
        ));
    }
    if draft.display_limit < MIN_DISPLAY_LIMIT || draft.display_limit > MAX_DISPLAY_LIMIT {
        return Err(format!(
            "Display limit must be between {MIN_DISPLAY_LIMIT} and {MAX_DISPLAY_LIMIT}."
        ));
    }
    match draft.source_type {
        SourceType::Process => {
            if draft.command_str.trim().is_empty() {
                return Err("Command string cannot be empty in Process mode.".to_string());
            }
        }
        SourceType::File => {
            if draft.file_path.trim().is_empty() {
                return Err("Log file path cannot be empty in File mode.".to_string());
            }
        }
    }
    Ok(())
}

/// Renders the stateless Launch / Configure Source modal (used for tests and fallback overlays).
pub fn render_launch_modal(
    draft: &SourceConfig,
    keymap: &KeymapManager,
    theme: &GpuiTheme,
) -> AnyElement {
    let inputs = LaunchModalInputs::from_config(draft);
    let validation_error = validate_launch_draft(draft).err();
    render_launch_modal_interactive(
        draft,
        &inputs,
        validation_error.as_deref(),
        keymap,
        None,
        theme,
        LaunchModalCallbacks::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_modal_text_input(
    id: &str,
    field: LaunchModalField,
    placeholder: &str,
    state: &TextInputState,
    focused: bool,
    width: Option<f32>,
    theme: &GpuiTheme,
    on_focus: Option<&LaunchFocusFieldCallback>,
    on_paint: Option<&LaunchInputPaintCallback>,
) -> AnyElement {
    let mut input = TextInput::new(id)
        .placeholder(placeholder)
        .bordered()
        .height(26.0);
    if let Some(w) = width {
        input = input.width(w);
    }
    if let Some(cb) = on_focus {
        let cb = Rc::clone(cb);
        input = input.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(field, window, cx);
        });
    }
    if focused {
        if let Some(paint_cb) = on_paint {
            let paint_cb = Rc::clone(paint_cb);
            input = input.on_paint(Box::new(move |bounds, window, cx| {
                paint_cb(field, bounds, window, cx);
            }));
        }
    }
    input.render(state, focused, theme)
}

/// Renders the interactive pure GPUI Launch / Configure Source modal with mode tabs,
/// editable inputs, capacity/display limit controls, inline validation error banner,
/// and wired Cancel / Apply buttons.
#[allow(clippy::too_many_arguments)]
pub fn render_launch_modal_interactive(
    draft: &SourceConfig,
    inputs: &LaunchModalInputs,
    validation_error: Option<&str>,
    keymap: &KeymapManager,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    callbacks: LaunchModalCallbacks,
) -> AnyElement {
    // 1. Performance card (Capacity & Display Limit)
    let mut cap_minus = AppButton::new("launch-cap-minus")
        .label("-")
        .small()
        .bordered();
    if let Some(ref cb) = callbacks.on_adjust_capacity {
        let cb = Rc::clone(cb);
        cap_minus = cap_minus.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(-10_000, window, cx);
        });
    }
    let mut cap_plus = AppButton::new("launch-cap-plus")
        .label("+")
        .small()
        .bordered();
    if let Some(ref cb) = callbacks.on_adjust_capacity {
        let cb = Rc::clone(cb);
        cap_plus = cap_plus.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(10_000, window, cx);
        });
    }

    let capacity_row = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(ui_rem(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.primary)
                .child("RingBuffer Capacity (-C):"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(ui_rem(4.0))
                .child(cap_minus.render(theme))
                .child(build_modal_text_input(
                    "launch-capacity-input",
                    LaunchModalField::Capacity,
                    "100000",
                    &inputs.capacity,
                    inputs.focused_field == LaunchModalField::Capacity,
                    Some(110.0),
                    theme,
                    callbacks.on_focus_field.as_ref(),
                    callbacks.on_input_paint.as_ref(),
                ))
                .child(cap_plus.render(theme)),
        );

    let mut limit_minus = AppButton::new("launch-limit-minus")
        .label("-")
        .small()
        .bordered();
    if let Some(ref cb) = callbacks.on_adjust_display_limit {
        let cb = Rc::clone(cb);
        limit_minus = limit_minus.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(-1_000, window, cx);
        });
    }
    let mut limit_plus = AppButton::new("launch-limit-plus")
        .label("+")
        .small()
        .bordered();
    if let Some(ref cb) = callbacks.on_adjust_display_limit {
        let cb = Rc::clone(cb);
        limit_plus = limit_plus.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(1_000, window, cx);
        });
    }

    let display_limit_row = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(ui_rem(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.primary)
                .child("Display Limit (-n):"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(ui_rem(4.0))
                .child(limit_minus.render(theme))
                .child(build_modal_text_input(
                    "launch-display-limit-input",
                    LaunchModalField::DisplayLimit,
                    "50000",
                    &inputs.display_limit,
                    inputs.focused_field == LaunchModalField::DisplayLimit,
                    Some(110.0),
                    theme,
                    callbacks.on_focus_field.as_ref(),
                    callbacks.on_input_paint.as_ref(),
                ))
                .child(limit_plus.render(theme)),
        );

    let perf_card = render_titled_card(
        theme,
        "System Engine Performance",
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(8.0))
            .pt(ui_rem(4.0))
            .child(capacity_row)
            .child(display_limit_row)
            .into_any_element(),
    );

    // 2. Data Ingestion Source card
    let mut process_tab = AppButton::new("launch-tab-process")
        .label("Process Exec (-c)")
        .icon(IconName::Terminal)
        .full_width()
        .variant(if draft.source_type == SourceType::Process {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Ghost
        });
    if let Some(ref cb) = callbacks.on_select_source_type {
        let cb = Rc::clone(cb);
        process_tab = process_tab.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(SourceType::Process, window, cx);
        });
    }

    let mut file_tab = AppButton::new("launch-tab-file")
        .label("File Tail (-f)")
        .icon(IconName::File)
        .full_width()
        .variant(if draft.source_type == SourceType::File {
            ButtonVariant::Selected
        } else {
            ButtonVariant::Ghost
        });
    if let Some(ref cb) = callbacks.on_select_source_type {
        let cb = Rc::clone(cb);
        file_tab = file_tab.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(SourceType::File, window, cx);
        });
    }

    let mode_tabs = div()
        .w_full()
        .p(ui_rem(2.0))
        .rounded(ui_rem(5.0))
        .bg(theme.surfaces.crust)
        .border_1()
        .border_color(theme.borders.border_subtle)
        .flex()
        .items_center()
        .gap(ui_rem(4.0))
        .child(div().flex_1().child(process_tab.render(theme)))
        .child(div().flex_1().child(file_tab.render(theme)));

    let primary_field = match draft.source_type {
        SourceType::Process => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(4.0))
            .child(
                div()
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.primary)
                    .child("Command string:"),
            )
            .child(div().w_full().flex().child(build_modal_text_input(
                "launch-command-input",
                LaunchModalField::Command,
                "e.g. go run main.go",
                &inputs.command,
                inputs.focused_field == LaunchModalField::Command,
                None,
                theme,
                callbacks.on_focus_field.as_ref(),
                callbacks.on_input_paint.as_ref(),
            ))),
        SourceType::File => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(4.0))
            .child(
                div()
                    .text_size(ui_rem(12.0))
                    .text_color(theme.text.primary)
                    .child("Log file path:"),
            )
            .child(div().w_full().flex().child(build_modal_text_input(
                "launch-file-path-input",
                LaunchModalField::FilePath,
                "e.g. /var/log/app.log",
                &inputs.file_path,
                inputs.focused_field == LaunchModalField::FilePath,
                None,
                theme,
                callbacks.on_focus_field.as_ref(),
                callbacks.on_input_paint.as_ref(),
            ))),
    };

    let workdir_field = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(4.0))
        .child(
            div()
                .text_size(ui_rem(12.0))
                .text_color(theme.text.primary)
                .child("Working directory:"),
        )
        .child(div().w_full().flex().child(build_modal_text_input(
            "launch-workdir-input",
            LaunchModalField::WorkingDir,
            "e.g. /path/to/workspace",
            &inputs.working_dir,
            inputs.focused_field == LaunchModalField::WorkingDir,
            None,
            theme,
            callbacks.on_focus_field.as_ref(),
            callbacks.on_input_paint.as_ref(),
        )));

    let source_card = render_titled_card(
        theme,
        "Data Ingestion Source",
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(10.0))
            .pt(ui_rem(4.0))
            .child(mode_tabs)
            .child(primary_field)
            .child(workdir_field)
            .into_any_element(),
    );

    let mut body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(10.0))
        .child(perf_card)
        .child(source_card);

    if let Some(err_msg) = validation_error {
        body = body.child(
            div()
                .id("launch-modal-error-banner")
                .w_full()
                .px(ui_rem(10.0))
                .py(ui_rem(7.0))
                .rounded(ui_rem(4.0))
                .bg(theme.status.error_bg)
                .border_1()
                .border_color(theme.status.error)
                .flex()
                .items_center()
                .gap(ui_rem(6.0))
                .child(
                    gpui_svg(IconName::AlertTriangle)
                        .size(ui_rem(14.0))
                        .text_color(theme.status.error)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(ui_rem(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.status.error)
                        .child(err_msg.to_string()),
                ),
        );
    }

    let confirm_hint = keymap
        .get_label_str(&KeyAction::ConfirmSelection, KeyContext::Modal)
        .unwrap_or("Enter");

    let mut cancel_btn = AppButton::new("launch-modal-cancel-btn")
        .label("Cancel")
        .variant(ButtonVariant::Default);
    if let Some(ref cb) = callbacks.on_cancel {
        let cb = Rc::clone(cb);
        cancel_btn = cancel_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let mut apply_btn = AppButton::new("launch-modal-apply-btn")
        .label("Apply & Restart")
        .icon(IconName::Rocket)
        .variant(ButtonVariant::Success);
    if let Some(ref cb) = callbacks.on_apply {
        let cb = Rc::clone(cb);
        apply_btn = apply_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(window, cx);
        });
    }

    let footer = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(ui_rem(8.0))
        .child(
            div()
                .text_size(ui_rem(10.5))
                .text_color(theme.text.muted)
                .child(format!("Tab: next field · {confirm_hint}: apply")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(ui_rem(8.0))
                .child(cancel_btn.render(theme))
                .child(apply_btn.render(theme)),
        )
        .into_any_element();

    let mut modal = ModalContainer::new("launch-modal-window", "Settings & Launch Parameters")
        .subtitle("Configure engine buffer, display limits & data ingestion sources")
        .width(520.0);
    if let Some((vw, vh)) = viewport_size {
        modal = modal.viewport_size(vw, vh);
    }
    if let Some(cb) = callbacks.on_cancel {
        modal = modal.on_dismiss(move |window, cx| cb(window, cx));
    }

    modal.render(theme, body.into_any_element(), Some(footer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn validate_launch_draft_checks_required_fields_and_limits() {
        let base = SourceConfig {
            source_type: SourceType::Process,
            command_str: "cargo run".to_string(),
            file_path: String::new(),
            working_dir: "/tmp".to_string(),
            capacity: 10_000,
            display_limit: 5_000,
        };
        assert!(validate_launch_draft(&base).is_ok());

        let zero_cap = SourceConfig {
            capacity: 0,
            ..base.clone()
        };
        assert!(validate_launch_draft(&zero_cap).is_err());

        let zero_limit = SourceConfig {
            display_limit: 0,
            ..base.clone()
        };
        assert!(validate_launch_draft(&zero_limit).is_err());

        let empty_cmd = SourceConfig {
            command_str: "   ".to_string(),
            ..base.clone()
        };
        assert!(validate_launch_draft(&empty_cmd).is_err());

        let valid_file = SourceConfig {
            source_type: SourceType::File,
            file_path: "/var/log/syslog".to_string(),
            ..base
        };
        assert!(validate_launch_draft(&valid_file).is_ok());

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let keymap = KeymapManager::new();
        let _el = render_launch_modal(&valid_file, &keymap, &theme);
    }
}
