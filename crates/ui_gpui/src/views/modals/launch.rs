//! Pure GPUI Launch / Configure Log Source modal (Stage 5).

use crate::components::ui::card::render_titled_card;
use crate::components::ui::{
    AppButton, ButtonVariant, ModalContainer, TextInput, TextInputEntity, TextInputEvent,
    TextInputState,
};
use crate::theme::{ui_rem, GpuiTheme};
use gpui::{
    div, AnyElement, App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render,
    Styled, Window,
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

/// `Entity<TextInputEntity>` handles for all editable fields in the Launch modal.
#[derive(Clone)]
pub struct LaunchModalEntityInputs {
    pub command: Entity<TextInputEntity>,
    pub file_path: Entity<TextInputEntity>,
    pub working_dir: Entity<TextInputEntity>,
    pub capacity: Entity<TextInputEntity>,
    pub display_limit: Entity<TextInputEntity>,
}

impl LaunchModalEntityInputs {
    pub fn field(&self, field: LaunchModalField) -> &Entity<TextInputEntity> {
        match field {
            LaunchModalField::Command => &self.command,
            LaunchModalField::FilePath => &self.file_path,
            LaunchModalField::WorkingDir => &self.working_dir,
            LaunchModalField::Capacity => &self.capacity,
            LaunchModalField::DisplayLimit => &self.display_limit,
        }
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
    pub input_entities: Option<LaunchModalEntityInputs>,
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
    entity: Option<&Entity<TextInputEntity>>,
) -> AnyElement {
    if let Some(entity) = entity {
        return entity.clone().into_any_element();
    }
    let mut input = TextInput::new(id)
        .placeholder(placeholder)
        .bordered()
        .monospace()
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
    let mut cap_minus = AppButton::new("launch-cap-minus").label("-").small();
    if let Some(ref cb) = callbacks.on_adjust_capacity {
        let cb = Rc::clone(cb);
        cap_minus = cap_minus.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(-10_000, window, cx);
        });
    }
    let mut cap_plus = AppButton::new("launch-cap-plus").label("+").small();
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
                .text_size(ui_rem(14.0))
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
                    callbacks
                        .input_entities
                        .as_ref()
                        .map(|e| e.field(LaunchModalField::Capacity)),
                ))
                .child(cap_plus.render(theme)),
        );

    let mut limit_minus = AppButton::new("launch-limit-minus").label("-").small();
    if let Some(ref cb) = callbacks.on_adjust_display_limit {
        let cb = Rc::clone(cb);
        limit_minus = limit_minus.on_click(move |_, window, cx| {
            cx.stop_propagation();
            cb(-1_000, window, cx);
        });
    }
    let mut limit_plus = AppButton::new("launch-limit-plus").label("+").small();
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
                .text_size(ui_rem(14.0))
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
                    callbacks
                        .input_entities
                        .as_ref()
                        .map(|e| e.field(LaunchModalField::DisplayLimit)),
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
                    .text_size(ui_rem(14.0))
                    .text_color(theme.text.primary)
                    .child("Command string:"),
            )
            .child(
                div().w_full().flex().child(build_modal_text_input(
                    "launch-command-input",
                    LaunchModalField::Command,
                    "e.g. go run main.go",
                    &inputs.command,
                    inputs.focused_field == LaunchModalField::Command,
                    None,
                    theme,
                    callbacks.on_focus_field.as_ref(),
                    callbacks.on_input_paint.as_ref(),
                    callbacks
                        .input_entities
                        .as_ref()
                        .map(|e| e.field(LaunchModalField::Command)),
                )),
            ),
        SourceType::File => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(4.0))
            .child(
                div()
                    .text_size(ui_rem(14.0))
                    .text_color(theme.text.primary)
                    .child("Log file path:"),
            )
            .child(
                div().w_full().flex().child(build_modal_text_input(
                    "launch-file-path-input",
                    LaunchModalField::FilePath,
                    "e.g. /var/log/app.log",
                    &inputs.file_path,
                    inputs.focused_field == LaunchModalField::FilePath,
                    None,
                    theme,
                    callbacks.on_focus_field.as_ref(),
                    callbacks.on_input_paint.as_ref(),
                    callbacks
                        .input_entities
                        .as_ref()
                        .map(|e| e.field(LaunchModalField::FilePath)),
                )),
            ),
    };

    let workdir_field = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(ui_rem(4.0))
        .child(
            div()
                .text_size(ui_rem(14.0))
                .text_color(theme.text.primary)
                .child("Working directory:"),
        )
        .child(
            div().w_full().flex().child(build_modal_text_input(
                "launch-workdir-input",
                LaunchModalField::WorkingDir,
                "e.g. /path/to/workspace",
                &inputs.working_dir,
                inputs.focused_field == LaunchModalField::WorkingDir,
                None,
                theme,
                callbacks.on_focus_field.as_ref(),
                callbacks.on_input_paint.as_ref(),
                callbacks
                    .input_entities
                    .as_ref()
                    .map(|e| e.field(LaunchModalField::WorkingDir)),
            )),
        );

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
                        .text_size(ui_rem(12.0))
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
                .text_size(ui_rem(12.0))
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

/// Events emitted by [`LaunchModal`].
#[derive(Debug, Clone)]
pub enum LaunchModalEvent {
    Apply(SourceConfig),
    Cancel,
}

/// Independent GPUI Entity for the Launch / Configure Log Source modal.
pub struct LaunchModal {
    draft: SourceConfig,
    inputs: LaunchModalInputs,
    input_entities: LaunchModalEntityInputs,
    validation_error: Option<String>,
    keymap: KeymapManager,
    theme: GpuiTheme,
    focus_handle: FocusHandle,
}

impl LaunchModal {
    pub fn new(
        initial_draft: SourceConfig,
        keymap: KeymapManager,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Self {
        let inputs = LaunchModalInputs::from_config(&initial_draft);
        let input_entities = LaunchModalEntityInputs {
            command: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-command-input", theme.clone(), cx)
                    .with_placeholder("e.g. go run main.go")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_height(26.0);
                e.set_text(inputs.command.text().to_string(), cx);
                e
            }),
            file_path: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-file-path-input", theme.clone(), cx)
                    .with_placeholder("e.g. /var/log/app.log")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_height(26.0);
                e.set_text(inputs.file_path.text().to_string(), cx);
                e
            }),
            working_dir: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-workdir-input", theme.clone(), cx)
                    .with_placeholder("e.g. /path/to/workspace")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_height(26.0);
                e.set_text(inputs.working_dir.text().to_string(), cx);
                e
            }),
            capacity: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-capacity-input", theme.clone(), cx)
                    .with_placeholder("100000")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_width(Some(110.0))
                    .with_height(26.0);
                e.set_text(inputs.capacity.text().to_string(), cx);
                e
            }),
            display_limit: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-display-limit-input", theme.clone(), cx)
                    .with_placeholder("50000")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_width(Some(110.0))
                    .with_height(26.0);
                e.set_text(inputs.display_limit.text().to_string(), cx);
                e
            }),
        };

        for field in [
            LaunchModalField::Command,
            LaunchModalField::FilePath,
            LaunchModalField::WorkingDir,
            LaunchModalField::Capacity,
            LaunchModalField::DisplayLimit,
        ] {
            let entity = input_entities.field(field).clone();
            cx.subscribe(&entity, move |this, _entity, event, cx| match event {
                TextInputEvent::Changed(text) => {
                    this.inputs.field_mut(field).set_text(text.clone());
                    match field {
                        LaunchModalField::Command => this.draft.command_str = text.clone(),
                        LaunchModalField::FilePath => this.draft.file_path = text.clone(),
                        LaunchModalField::WorkingDir => this.draft.working_dir = text.clone(),
                        LaunchModalField::Capacity => {
                            this.draft.capacity = text.trim().parse::<usize>().unwrap_or(0);
                        }
                        LaunchModalField::DisplayLimit => {
                            this.draft.display_limit = text.trim().parse::<usize>().unwrap_or(0);
                        }
                    }
                    this.validation_error = validate_launch_draft(&this.draft).err();
                    cx.notify();
                }
                TextInputEvent::Focused => {
                    this.inputs.focused_field = field;
                    cx.notify();
                }
            })
            .detach();
        }

        Self {
            draft: initial_draft,
            inputs,
            input_entities,
            validation_error: None,
            keymap,
            theme,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn draft(&self) -> &SourceConfig {
        &self.draft
    }

    pub fn inputs(&self) -> &LaunchModalInputs {
        &self.inputs
    }

    pub fn validation_error(&self) -> Option<&str> {
        self.validation_error.as_deref()
    }

    pub fn set_draft(&mut self, draft: SourceConfig, cx: &mut Context<Self>) {
        self.inputs = LaunchModalInputs::from_config(&draft);
        for field in [
            LaunchModalField::Command,
            LaunchModalField::FilePath,
            LaunchModalField::WorkingDir,
            LaunchModalField::Capacity,
            LaunchModalField::DisplayLimit,
        ] {
            let text = self.inputs.field(field).text().to_string();
            self.input_entities
                .field(field)
                .update(cx, |input, cx| input.set_text(text, cx));
        }
        self.draft = draft;
        self.validation_error = validate_launch_draft(&self.draft).err();
        cx.notify();
    }

    pub fn active_input_focus_handle(&self, cx: &App) -> FocusHandle {
        self.input_entities
            .field(self.inputs.focused_field)
            .read(cx)
            .focus_handle(cx)
    }

    pub fn is_focus_handle(&self, handle: &FocusHandle, cx: &App) -> bool {
        self.focus_handle == *handle
            || [
                &self.input_entities.command,
                &self.input_entities.file_path,
                &self.input_entities.working_dir,
                &self.input_entities.capacity,
                &self.input_entities.display_limit,
            ]
            .into_iter()
            .any(|e| e.read(cx).focus_handle(cx) == *handle)
    }

    pub fn update_theme(&mut self, theme: GpuiTheme, cx: &mut Context<Self>) {
        self.theme = theme.clone();
        for field in [
            LaunchModalField::Command,
            LaunchModalField::FilePath,
            LaunchModalField::WorkingDir,
            LaunchModalField::Capacity,
            LaunchModalField::DisplayLimit,
        ] {
            let t = theme.clone();
            self.input_entities
                .field(field)
                .update(cx, |input, cx| input.set_theme(t, cx));
        }
        cx.notify();
    }

    pub fn update_keymap(&mut self, keymap: KeymapManager, cx: &mut Context<Self>) {
        self.keymap = keymap;
        cx.notify();
    }

    pub fn try_apply(&mut self, cx: &mut Context<Self>) -> bool {
        if let Err(err) = validate_launch_draft(&self.draft) {
            self.validation_error = Some(err);
            cx.notify();
            return false;
        }
        cx.emit(LaunchModalEvent::Apply(self.draft.clone()));
        true
    }

    fn adjust_capacity(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = if delta >= 0 {
            self.draft.capacity.saturating_add(delta as usize)
        } else {
            self.draft.capacity.saturating_sub(delta.unsigned_abs())
        }
        .clamp(MIN_CAPACITY, MAX_CAPACITY);
        self.draft.capacity = next;
        self.inputs.capacity.set_text(next.to_string());
        self.input_entities
            .capacity
            .update(cx, |input, cx| input.set_text(next.to_string(), cx));
        self.validation_error = validate_launch_draft(&self.draft).err();
        cx.notify();
    }

    fn adjust_display_limit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = if delta >= 0 {
            self.draft.display_limit.saturating_add(delta as usize)
        } else {
            self.draft
                .display_limit
                .saturating_sub(delta.unsigned_abs())
        }
        .clamp(MIN_DISPLAY_LIMIT, MAX_DISPLAY_LIMIT);
        self.draft.display_limit = next;
        self.inputs.display_limit.set_text(next.to_string());
        self.input_entities
            .display_limit
            .update(cx, |input, cx| input.set_text(next.to_string(), cx));
        self.validation_error = validate_launch_draft(&self.draft).err();
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "tab"
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform
        {
            let order = LaunchModalField::ordered_for(self.draft.source_type);
            let cur_idx = order
                .iter()
                .position(|f| *f == self.inputs.focused_field)
                .unwrap_or(0);
            let next_idx = if event.keystroke.modifiers.shift {
                if cur_idx == 0 {
                    order.len() - 1
                } else {
                    cur_idx - 1
                }
            } else {
                (cur_idx + 1) % order.len()
            };
            self.inputs.focused_field = order[next_idx];
            let next_focus = self.active_input_focus_handle(cx);
            window.focus(&next_focus, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }

        if let Some(action) = self
            .keymap
            .resolve_gpui_keystroke(&event.keystroke, &KeyContext::Modal)
        {
            match action {
                KeyAction::Dismiss => {
                    cx.stop_propagation();
                    cx.emit(LaunchModalEvent::Cancel);
                }
                KeyAction::ConfirmSelection => {
                    cx.stop_propagation();
                    self.try_apply(cx);
                }
                KeyAction::Quit
                | KeyAction::ZoomIn
                | KeyAction::ZoomOut
                | KeyAction::ResetZoom
                | KeyAction::OpenKeymapModal
                | KeyAction::ToggleProjectPicker
                | KeyAction::PreviousSession
                | KeyAction::NextSession
                | KeyAction::ToggleRemoteServers
                | KeyAction::OpenLaunchModal
                | KeyAction::OpenColumnsModal
                | KeyAction::RestartSource
                | KeyAction::ToggleLatch
                | KeyAction::ToggleStreamView
                | KeyAction::SelectMainView
                | KeyAction::SelectRawView
                | KeyAction::ViewRawContext
                | KeyAction::FocusFilter
                | KeyAction::ToggleSearchHistory
                | KeyAction::CommitSearch
                | KeyAction::ClearSearch
                | KeyAction::SelectNext
                | KeyAction::SelectPrev
                | KeyAction::Back
                | KeyAction::TabComplete
                | KeyAction::ScrollLeft
                | KeyAction::ScrollRight
                | KeyAction::ScrollToLeft
                | KeyAction::PageUp
                | KeyAction::PageDown
                | KeyAction::ScrollToTop
                | KeyAction::ScrollToBottom
                | KeyAction::CopySelection
                | KeyAction::Unbind => {}
            }
        }
    }
}

impl EventEmitter<LaunchModalEvent> for LaunchModal {}

impl Focusable for LaunchModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LaunchModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.inputs.command.text() != self.draft.command_str {
            self.inputs.command.set_text(self.draft.command_str.clone());
        }
        if self.inputs.file_path.text() != self.draft.file_path {
            self.inputs.file_path.set_text(self.draft.file_path.clone());
        }
        if self.inputs.working_dir.text() != self.draft.working_dir {
            self.inputs
                .working_dir
                .set_text(self.draft.working_dir.clone());
        }

        let vp = window.viewport_size();
        let viewport_size = Some((f32::from(vp.width), f32::from(vp.height)));
        let weak_src = cx.entity().downgrade();
        let weak_focus = cx.entity().downgrade();
        let weak_cap = cx.entity().downgrade();
        let weak_limit = cx.entity().downgrade();
        let weak_apply = cx.entity().downgrade();
        let weak_cancel = cx.entity().downgrade();

        let modal = render_launch_modal_interactive(
            &self.draft,
            &self.inputs,
            self.validation_error.as_deref(),
            &self.keymap,
            viewport_size,
            &self.theme,
            LaunchModalCallbacks {
                on_select_source_type: Some(Rc::new(move |src_type, window, cx| {
                    let _ = weak_src.update(cx, |this, cx| {
                        this.draft.source_type = src_type;
                        this.inputs.focused_field = match src_type {
                            SourceType::Process => LaunchModalField::Command,
                            SourceType::File => LaunchModalField::FilePath,
                        };
                        this.validation_error = validate_launch_draft(&this.draft).err();
                        let target = this.active_input_focus_handle(cx);
                        window.focus(&target, cx);
                        cx.notify();
                    });
                })),
                on_focus_field: Some(Rc::new(move |field, _window, cx| {
                    let _ = weak_focus.update(cx, |this, cx| {
                        this.inputs.focused_field = field;
                        cx.notify();
                    });
                })),
                on_adjust_capacity: Some(Rc::new(move |delta, _window, cx| {
                    let _ = weak_cap.update(cx, |this, cx| {
                        this.adjust_capacity(delta, cx);
                    });
                })),
                on_adjust_display_limit: Some(Rc::new(move |delta, _window, cx| {
                    let _ = weak_limit.update(cx, |this, cx| {
                        this.adjust_display_limit(delta, cx);
                    });
                })),
                on_input_paint: None,
                input_entities: Some(self.input_entities.clone()),
                on_apply: Some(Rc::new(move |_window, cx| {
                    let _ = weak_apply.update(cx, |this, cx| {
                        this.try_apply(cx);
                    });
                })),
                on_cancel: Some(Rc::new(move |_window, cx| {
                    let _ = weak_cancel.update(cx, |_this, cx| {
                        cx.emit(LaunchModalEvent::Cancel);
                    });
                })),
            },
        );

        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus_handle)
            .key_context("Modal")
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(modal)
    }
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
