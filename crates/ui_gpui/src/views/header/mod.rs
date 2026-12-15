//! Header bar composition: window controls, project/tab chrome, search bar, log counter, and toolbar.

pub mod counter;
pub mod devcontainer;
pub mod search_bar;
pub mod toolbar;
pub mod window_controls;

use crate::components::ui::{
    tooltip_view, track_element_bounds, AppButton, ButtonVariant, IconButton, TabButton,
    BUTTON_HEIGHT_SMALL,
};
use crate::theme::{ui_rem, ActiveTheme, GpuiTheme, StyledTypography};
use crate::GpuiShellRoot;
use counter::render_log_counter;
use gpui::{
    div, px, AnyElement, App, Bounds, Context, Empty, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement,
    Pixels, Point, Render, Stateful, StatefulInteractiveElement, Styled, WeakEntity, Window,
    WindowControlArea,
};
use search_bar::render_search_bar_with_entity;
use std::cell::Cell;
use std::rc::Rc;
use toolbar::render_toolbar_with_drag_tracker;
use uwu_core_workspace::RemoteConnectionOptions;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::OverlayLayer;
use uwu_ui_core::state::ActiveTab;
use window_controls::{
    render_left_window_controls_interactive, render_right_window_controls_interactive,
    WindowCloseCallback, TITLEBAR_HEIGHT,
};

fn render_breadcrumb_separator(theme: &GpuiTheme) -> AnyElement {
    div()
        .flex_shrink_0()
        .text_ui()
        .text_color(theme.text.muted)
        .child("/")
        .into_any_element()
}

const HEADER_CONTROL_DRAG_THRESHOLD_SQ: f32 = 16.0; // 4px drag threshold before switching button press to window move

/// Tracks press-and-hold window dragging across the entire header bar.
///
/// Pressing empty header space starts `window.start_window_move()` immediately (double-click zooms).
/// Pressing a header button records the origin and only promotes to `window.start_window_move()`
/// once the pointer moves past the 4px drag threshold, cancelling the button click so quick clicks
/// remain responsive while press-and-drag works anywhere on the header.
#[derive(Clone, Default)]
pub(crate) struct HeaderDragTracker {
    pressed_on_control: Rc<Cell<bool>>,
    pending_origin: Rc<Cell<Option<Point<Pixels>>>>,
    drag_triggered: Rc<Cell<bool>>,
}

impl HeaderDragTracker {
    pub(crate) fn mark_control_press(&self) {
        self.pressed_on_control.set(true);
    }

    pub(crate) fn take_drag_triggered(&self) -> bool {
        self.drag_triggered.replace(false)
    }

    fn handle_mouse_down(&self, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        cx.stop_propagation();
        let on_control = self.pressed_on_control.replace(false);
        self.drag_triggered.set(false);
        if on_control {
            self.pending_origin.set(Some(event.position));
        } else {
            self.pending_origin.set(None);
            if event.click_count >= 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        }
    }

    fn handle_mouse_move(&self, event: &MouseMoveEvent, window: &mut Window) {
        let Some(origin) = self.pending_origin.get() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.pending_origin.set(None);
            return;
        }
        let dx = f32::from(event.position.x - origin.x);
        let dy = f32::from(event.position.y - origin.y);
        if dx * dx + dy * dy >= HEADER_CONTROL_DRAG_THRESHOLD_SQ {
            self.pending_origin.set(None);
            self.drag_triggered.set(true);
            window.start_window_move();
        }
    }

    fn clear_pending(&self) {
        self.pending_origin.set(None);
        self.pressed_on_control.set(false);
    }
}

fn attach_header_drag_handlers(
    bar: Stateful<gpui::Div>,
    tracker: &HeaderDragTracker,
) -> Stateful<gpui::Div> {
    let down_tracker = tracker.clone();
    let move_tracker = tracker.clone();
    let up_tracker = tracker.clone();
    let up_out_tracker = tracker.clone();
    bar.on_mouse_down(MouseButton::Left, move |event, window, cx| {
        down_tracker.handle_mouse_down(event, window, cx);
    })
    .on_mouse_move(move |event, window, _| {
        move_tracker.handle_mouse_move(event, window);
    })
    .on_mouse_up(MouseButton::Left, move |_, _, _| {
        up_tracker.clear_pending();
    })
    .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
        up_out_tracker.clear_pending();
    })
}

fn track_header_control(child: AnyElement, tracker: &HeaderDragTracker) -> AnyElement {
    let tracker = tracker.clone();
    div()
        .flex_shrink_0()
        .on_mouse_down(MouseButton::Left, move |_, _, _| {
            tracker.mark_control_press();
        })
        .child(child)
        .into_any_element()
}

fn render_header_drag_spacer(id: &'static str, width: f32) -> AnyElement {
    div()
        .id(id)
        .min_w(px(2.0))
        .w(px(width))
        .flex_shrink(1.0)
        .h_full()
        .window_control_area(WindowControlArea::Drag)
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
    drag_tracker: HeaderDragTracker,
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
            drag_tracker: HeaderDragTracker::default(),
        }
    }

    fn emit_action_if_not_dragged(&mut self, action: AppAction, cx: &mut Context<Self>) {
        if !self.drag_tracker.take_drag_triggered() {
            cx.emit(TitleBarEvent::Action(action));
        }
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
        let is_maximized = window.is_maximized();
        let is_window_active = window.is_window_active();
        let theme = cx.theme();

        let weak_close = cx.entity().downgrade();
        let on_window_close: Option<WindowCloseCallback> = Some(Rc::new(move |_window, cx| {
            let _ = weak_close.update(cx, |_, cx| {
                cx.emit(TitleBarEvent::WindowClose);
            });
        }));

        let weak_sub_action = cx.entity().downgrade();
        let sub_tracker = self.drag_tracker.clone();
        let on_sub_action: Option<search_bar::SearchBarActionCallback> =
            Some(Rc::new(move |action: AppAction, _window, cx| {
                if sub_tracker.take_drag_triggered() {
                    return;
                }
                let _ = weak_sub_action.update(cx, |_, cx| {
                    cx.emit(TitleBarEvent::Action(action));
                });
            }));

        struct ActiveSessionHeaderParts {
            remote_chip: Option<(IconName, String)>,
            is_remote_servers_open: bool,
            session_name: String,
            is_docker_workspace: bool,
            is_filtering: bool,
            is_filtered_tab: bool,
            is_raw_tab: bool,
            switcher_pill: Option<AnyElement>,
            search_bar_el: AnyElement,
            counter_el: AnyElement,
            toolbar_el: AnyElement,
        }

        let (platform, active_parts) = {
            let shell = shell_entity.read(cx);
            let platform = shell.platform();
            let parts = shell.active_session().map(|session| {
                let is_columns_open = shell.overlays().is_open(OverlayLayer::ColumnsModal);
                let is_source_switcher_open =
                    shell.overlays().is_open(OverlayLayer::SourceSwitcher);
                let is_remote_servers_open =
                    shell.overlays().is_open(OverlayLayer::RemoteServersModal);

                let remote_chip = session.session.location.as_remote().and_then(|remote| {
                    if matches!(remote, RemoteConnectionOptions::Docker(_)) {
                        None
                    } else {
                        Some((remote.icon(), remote.short_label().to_string()))
                    }
                });

                let is_docker_workspace = matches!(
                    session.session.location.as_remote(),
                    Some(RemoteConnectionOptions::Docker(_))
                );
                let is_filtering = !session.view.search.query.trim().is_empty();
                let is_filtered_tab = session.view.active_tab == ActiveTab::Filtered;
                let is_raw_tab = session.view.active_tab == ActiveTab::Unfiltered;

                let switcher_pill = devcontainer::render_docker_source_switcher_pill_with_bounds(
                    session,
                    is_source_switcher_open,
                    &theme,
                    on_sub_action.clone(),
                    self.trigger_bounds.docker_switcher_button.clone(),
                    Some(self.drag_tracker.clone()),
                );
                let search_bar_el = render_search_bar_with_entity(
                    session,
                    shell.search_input(cx),
                    shell.is_search_focused(),
                    &theme,
                    on_sub_action.clone(),
                    Some(shell.search_input_entity().clone()),
                );
                let counter_el = render_log_counter(session, &theme);
                let toolbar_el = render_toolbar_with_drag_tracker(
                    session,
                    is_columns_open,
                    &theme,
                    on_sub_action,
                    Some(self.drag_tracker.clone()),
                );

                ActiveSessionHeaderParts {
                    remote_chip,
                    is_remote_servers_open,
                    session_name: session.session.name.clone(),
                    is_docker_workspace,
                    is_filtering,
                    is_filtered_tab,
                    is_raw_tab,
                    switcher_pill,
                    search_bar_el,
                    counter_el,
                    toolbar_el,
                }
            });
            (platform, parts)
        };

        let Some(parts) = active_parts else {
            let (pad_left, pad_right) = platform.titlebar_padding();
            let mut bar = attach_header_drag_handlers(
                div()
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
                    .gap(px(4.0)),
                &self.drag_tracker,
            );

            if let Some(left_controls) = render_left_window_controls_interactive(
                platform,
                is_window_active,
                &theme,
                on_window_close.clone(),
            ) {
                bar = bar.child(left_controls);
            }

            let menu_btn = IconButton::new("header-menu-btn", IconName::Menu)
                .size(24.0)
                .variant(ButtonVariant::Ghost)
                .tooltip("Main Menu")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_action_if_not_dragged(AppAction::ToggleMainMenu, cx);
                }));

            let no_proj_btn = AppButton::new("header-project-btn")
                .label("No Project Open")
                .small()
                .variant(ButtonVariant::Ghost)
                .tooltip("Switch Project / Workspace")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_action_if_not_dragged(AppAction::ToggleProjectPicker, cx);
                }));

            let left_cluster = div()
                .flex_shrink(1.0)
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(track_header_control(
                    track_element_bounds(
                        menu_btn.render(&theme),
                        self.trigger_bounds.menu_button.clone(),
                    ),
                    &self.drag_tracker,
                ))
                .child(track_header_control(
                    track_element_bounds(
                        no_proj_btn.render(&theme),
                        self.trigger_bounds.project_button.clone(),
                    ),
                    &self.drag_tracker,
                ));

            bar = bar.child(left_cluster).child(
                div()
                    .id("header-empty-drag-region")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            );

            if let Some(right_controls) = render_right_window_controls_interactive(
                platform,
                is_maximized,
                &theme,
                on_window_close,
            ) {
                bar = bar.child(right_controls);
            }

            return bar.into_any_element();
        };

        let (pad_left, pad_right) = platform.titlebar_padding();
        let mut bar = attach_header_drag_handlers(
            div()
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
                .gap(px(3.0)),
            &self.drag_tracker,
        );

        if let Some(left_controls) = render_left_window_controls_interactive(
            platform,
            is_window_active,
            &theme,
            on_window_close.clone(),
        ) {
            bar = bar.child(left_controls);
        }

        let mut left_cluster = div()
            .flex_shrink(1.0)
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(2.0));

        let menu_btn = IconButton::new("header-menu-btn", IconName::Menu)
            .size(24.0)
            .variant(ButtonVariant::Ghost)
            .tooltip("Main Menu")
            .on_click(cx.listener(|this, _, _, cx| {
                this.emit_action_if_not_dragged(AppAction::ToggleMainMenu, cx);
            }));
        left_cluster = left_cluster.child(track_header_control(
            track_element_bounds(
                menu_btn.render(&theme),
                self.trigger_bounds.menu_button.clone(),
            ),
            &self.drag_tracker,
        ));

        let mut has_breadcrumb_item = false;
        if let Some((remote_icon, remote_label)) = parts.remote_chip {
            let bg = if parts.is_remote_servers_open {
                theme.surfaces.surface1
            } else {
                gpui::transparent_black()
            };
            let hover_bg = if parts.is_remote_servers_open {
                theme.surfaces.surface1
            } else {
                theme.surfaces.surface0
            };
            let fg = if parts.is_remote_servers_open {
                theme.text.accent
            } else {
                theme.text.primary
            };

            let remote_drag_tracker = self.drag_tracker.clone();
            let remote_btn = div()
                .id("header-remote-server-btn")
                .debug_selector(|| "header-remote-server-btn".to_string())
                .h(ui_rem(BUTTON_HEIGHT_SMALL))
                .max_w(px(112.0))
                .px(ui_rem(6.0))
                .rounded(px(4.0))
                .bg(bg)
                .hover(move |s| s.bg(hover_bg))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    remote_drag_tracker.mark_control_press();
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_action_if_not_dragged(AppAction::ToggleRemoteServersModal, cx);
                }))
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
                        .child(gpui_svg(remote_icon).size(ui_rem(12.0)).text_color(fg))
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
                        .text_ui()
                        .ui_label_line_height()
                        .text_color(fg)
                        .child(remote_label),
                );

            left_cluster = left_cluster.child(remote_btn);
            has_breadcrumb_item = true;
        }

        if !parts.session_name.is_empty() {
            if has_breadcrumb_item {
                left_cluster = left_cluster.child(render_breadcrumb_separator(&theme));
            }
            let proj_drag_tracker = self.drag_tracker.clone();
            let mut proj_btn = div()
                .id("header-project-btn")
                .debug_selector(|| "header-project-btn".to_string())
                .tooltip(tooltip_view("Switch Project / Workspace"))
                .min_w(px(48.0))
                .h(ui_rem(BUTTON_HEIGHT_SMALL))
                .max_w(px(220.0))
                .px(ui_rem(5.0))
                .rounded(ui_rem(4.0))
                .flex()
                .items_center()
                .gap(ui_rem(4.0))
                .text_ui()
                .ui_label_line_height()
                .text_color(theme.text.primary)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    proj_drag_tracker.mark_control_press();
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_action_if_not_dragged(AppAction::ToggleProjectPicker, cx);
                }))
                .hover({
                    let hover_bg = theme.surfaces.surface0;
                    move |s| s.bg(hover_bg)
                });
            if parts.is_docker_workspace {
                proj_btn = proj_btn.child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(
                            gpui_svg(IconName::Box)
                                .size(ui_rem(13.0))
                                .text_color(theme.text.primary),
                        )
                        .child(
                            div()
                                .absolute()
                                .right(px(-2.0))
                                .bottom(px(-1.0))
                                .size(px(5.0))
                                .rounded_full()
                                .bg(theme.status.success),
                        ),
                );
            }
            proj_btn = proj_btn.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(parts.session_name),
            );
            left_cluster = left_cluster.child(track_element_bounds(
                proj_btn.into_any_element(),
                self.trigger_bounds.project_button.clone(),
            ));
            has_breadcrumb_item = true;
        }

        if let Some(switcher_pill) = parts.switcher_pill {
            if has_breadcrumb_item {
                left_cluster = left_cluster.child(render_breadcrumb_separator(&theme));
            }
            left_cluster = left_cluster.child(switcher_pill);
            has_breadcrumb_item = true;
        }

        if has_breadcrumb_item {
            left_cluster = left_cluster.child(render_breadcrumb_separator(&theme));
        }

        let main_tab = TabButton::new(
            "header-tab-main",
            if parts.is_filtering {
                "Filtered"
            } else {
                "Main"
            },
            parts.is_filtered_tab,
        )
        .tooltip("Filtered Logs")
        .on_click(cx.listener(|this, _, _, cx| {
            this.emit_action_if_not_dragged(AppAction::SwitchTab(ActiveTab::Filtered), cx);
        }));
        left_cluster = left_cluster.child(track_header_control(
            main_tab.render(&theme),
            &self.drag_tracker,
        ));

        if parts.is_filtering {
            let raw_tab = TabButton::new("header-tab-raw", "Raw", parts.is_raw_tab)
                .tooltip("Raw Stream")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_action_if_not_dragged(
                        AppAction::SwitchTab(ActiveTab::Unfiltered),
                        cx,
                    );
                }));
            left_cluster = left_cluster.child(track_header_control(
                raw_tab.render(&theme),
                &self.drag_tracker,
            ));
        }

        bar = bar
            .child(left_cluster)
            .child(render_header_drag_spacer("header-drag-spacer-left", 4.0))
            .child(
                div()
                    .id("header-search-container")
                    .flex_1()
                    .min_w(px(120.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .child(parts.search_bar_el),
            )
            .child(render_header_drag_spacer("header-drag-spacer-right", 4.0));

        let mut right_cluster = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .max_w(px(86.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(parts.counter_el),
            )
            .child(parts.toolbar_el);

        if let Some(right_controls) = render_right_window_controls_interactive(
            platform,
            is_maximized,
            &theme,
            on_window_close,
        ) {
            right_cluster = right_cluster
                .child(div().w(px(1.0)).h(px(16.0)).bg(theme.borders.border_subtle))
                .child(right_controls);
        }

        bar.child(right_cluster).into_any_element()
    }
}
