//! Pure GPUI Launch / Configure Log Source modal (Stage 5).

use crate::components::ui::card::render_titled_card;
use crate::components::ui::{
    AppButton, ButtonVariant, ModalContainer, TextInputEntity, TextInputEvent,
};
use crate::theme::{ui_rem, ActiveTheme, StyledTypography};
use gpui::{
    div, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window,
};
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
        return Err(format!("Capacity must be {MIN_CAPACITY}–{MAX_CAPACITY}"));
    }
    if draft.display_limit < MIN_DISPLAY_LIMIT || draft.display_limit > MAX_DISPLAY_LIMIT {
        return Err(format!(
            "Display limit must be {MIN_DISPLAY_LIMIT}–{MAX_DISPLAY_LIMIT}"
        ));
    }
    match draft.source_type {
        SourceType::Process => {
            if draft.command_str.trim().is_empty() {
                return Err("Command is required".to_string());
            }
        }
        SourceType::File => {
            if draft.file_path.trim().is_empty() {
                return Err("Log file path is required".to_string());
            }
        }
    }
    Ok(())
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
    focused_field: LaunchModalField,
    input_entities: LaunchModalEntityInputs,
    validation_error: Option<String>,
    keymap: KeymapManager,
    focus_handle: FocusHandle,
}

impl LaunchModal {
    pub fn new(initial_draft: SourceConfig, keymap: KeymapManager, cx: &mut Context<Self>) -> Self {
        let focused_field = match initial_draft.source_type {
            SourceType::Process => LaunchModalField::Command,
            SourceType::File => LaunchModalField::FilePath,
        };
        let input_entities = LaunchModalEntityInputs {
            command: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-command-input", cx)
                    .with_placeholder("e.g. go run main.go")
                    .with_bordered(false)
                    .with_monospace(true)
                    .with_height(28.0);
                e.set_text(initial_draft.command_str.clone(), cx);
                e
            }),
            file_path: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-file-path-input", cx)
                    .with_placeholder("e.g. /var/log/app.log")
                    .with_bordered(false)
                    .with_monospace(true)
                    .with_height(28.0);
                e.set_text(initial_draft.file_path.clone(), cx);
                e
            }),
            working_dir: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-workdir-input", cx)
                    .with_placeholder("e.g. /path/to/workspace")
                    .with_bordered(false)
                    .with_monospace(true)
                    .with_height(28.0);
                e.set_text(initial_draft.working_dir.clone(), cx);
                e
            }),
            capacity: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-capacity-input", cx)
                    .with_placeholder("100000")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_width(Some(136.0))
                    .with_height(28.0);
                e.set_text(initial_draft.capacity.to_string(), cx);
                e
            }),
            display_limit: cx.new(|cx| {
                let mut e = TextInputEntity::new("launch-display-limit-input", cx)
                    .with_placeholder("50000")
                    .with_bordered(true)
                    .with_monospace(true)
                    .with_width(Some(136.0))
                    .with_height(28.0);
                e.set_text(initial_draft.display_limit.to_string(), cx);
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
                    if this.validation_error.is_some() {
                        this.validation_error = validate_launch_draft(&this.draft).err();
                    }
                    cx.notify();
                }
                TextInputEvent::Focused => {
                    this.focused_field = field;
                    cx.notify();
                }
            })
            .detach();
        }

        Self {
            draft: initial_draft,
            focused_field,
            input_entities,
            validation_error: None,
            keymap,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn draft(&self) -> &SourceConfig {
        &self.draft
    }

    pub fn field_text<'a>(&self, field: LaunchModalField, cx: &'a App) -> &'a str {
        self.input_entities.field(field).read(cx).text()
    }

    pub fn validation_error(&self) -> Option<&str> {
        self.validation_error.as_deref()
    }

    pub fn set_draft(&mut self, draft: SourceConfig, cx: &mut Context<Self>) {
        self.focused_field = match draft.source_type {
            SourceType::Process => LaunchModalField::Command,
            SourceType::File => LaunchModalField::FilePath,
        };
        let command = draft.command_str.clone();
        let file_path = draft.file_path.clone();
        let working_dir = draft.working_dir.clone();
        let capacity = draft.capacity.to_string();
        let display_limit = draft.display_limit.to_string();
        self.input_entities
            .command
            .update(cx, |input, cx| input.set_text(command, cx));
        self.input_entities
            .file_path
            .update(cx, |input, cx| input.set_text(file_path, cx));
        self.input_entities
            .working_dir
            .update(cx, |input, cx| input.set_text(working_dir, cx));
        self.input_entities
            .capacity
            .update(cx, |input, cx| input.set_text(capacity, cx));
        self.input_entities
            .display_limit
            .update(cx, |input, cx| input.set_text(display_limit, cx));
        self.draft = draft;
        self.validation_error = None;
        cx.notify();
    }

    pub fn active_input_focus_handle(&self, cx: &App) -> FocusHandle {
        self.input_entities
            .field(self.focused_field)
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

    #[cfg(test)]
    pub(crate) fn adjust_capacity(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = if delta >= 0 {
            self.draft.capacity.saturating_add(delta as usize)
        } else {
            self.draft.capacity.saturating_sub(delta.unsigned_abs())
        }
        .clamp(MIN_CAPACITY, MAX_CAPACITY);
        self.draft.capacity = next;
        self.input_entities
            .capacity
            .update(cx, |input, cx| input.set_text(next.to_string(), cx));
        if self.validation_error.is_some() {
            self.validation_error = validate_launch_draft(&self.draft).err();
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn adjust_display_limit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = if delta >= 0 {
            self.draft.display_limit.saturating_add(delta as usize)
        } else {
            self.draft
                .display_limit
                .saturating_sub(delta.unsigned_abs())
        }
        .clamp(MIN_DISPLAY_LIMIT, MAX_DISPLAY_LIMIT);
        self.draft.display_limit = next;
        self.input_entities
            .display_limit
            .update(cx, |input, cx| input.set_text(next.to_string(), cx));
        if self.validation_error.is_some() {
            self.validation_error = validate_launch_draft(&self.draft).err();
        }
        cx.notify();
    }

    fn select_source_type(
        &mut self,
        src_type: SourceType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.draft.source_type = src_type;
        self.focused_field = match src_type {
            SourceType::Process => LaunchModalField::Command,
            SourceType::File => LaunchModalField::FilePath,
        };
        self.validation_error = None;
        let target = self.active_input_focus_handle(cx);
        window.focus(&target, cx);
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
                .position(|f| *f == self.focused_field)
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
            self.focused_field = order[next_idx];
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
        let vp = window.viewport_size();
        let theme = cx.theme();

        // 1. Performance card (Capacity & Display Limit — clean right-aligned numeric inputs)
        let capacity_row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(ui_rem(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(ui_rem(14.0))
                    .text_color(theme.text.primary)
                    .child("RingBuffer Capacity (-C):"),
            )
            .child(self.input_entities.capacity.clone());

        let display_limit_row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(ui_rem(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(ui_rem(14.0))
                    .text_color(theme.text.primary)
                    .child("Display Limit (-n):"),
            )
            .child(self.input_entities.display_limit.clone());

        let perf_card = render_titled_card(
            &theme,
            "System Engine Performance",
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(ui_rem(10.0))
                .pt(ui_rem(4.0))
                .child(capacity_row)
                .child(display_limit_row)
                .into_any_element(),
        );

        // 2. Data Ingestion Source card — clean Zed-style segmented pill control
        let is_process = self.draft.source_type == SourceType::Process;
        let tab_active_bg = theme.surfaces.surface1;
        let tab_hover_bg = theme.surfaces.surface1.opacity(0.6);

        let process_tab = div()
            .id("launch-tab-process")
            .debug_selector(|| "launch-tab-process".to_string())
            .flex_1()
            .h(ui_rem(28.0))
            .rounded(ui_rem(5.0))
            .bg(if is_process {
                tab_active_bg
            } else {
                gpui::transparent_black()
            })
            .flex()
            .items_center()
            .justify_center()
            .gap(ui_rem(6.0))
            .cursor_pointer()
            .text_ui()
            .ui_label_line_height()
            .text_color(if is_process {
                theme.text.primary
            } else {
                theme.text.muted
            })
            .hover(move |s| {
                if is_process {
                    s.bg(tab_active_bg)
                } else {
                    s.bg(tab_hover_bg)
                }
            })
            .child(
                gpui_svg(IconName::Terminal)
                    .size(ui_rem(13.0))
                    .flex_shrink_0()
                    .text_color(if is_process {
                        theme.text.primary
                    } else {
                        theme.text.muted
                    }),
            )
            .child("Process Exec (-c)")
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.select_source_type(SourceType::Process, window, cx);
            }));

        let is_file = self.draft.source_type == SourceType::File;
        let file_tab = div()
            .id("launch-tab-file")
            .debug_selector(|| "launch-tab-file".to_string())
            .flex_1()
            .h(ui_rem(28.0))
            .rounded(ui_rem(5.0))
            .bg(if is_file {
                tab_active_bg
            } else {
                gpui::transparent_black()
            })
            .flex()
            .items_center()
            .justify_center()
            .gap(ui_rem(6.0))
            .cursor_pointer()
            .text_ui()
            .ui_label_line_height()
            .text_color(if is_file {
                theme.text.primary
            } else {
                theme.text.muted
            })
            .hover(move |s| {
                if is_file {
                    s.bg(tab_active_bg)
                } else {
                    s.bg(tab_hover_bg)
                }
            })
            .child(
                gpui_svg(IconName::File)
                    .size(ui_rem(13.0))
                    .flex_shrink_0()
                    .text_color(if is_file {
                        theme.text.primary
                    } else {
                        theme.text.muted
                    }),
            )
            .child("File Tail (-f)")
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.select_source_type(SourceType::File, window, cx);
            }));

        let mode_tabs = div()
            .w_full()
            .p(ui_rem(2.0))
            .rounded(ui_rem(6.0))
            .bg(theme.surfaces.surface0)
            .flex()
            .items_center()
            .gap(ui_rem(2.0))
            .child(process_tab)
            .child(file_tab);

        let primary_field = match self.draft.source_type {
            SourceType::Process => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(ui_rem(6.0))
                .child(
                    div()
                        .text_size(ui_rem(14.0))
                        .text_color(theme.text.primary)
                        .child("Command string:"),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .child(self.input_entities.command.clone()),
                ),
            SourceType::File => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(ui_rem(6.0))
                .child(
                    div()
                        .text_size(ui_rem(14.0))
                        .text_color(theme.text.primary)
                        .child("Log file path:"),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .child(self.input_entities.file_path.clone()),
                ),
        };

        let source_card = render_titled_card(
            &theme,
            "Data Ingestion Source",
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(ui_rem(12.0))
                .pt(ui_rem(4.0))
                .child(mode_tabs)
                .child(primary_field)
                .into_any_element(),
        );

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(ui_rem(10.0))
            .child(perf_card)
            .child(source_card);

        let cancel_btn = AppButton::new("launch-modal-cancel-btn")
            .label("Cancel")
            .variant(ButtonVariant::Default)
            .on_click(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(LaunchModalEvent::Cancel);
            }));

        let apply_btn = AppButton::new("launch-modal-apply-btn")
            .label("Apply & Restart")
            .icon(IconName::Rocket)
            .variant(ButtonVariant::Success)
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.try_apply(cx);
            }));

        let mut error_slot = div()
            .id("launch-modal-error-banner")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(ui_rem(5.0));
        if let Some(err_msg) = self.validation_error.as_deref() {
            error_slot = error_slot
                .child(
                    gpui_svg(IconName::AlertTriangle)
                        .size(ui_rem(13.0))
                        .text_color(theme.status.error)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_ui_sm()
                        .ui_label_line_height()
                        .text_color(theme.status.error)
                        .child(err_msg.to_string()),
                );
        }

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(ui_rem(12.0))
            .child(error_slot)
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(ui_rem(8.0))
                    .child(cancel_btn.render(&theme))
                    .child(apply_btn.render(&theme)),
            )
            .into_any_element();

        let entity = cx.entity().downgrade();
        let modal = ModalContainer::new("launch-modal-window", "Settings & Launch Parameters")
            .subtitle("Configure engine buffer, display limits & data ingestion sources")
            .width(560.0)
            .viewport_size(f32::from(vp.width), f32::from(vp.height))
            .on_dismiss(move |_, cx| {
                let _ = entity.update(cx, |_, cx| {
                    cx.emit(LaunchModalEvent::Cancel);
                });
            })
            .render(&theme, body.into_any_element(), Some(footer));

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
    }
}
