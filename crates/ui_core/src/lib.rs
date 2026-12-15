//! UI-agnostic presentation core shared between `uwu-ui-gui` (`egui`) and `uwu-ui-gpui` (`gpui`).

pub mod actions;
pub mod animation;
pub mod cli;
pub mod overlay;
pub mod reducer;
pub mod session;
pub mod state;
pub mod theme;

pub use actions::{AppAction, AppEvent};
pub use cli::CliArgs;
pub use overlay::{OverlayLayer, OverlayStack, RemoteModalPlacement};
pub use session::{GuiSession, StreamSummary};
pub use state::{ActiveTab, GuiViewState, ScrollAlign, ScrollCommand, RAW_STREAM_LIMIT};
