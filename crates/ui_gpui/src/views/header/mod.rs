//! Header bar composition: window controls, project/tab chrome, search bar, log counter, and toolbar.

pub mod counter;
pub mod devcontainer;
pub mod search_bar;
pub mod toolbar;
pub mod window_controls;

use crate::components::ui::{
    tooltip_view, track_element_bounds, AppButton, ButtonVariant, IconButton, TabButton,
    TextInputEntity, TextInputPaintHandler, TextInputState, BUTTON_HEIGHT_SMALL,
};
use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use crate::GpuiShellRoot;
use counter::render_log_counter;
use gpui::{
    div, px, AnyElement, App, Bounds, Context, Empty, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    StatefulInteractiveElement, Styled, WeakEntity, Window, WindowControlArea,
};
use search_bar::render_search_bar_with_paint;
use std::cell::Cell;
use std::rc::Rc;
use toolbar::render_toolbar_interactive;
use uwu_core_workspace::RemoteConnectionOptions;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::OverlayLayer;
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::ActiveTab;
use window_controls::{
    render_left_window_controls_interactive, render_right_window_controls_interactive,
    WindowCloseCallback, WindowControlsPlatform, TITLEBAR_HEIGHT,
};

/// Callback invoked when header controls emit an [`AppAction`].
pub type HeaderActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;

/// Renders the pure GPUI application header bar composing window controls, workspace chrome,
/// search bar (`min_w_0` flex-grow), log counter, and toolbar without clipping at `800x500`.
pub fn render_header(
    platform: WindowControlsPlatform,
    session: Option<&GuiSession>,
    search_input: &TextInputState,
    search_focused: bool,
    is_columns_open: bool,
    is_maximized: bool,
    theme: &GpuiTheme,
) -> AnyElement {
    render_header_interactive(
        platform,
        session,
        search_input,
        search_focused,
        is_columns_open,
        is_maximized,
        true,
        theme,
        None,
        None,
    )
}

fn render_header_drag_spacer(id: &'static str, width: f32) -> AnyElement {
    div()
        .id(id)
        .min_w(px(2.0))
        .w(px(width))
        .flex_shrink(1.0)
        .h_full()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count >= 2 {
                window.zoom_window();
            }
        })
        .into_any_element()
}

/// Optional bounds cells updated during header prepaint for dynamic popover anchoring.
#[derive(Clone, Default)]
pub struct HeaderTriggerBounds {
    pub menu_button: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    pub project_button: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    pub docker_switcher_button: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
}

/// Events emitted by [`TitleBarView`] to [`GpuiShellRoot`].
#[derive(Debug, Clone)]
pub enum TitleBarEvent {
    Action(AppAction),
    WindowClose,
}

/// Independent GPUI Entity for the top TitleBar & Header chrome.
pub struct TitleBarView {
    shell: WeakEntity<GpuiShellRoot>,
    focus_handle: FocusHandle,
    trigger_bounds: HeaderTriggerBounds,
}

impl TitleBarView {
    pub fn new(shell: WeakEntity<GpuiShellRoot>, cx: &mut Context<Self>) -> Self {
        Self {
            shell,
            focus_handle: cx.focus_handle(),
            trigger_bounds: HeaderTriggerBounds {
                menu_button: Some(Rc::new(Cell::new(None))),
                project_button: Some(Rc::new(Cell::new(None))),
                docker_switcher_button: Some(Rc::new(Cell::new(None))),
            },
        }
    }

    pub fn trigger_bounds(&self) -> &HeaderTriggerBounds {
        &self.trigger_bounds
    }

    pub fn menu_button_bounds(&self) -> Option<Bounds<Pixels>> {
        self.trigger_bounds
            .menu_button
            .as_ref()
            .and_then(|c| c.get())
    }

    pub fn project_button_bounds(&self) -> Option<Bounds<Pixels>> {
        self.trigger_bounds
            .project_button
            .as_ref()
            .and_then(|c| c.get())
    }

    pub fn docker_switcher_button_bounds(&self) -> Option<Bounds<Pixels>> {
        self.trigger_bounds
            .docker_switcher_button
            .as_ref()
            .and_then(|c| c.get())
    }
}

impl EventEmitter<TitleBarEvent> for TitleBarView {}

impl Focusable for TitleBarView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TitleBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shell_entity) = self.shell.upgrade() else {
            return Empty.into_any_element();
        };
        let shell = shell_entity.read(cx);
        let is_maximized = window.is_maximized();
        let is_window_active = window.is_window_active();
        let weak_act = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();

        render_header_with_paint(
            shell.platform(),
            shell.active_session(),
            shell.search_input(),
            shell.is_search_focused(),
            shell.overlays().is_open(OverlayLayer::ColumnsModal),
            shell.overlays().is_open(OverlayLayer::SourceSwitcher),
            shell.overlays().is_open(OverlayLayer::RemoteServersModal),
            is_maximized,
            is_window_active,
            shell.theme(),
            Some(Rc::new(move |action, _window, cx| {
                let _ = weak_act.update(cx, |_, cx| {
                    cx.emit(TitleBarEvent::Action(action));
                });
            })),
            Some(Rc::new(move |_window, cx| {
                let _ = weak_close.update(cx, |_, cx| {
                    cx.emit(TitleBarEvent::WindowClose);
                });
            })),
            None,
            Some(shell.search_input_entity().clone()),
            self.trigger_bounds.clone(),
        )
    }
}

/// Renders the interactive pure GPUI header bar with wired window controls, menus, search bar, and toolbar.
#[allow(clippy::too_many_arguments)]
pub fn render_header_interactive(
    platform: WindowControlsPlatform,
    session: Option<&GuiSession>,
    search_input: &TextInputState,
    search_focused: bool,
    is_columns_open: bool,
    is_maximized: bool,
    is_window_active: bool,
    theme: &GpuiTheme,
    on_action: Option<HeaderActionCallback>,
    on_window_close: Option<WindowCloseCallback>,
) -> AnyElement {
    render_header_with_paint(
        platform,
        session,
        search_input,
        search_focused,
        is_columns_open,
        false,
        false,
        is_maximized,
        is_window_active,
        theme,
        on_action,
        on_window_close,
        None,
        None,
        HeaderTriggerBounds::default(),
    )
}

/// Renders the interactive header bar with an optional paint-phase hook or `Entity<TextInputEntity>`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_header_with_paint(
    platform: WindowControlsPlatform,
    session: Option<&GuiSession>,
    search_input: &TextInputState,
    search_focused: bool,
    is_columns_open: bool,
    is_source_switcher_open: bool,
    is_remote_servers_open: bool,
    is_maximized: bool,
    is_window_active: bool,
    theme: &GpuiTheme,
    on_action: Option<HeaderActionCallback>,
    on_window_close: Option<WindowCloseCallback>,
    on_search_input_paint: Option<TextInputPaintHandler>,
    search_input_entity: Option<Entity<TextInputEntity>>,
    trigger_bounds: HeaderTriggerBounds,
) -> AnyElement {
    let Some(session) = session else {
        let (pad_left, pad_right) = platform.titlebar_padding();
        let mut bar = div()
            .id("uwu-header-bar-empty")
            .flex_shrink_0()
            .w_full()
            .h(ui_rem(TITLEBAR_HEIGHT))
            .overflow_hidden()
            .pl(px(pad_left))
            .pr(px(pad_right))
            .bg(theme.surfaces.mantle)
            .border_b_1()
            .border_color(theme.borders.border_subtle)
            .flex()
            .items_center()
            .gap(px(4.0));

        if let Some(left_controls) = render_left_window_controls_interactive(
            platform,
            is_window_active,
            theme,
            on_window_close.clone(),
        ) {
            bar = bar.child(left_controls);
        }

        let mut left_cluster = div().flex_shrink_0().flex().items_center().gap(px(2.0));

        let mut menu_btn = IconButton::new("header-menu-btn", IconName::Menu)
            .size(24.0)
            .variant(ButtonVariant::Ghost)
            .tooltip("Main Menu");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            menu_btn = menu_btn.on_click(move |_, window, cx| {
                cb(AppAction::ToggleMainMenu, window, cx);
            });
        }
        left_cluster = left_cluster.child(track_element_bounds(
            menu_btn.render(theme),
            trigger_bounds.menu_button.clone(),
        ));

        let mut no_proj_btn = AppButton::new("header-project-btn")
            .label("No Project Open")
            .small()
            .variant(ButtonVariant::Ghost)
            .tooltip("Switch Project / Workspace");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            no_proj_btn = no_proj_btn.on_click(move |_, window, cx| {
                cb(AppAction::ToggleProjectPicker, window, cx);
            });
        }
        left_cluster = left_cluster.child(track_element_bounds(
            no_proj_btn.render(theme),
            trigger_bounds.project_button.clone(),
        ));

        bar = bar.child(left_cluster);

        let drag_region = div()
            .id("header-empty-drag-region")
            .flex_1()
            .min_w_0()
            .h_full()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count >= 2 {
                    window.zoom_window();
                }
            });
        bar = bar.child(drag_region);

        if let Some(right_controls) =
            render_right_window_controls_interactive(platform, is_maximized, theme, on_window_close)
        {
            bar = bar.child(right_controls);
        }

        return bar.into_any_element();
    };

    let (pad_left, pad_right) = platform.titlebar_padding();
    let mut bar = div()
        .id("uwu-header-bar")
        .flex_shrink_0()
        .w_full()
        .h(ui_rem(TITLEBAR_HEIGHT))
        .overflow_hidden()
        .pl(px(pad_left))
        .pr(px(pad_right))
        .bg(theme.surfaces.mantle)
        .border_b_1()
        .border_color(theme.borders.border_subtle)
        .flex()
        .items_center()
        .gap(px(3.0));

    // Left window controls (macOS traffic lights)
    if let Some(left_controls) = render_left_window_controls_interactive(
        platform,
        is_window_active,
        theme,
        on_window_close.clone(),
    ) {
        bar = bar.child(left_controls);
    }

    // Left chrome cluster: Menu, Project Picker button, Stream tabs
    let mut left_cluster = div().flex_shrink_0().flex().items_center().gap(px(2.0));

    let mut menu_btn = IconButton::new("header-menu-btn", IconName::Menu)
        .size(24.0)
        .variant(ButtonVariant::Ghost)
        .tooltip("Main Menu");
    if let Some(ref cb) = on_action {
        let cb = Rc::clone(cb);
        menu_btn = menu_btn.on_click(move |_, window, cx| {
            cb(AppAction::ToggleMainMenu, window, cx);
        });
    }
    left_cluster = left_cluster.child(track_element_bounds(
        menu_btn.render(theme),
        trigger_bounds.menu_button.clone(),
    ));

    let mut has_breadcrumb_item = false;
    if let Some(remote) = session.session.location.as_remote() {
        if !matches!(remote, RemoteConnectionOptions::Docker(_)) {
            let bg = if is_remote_servers_open {
                theme.surfaces.surface1
            } else {
                gpui::transparent_black()
            };
            let hover_bg = if is_remote_servers_open {
                theme.surfaces.surface1
            } else {
                theme.surfaces.surface0
            };
            let fg = if is_remote_servers_open {
                theme.text.accent
            } else {
                theme.text.primary
            };

            let mut remote_btn = div()
                .id("header-remote-server-btn")
                .debug_selector(|| "header-remote-server-btn".to_string())
                .h(ui_rem(BUTTON_HEIGHT_SMALL))
                .max_w(px(112.0))
                .px(ui_rem(6.0))
                .rounded(px(4.0))
                .bg(bg)
                .hover(move |s| s.bg(hover_bg))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(ui_rem(5.0))
                .child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(gpui_svg(remote.icon()).size(ui_rem(12.0)).text_color(fg))
                        .child(
                            div()
                                .absolute()
                                .right(px(-2.0))
                                .bottom(px(-1.0))
                                .size(px(5.0))
                                .rounded_full()
                                .bg(theme.status.success),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_ui_sm()
                        .text_color(fg)
                        .child(remote.short_label().to_string()),
                );

            if let Some(ref cb) = on_action {
                let cb = Rc::clone(cb);
                remote_btn = remote_btn.on_click(move |_, window, cx| {
                    cb(AppAction::ToggleRemoteServersModal, window, cx);
                });
            }

            left_cluster = left_cluster.child(remote_btn);
            has_breadcrumb_item = true;
        }
    }

    if !session.session.name.is_empty() {
        if has_breadcrumb_item {
            left_cluster = left_cluster.child(
                div()
                    .px(px(1.0))
                    .text_ui_sm()
                    .text_color(theme.text.muted)
                    .child("/"),
            );
        }
        let mut proj_btn = div()
            .id("header-project-btn")
            .debug_selector(|| "header-project-btn".to_string())
            .tooltip(tooltip_view("Switch Project / Workspace"))
            .flex_shrink_0()
            .h(ui_rem(BUTTON_HEIGHT_SMALL))
            .max_w(px(120.0))
            .px(ui_rem(6.0))
            .rounded(ui_rem(4.0))
            .flex()
            .items_center()
            .gap(ui_rem(4.0))
            .text_ui_sm()
            .ui_label_line_height()
            .text_color(theme.text.primary)
            .cursor_pointer()
            .hover({
                let hover_bg = theme.surfaces.surface0;
                move |s| s.bg(hover_bg)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(session.session.name.clone()),
            )
            .child(
                gpui_svg(IconName::ChevronDown)
                    .size(ui_rem(10.0))
                    .flex_shrink_0()
                    .text_color(theme.text.muted),
            );
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            proj_btn = proj_btn.on_click(move |_, window, cx| {
                cb(AppAction::ToggleProjectPicker, window, cx);
            });
        }
        left_cluster = left_cluster.child(track_element_bounds(
            proj_btn.into_any_element(),
            trigger_bounds.project_button.clone(),
        ));
    }

    if let Some(switcher_pill) = devcontainer::render_docker_source_switcher_pill_with_bounds(
        session,
        is_source_switcher_open,
        theme,
        on_action.clone(),
        trigger_bounds.docker_switcher_button.clone(),
    ) {
        left_cluster = left_cluster.child(switcher_pill);
    }

    let is_filtering = !session.view.search.query.trim().is_empty();
    let is_filtered_tab = session.view.active_tab == ActiveTab::Filtered;
    let is_raw_tab = session.view.active_tab == ActiveTab::Unfiltered;

    let mut main_tab = TabButton::new(
        "header-tab-main",
        if is_filtering { "Filtered" } else { "Main" },
        is_filtered_tab,
    )
    .tooltip("Filtered Logs");
    if let Some(ref cb) = on_action {
        let cb = Rc::clone(cb);
        main_tab = main_tab.on_click(move |_, window, cx| {
            cb(AppAction::SwitchTab(ActiveTab::Filtered), window, cx);
        });
    }
    left_cluster = left_cluster.child(main_tab.render(theme));

    if is_filtering {
        let mut raw_tab = TabButton::new("header-tab-raw", "Raw", is_raw_tab).tooltip("Raw Stream");
        if let Some(ref cb) = on_action {
            let cb = Rc::clone(cb);
            raw_tab = raw_tab.on_click(move |_, window, cx| {
                cb(AppAction::SwitchTab(ActiveTab::Unfiltered), window, cx);
            });
        }
        left_cluster = left_cluster.child(raw_tab.render(theme));
    }

    bar = bar.child(left_cluster);

    // Dedicated empty drag spacer before search bar (never wraps search input!)
    bar = bar.child(render_header_drag_spacer("header-drag-spacer-left", 4.0));

    // Center flex-grow search bar (`min_w_0` ensures clean shrink at 800x500 without clipping controls;
    // intentionally NOT wrapped in WindowControlArea::Drag or double-click zoom)
    bar = bar.child(
        div()
            .id("header-search-container")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .child(render_search_bar_with_paint(
                session,
                search_input,
                search_focused,
                theme,
                on_action.clone(),
                on_search_input_paint,
                search_input_entity,
            )),
    );

    // Dedicated empty drag spacer after search bar
    bar = bar.child(render_header_drag_spacer("header-drag-spacer-right", 4.0));

    // Right non-shrinking cluster: Toolbar + Log counter + Right window controls (matching egui layout)
    let mut right_cluster = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(render_toolbar_interactive(
            session,
            is_columns_open,
            theme,
            on_action,
        ))
        .child(
            div()
                .max_w(px(86.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(render_log_counter(session, theme)),
        );

    if let Some(right_controls) =
        render_right_window_controls_interactive(platform, is_maximized, theme, on_window_close)
    {
        right_cluster = right_cluster
            .child(div().w(px(1.0)).h(px(16.0)).bg(theme.borders.border_subtle))
            .child(right_controls);
    }

    bar = bar.child(right_cluster);
    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::theme::presets;

    #[tokio::test]
    async fn header_renders_across_all_three_window_platforms() {
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: "echo test".to_string(),
            file_path: String::new(),
            working_dir: "/tmp".to_string(),
            capacity: 100,
            display_limit: 50,
        };
        let session = GuiSession::new(WorkspaceSession::new(
            "VeryLongProjectNameToTestTruncationAt800px",
            WorkspaceLocation::local("/tmp"),
            cfg,
        ));
        let input = TextInputState::new("level:error");
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        for platform in [
            WindowControlsPlatform::Windows,
            WindowControlsPlatform::MacOs,
            WindowControlsPlatform::Linux,
        ] {
            let _with_session =
                render_header(platform, Some(&session), &input, true, false, false, &theme);
            let _without_session =
                render_header(platform, None, &input, false, false, true, &theme);
        }
        assert_eq!(input.text(), "level:error");
    }
}
