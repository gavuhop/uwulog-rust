//! Pure GPUI Main Menu & Theme Submenu popup (Stage 4).

use crate::components::ui::{
    Label, LabelColor, LabelSize, LineHeightStyle, ListItem, ListSeparator, PopoverContainer,
};
use crate::theme::GpuiTheme;
use crate::views::TITLEBAR_HEIGHT;
use gpui::{
    canvas, div, px, AnyElement, App, Bounds, InteractiveElement, IntoElement, ParentElement,
    Pixels, Styled, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use uwu_icons::{gpui_svg, IconName};
use uwu_ui_core::actions::AppAction;
use uwu_ui_core::overlay::{OverlayLayer, OverlayStack};
use uwu_ui_core::theme::list_themes;

const MAIN_MENU_WIDTH: f32 = 256.0;
const THEME_SUBMENU_WIDTH: f32 = 232.0;
const MENU_ITEM_HEIGHT: f32 = 28.0;

/// Callback invoked when a main menu item dispatches an [`AppAction`].
pub type MenuActionCallback = Rc<dyn Fn(AppAction, &mut Window, &mut App) + 'static>;
/// Callback invoked when hovering/clicking the Theme submenu trigger (`true` = open, `false` = close).
pub type ThemeSubmenuToggleCallback = Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;
/// Callback invoked when hovering a theme entry inside the Theme submenu for live preview.
pub type ThemeHoverPreviewCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callback invoked when clicking a theme entry to commit it.
pub type ThemeCommitCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callback invoked when dismissing the main menu backdrop.
pub type MenuDismissCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Callbacks wired into [`render_main_menu_popup_interactive`].
#[derive(Default)]
pub struct MainMenuCallbacks {
    pub on_action: Option<MenuActionCallback>,
    pub on_theme_submenu_toggle: Option<ThemeSubmenuToggleCallback>,
    pub on_theme_hover: Option<ThemeHoverPreviewCallback>,
    pub on_theme_commit: Option<ThemeCommitCallback>,
    pub on_dismiss: Option<MenuDismissCallback>,
    pub anchor_bounds: Option<Bounds<Pixels>>,
    pub theme_item_bounds: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
}

/// Single action entry rendered inside the Main Menu popup.
#[derive(Debug, Clone)]
pub struct MenuActionItem {
    pub id: String,
    pub label: String,
    pub shortcut: Option<&'static str>,
    pub divider_before: bool,
    pub action: Option<AppAction>,
    pub opens_theme_submenu: bool,
}

/// Tracks hover-preview state inside the Theme Submenu so canceling/escaping restores
/// the original pre-hover theme while clicking commits the selected theme.
#[derive(Debug, Default, Clone)]
pub struct ThemeSubmenuPreviewState {
    pub original_theme_id: Option<String>,
    pub hovered_theme_id: Option<String>,
}

impl ThemeSubmenuPreviewState {
    /// Records the pre-hover original theme on first hover and updates `hovered_theme_id`.
    pub fn begin_preview(&mut self, current_id: &str, hovered_id: &str) {
        if self.original_theme_id.is_none() {
            self.original_theme_id = Some(current_id.to_string());
        }
        self.hovered_theme_id = Some(hovered_id.to_string());
    }

    /// Commits the clicked theme so closing the submenu will NOT revert to `original_theme_id`.
    pub fn commit(&mut self) {
        self.original_theme_id = None;
        self.hovered_theme_id = None;
    }

    /// Cancels an uncommitted hover preview and returns the original theme ID to restore.
    pub fn cancel_and_restore_id(&mut self) -> Option<String> {
        self.hovered_theme_id = None;
        self.original_theme_id.take()
    }
}

/// Builds the list of Main Menu items (`About uwulog`, `Keyboard Shortcuts`, `Theme`, `Quit`).
pub fn build_main_menu_items(_has_active_session: bool) -> Vec<MenuActionItem> {
    vec![
        MenuActionItem {
            id: "about".to_string(),
            label: "About uwulog".to_string(),
            shortcut: None,
            divider_before: false,
            action: Some(AppAction::OpenAboutModal),
            opens_theme_submenu: false,
        },
        MenuActionItem {
            id: "keymap".to_string(),
            label: "Keyboard Shortcuts".to_string(),
            shortcut: None,
            divider_before: false,
            action: Some(AppAction::OpenKeymapModal),
            opens_theme_submenu: false,
        },
        MenuActionItem {
            id: "theme".to_string(),
            label: "Theme".to_string(),
            shortcut: None,
            divider_before: false,
            action: None,
            opens_theme_submenu: true,
        },
        MenuActionItem {
            id: "quit".to_string(),
            label: "Quit".to_string(),
            shortcut: None,
            divider_before: false,
            action: Some(AppAction::QuitApp),
            opens_theme_submenu: false,
        },
    ]
}

/// Renders the stateless Main Menu (and optional Theme Submenu) for tests and snapshots.
pub fn render_main_menu_popup(
    overlays: &OverlayStack,
    has_active_session: bool,
    theme: &GpuiTheme,
) -> AnyElement {
    render_main_menu_popup_interactive(
        overlays,
        has_active_session,
        None,
        None,
        theme,
        MainMenuCallbacks::default(),
    )
}

/// Renders the interactive Main Menu popup and, when `OverlayLayer::ThemeSubmenu` is open,
/// the side-by-side Theme Submenu with live hover preview and click-to-commit support.
pub fn render_main_menu_popup_interactive(
    overlays: &OverlayStack,
    has_active_session: bool,
    committed_theme_id: Option<&str>,
    viewport_size: Option<(f32, f32)>,
    theme: &GpuiTheme,
    callbacks: MainMenuCallbacks,
) -> AnyElement {
    let items = build_main_menu_items(has_active_session);
    let is_theme_open = overlays.is_open(OverlayLayer::ThemeSubmenu);
    let active_check_id = committed_theme_id.unwrap_or(theme.id.as_str());

    let mut menu_list = div().w_full().flex().flex_col();
    let mut theme_row_y_offset = 0.0_f32;
    let mut running_y = 0.0_f32;

    for item in &items {
        if item.divider_before {
            menu_list = menu_list.child(ListSeparator::new().my(px(3.0)).render(theme));
            running_y += 9.0;
        }
        if item.opens_theme_submenu {
            theme_row_y_offset = running_y;
        }
        running_y += MENU_ITEM_HEIGHT;

        let is_selected = item.opens_theme_submenu && is_theme_open;
        let mut row = ListItem::new(format!("main-menu-item-{}", item.id))
            .selected(is_selected)
            .height(px(MENU_ITEM_HEIGHT))
            .px(px(8.0))
            .gap(px(8.0))
            .relative()
            .child(
                div().flex_1().min_w_0().child(
                    Label::new(item.label.clone())
                        .line_height_style(LineHeightStyle::UiLabel)
                        .truncate(),
                ),
            );

        if let Some(shortcut) = item.shortcut {
            row = row.end_slot(
                div().flex_shrink_0().child(
                    Label::new(shortcut)
                        .buffer_font()
                        .size(LabelSize::Small)
                        .color(LabelColor::Muted)
                        .line_height_style(LineHeightStyle::UiLabel)
                        .single_line(),
                ),
            );
        }

        if item.opens_theme_submenu {
            row = row.end_slot(
                gpui_svg(IconName::ChevronRight)
                    .size(px(12.0))
                    .text_color(theme.text.muted)
                    .flex_shrink_0(),
            );
            if let Some(ref bounds_cell) = callbacks.theme_item_bounds {
                let cell = Rc::clone(bounds_cell);
                row = row.overlay_child(
                    canvas(
                        move |bounds, _window, cx| {
                            if cell.replace(Some(bounds)).is_none() {
                                cx.defer(|cx| {
                                    cx.refresh_windows();
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            }
            if let Some(ref toggle_cb) = callbacks.on_theme_submenu_toggle {
                let cb_click = Rc::clone(toggle_cb);
                let cb_hover = Rc::clone(toggle_cb);
                row = row
                    .on_mouse_down(move |_, window, cx| {
                        cx.stop_propagation();
                        cb_click(true, window, cx);
                    })
                    .on_hover(move |hovered, window, cx| {
                        if *hovered {
                            cb_hover(true, window, cx);
                        }
                    });
            }
        } else {
            if let (Some(action), Some(ref act_cb)) = (item.action.clone(), &callbacks.on_action) {
                let cb = Rc::clone(act_cb);
                row = row.on_mouse_down(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(action.clone(), window, cx);
                });
            }
            if is_theme_open {
                if let Some(ref toggle_cb) = callbacks.on_theme_submenu_toggle {
                    let cb_hover = Rc::clone(toggle_cb);
                    row = row.on_hover(move |hovered, window, cx| {
                        if *hovered {
                            cb_hover(false, window, cx);
                        }
                    });
                }
            }
        }

        menu_list = menu_list.child(row.render(theme));
    }

    let menu_est_h = (running_y + 18.0).min(380.0);
    let mut main_popover = PopoverContainer::new("main-menu-popup", 10.0, TITLEBAR_HEIGHT + 4.0)
        .anchor_bounds(callbacks.anchor_bounds)
        .width(MAIN_MENU_WIDTH)
        .max_height(menu_est_h)
        .backdrop_top(TITLEBAR_HEIGHT);
    if let Some((vw, vh)) = viewport_size {
        main_popover = main_popover.viewport_size(vw, vh);
    }
    if let Some(ref dismiss_cb) = callbacks.on_dismiss {
        let cb = Rc::clone(dismiss_cb);
        main_popover = main_popover.on_dismiss(move |window, cx| cb(window, cx));
    }

    let main_el = main_popover.render(theme, menu_list.into_any_element());

    if !is_theme_open {
        return main_el;
    }

    let themes = list_themes();
    let mut sub_list = div().w_full().flex().flex_col();
    for t in &themes {
        let is_active = t.id == active_check_id;
        let label = Label::new(t.name.clone())
            .color(if is_active {
                LabelColor::Accent
            } else {
                LabelColor::Primary
            })
            .line_height_style(LineHeightStyle::UiLabel)
            .truncate();

        let mut row = ListItem::new(format!("theme-submenu-item-{}", t.id))
            .selected(is_active)
            .child(div().flex_1().min_w_0().child(label));

        if is_active {
            row = row.end_slot(
                gpui_svg(IconName::Check)
                    .size(px(12.0))
                    .text_color(theme.text.accent)
                    .flex_shrink_0(),
            );
        }

        if let Some(ref hover_cb) = callbacks.on_theme_hover {
            let cb = Rc::clone(hover_cb);
            let tid = t.id.clone();
            row = row.on_hover(move |hovered, window, cx| {
                if *hovered {
                    cb(tid.clone(), window, cx);
                }
            });
        }

        if let Some(ref commit_cb) = callbacks.on_theme_commit {
            let cb = Rc::clone(commit_cb);
            let tid = t.id.clone();
            row = row.on_mouse_down(move |_, window, cx| {
                cx.stop_propagation();
                cb(tid.clone(), window, cx);
            });
        }

        sub_list = sub_list.child(row.render(theme));
    }

    let (sub_x, sub_y) = if let Some(b) = callbacks
        .theme_item_bounds
        .as_ref()
        .and_then(|cell| cell.get())
    {
        (f32::from(b.right()) + 4.0, f32::from(b.top()) - 6.0)
    } else {
        let main_x = callbacks
            .anchor_bounds
            .map(|b| f32::from(b.left()))
            .unwrap_or(10.0);
        let main_y = callbacks
            .anchor_bounds
            .map(|b| f32::from(b.bottom()) + 4.0)
            .unwrap_or(TITLEBAR_HEIGHT + 4.0);
        (main_x + MAIN_MENU_WIDTH + 4.0, main_y + theme_row_y_offset)
    };
    let submenu_est_h = (themes.len() as f32 * MENU_ITEM_HEIGHT + 18.0).min(360.0);
    let mut sub_popover = PopoverContainer::new("main-menu-theme-submenu", sub_x, sub_y)
        .width(THEME_SUBMENU_WIDTH)
        .max_height(submenu_est_h)
        .backdrop_top(TITLEBAR_HEIGHT)
        .defer_priority(2);
    if let Some((vw, vh)) = viewport_size {
        sub_popover = sub_popover.viewport_size(vw, vh);
    }

    let sub_el = sub_popover.render(theme, sub_list.into_any_element());

    div()
        .id("main-menu-overlay-layer")
        .absolute()
        .inset_0()
        .child(main_el)
        .child(sub_el)
        .into_any_element()
}
