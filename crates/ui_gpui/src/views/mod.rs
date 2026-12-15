//! Pure GPUI top-level views module.

pub mod detail;
pub mod header;
pub mod modals;
pub mod remote_servers;
pub mod table;
pub mod toasts;
pub mod welcome;

pub use detail::{
    cluster_log_fields, extract_parsed_fields, DetailInspectorEvent, DetailInspectorView,
    DETAIL_DEFAULT_WIDTH, DETAIL_MAX_WIDTH, DETAIL_MIN_WIDTH,
};
pub use header::window_controls::{
    render_resize_borders, CaptionButtonType, WindowCloseCallback, WindowControlsPlatform,
    TITLEBAR_HEIGHT, WINDOW_CONTROL_BTN_HEIGHT, WINDOW_CONTROL_BTN_WIDTH,
};
pub use header::{TitleBarEvent, TitleBarView};
pub use table::{
    compute_scrollbar_geometry, should_trigger_reverse_pagination, LogTableEvent, LogTableView,
    OpenCellContextMenu, ScrollbarGeometry, TabScrollState, TableSessionScrollState,
    TABLE_ROW_HEIGHT,
};
pub use toasts::{
    build_buffer_overflow_toast, build_field_collision_toast, format_collision_summary,
    render_toast_stack_interactive, ToastAction, ToastActionCallback, ToastDismiss,
    ToastDismissCallback, ToastItem, ToastStackState, ToastTone, MAX_VISIBLE_TOASTS,
    TOAST_MAX_WIDTH,
};
pub use welcome::{
    recent_workspace_labels, render_welcome_view_interactive, welcome_quick_actions,
    WelcomeActionCallback, WelcomeActionHint,
};
