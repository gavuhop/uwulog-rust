//! Pure GPUI Remote Servers modal state types (Stage 6).

use std::time::Instant;
use uwu_core_workspace::{ServerConnection, SshConnectionOptions};
use uwu_icons::IconName;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPickerState {
    pub server: ServerConnection,
    pub path_query: String,
    pub current_dir: String,
    pub entries: Vec<String>,
    pub selected_index: usize,
    pub focus_input: bool,
}

impl FolderPickerState {
    pub fn new(
        server: ServerConnection,
        initial_dir: impl Into<String>,
        entries: Vec<String>,
    ) -> Self {
        let dir = initial_dir.into();
        let query = if dir.ends_with('/') {
            dir.clone()
        } else {
            format!("{dir}/")
        };
        Self {
            server,
            path_query: query,
            current_dir: dir,
            entries,
            selected_index: 0,
            focus_input: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SshPickerStage {
    #[default]
    Input,
    HostKeyVerification {
        prompt_message: String,
        user_input: String,
    },
    PasswordPrompt {
        prompt_message: String,
        password_input: String,
        is_masked: bool,
        error_message: Option<String>,
    },
    Connecting {
        status_message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshPickerState {
    pub input_query: String,
    pub suggested_hosts: Vec<String>,
    pub selected_index: usize,
    pub focus_input: bool,
    pub stage: SshPickerStage,
    pub parsed_options: Option<SshConnectionOptions>,
    pub error_message: Option<String>,
}

impl SshPickerState {
    pub fn new(suggested_hosts: Vec<String>) -> Self {
        Self {
            input_query: String::new(),
            suggested_hosts,
            selected_index: 0,
            focus_input: true,
            stage: SshPickerStage::Input,
            parsed_options: None,
            error_message: None,
        }
    }

    pub fn target_title(&self) -> String {
        self.parsed_options
            .as_ref()
            .map(SshConnectionOptions::target_string)
            .unwrap_or_else(|| {
                let trimmed = self.input_query.trim();
                if trimmed.is_empty() {
                    "SSH Server".to_string()
                } else {
                    trimmed.to_string()
                }
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevContainerPickerStage {
    Connecting { local_folder: String },
    Error(String),
}

impl Default for DevContainerPickerStage {
    fn default() -> Self {
        Self::Error("No local project folder is open.".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DevContainerPickerState {
    pub stage: DevContainerPickerStage,
}

impl DevContainerPickerState {
    pub fn connecting(local_folder: impl Into<String>) -> Self {
        Self {
            stage: DevContainerPickerStage::Connecting {
                local_folder: local_folder.into(),
            },
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            stage: DevContainerPickerStage::Error(message.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerOptionAction {
    RemoveServer,
    EditNickname,
    CopyAddress(String),
    GoBack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerOptionItem {
    pub action: ServerOptionAction,
    pub icon: IconName,
    pub label: String,
    pub end_slot: Option<String>,
    pub is_destructive: bool,
}

impl ServerOptionItem {
    /// Generates context-appropriate options for the given remote server connection.
    pub fn list_for_server(server: &ServerConnection) -> Vec<Self> {
        match server {
            ServerConnection::Wsl(_) => vec![
                Self {
                    action: ServerOptionAction::RemoveServer,
                    icon: IconName::Trash,
                    label: "Remove Distro".to_string(),
                    end_slot: None,
                    is_destructive: true,
                },
                Self {
                    action: ServerOptionAction::GoBack,
                    icon: IconName::ArrowLeft,
                    label: "Go Back".to_string(),
                    end_slot: None,
                    is_destructive: false,
                },
            ],
            ServerConnection::Ssh(conn) => {
                let nickname_label = if conn.nickname.is_some() {
                    "Edit Nickname"
                } else {
                    "Add Nickname to Server"
                };
                let target = conn.target_string();
                vec![
                    Self {
                        action: ServerOptionAction::EditNickname,
                        icon: IconName::Pencil,
                        label: nickname_label.to_string(),
                        end_slot: None,
                        is_destructive: false,
                    },
                    Self {
                        action: ServerOptionAction::CopyAddress(target.clone()),
                        icon: IconName::Copy,
                        label: "Copy Server Address".to_string(),
                        end_slot: Some(target),
                        is_destructive: false,
                    },
                    Self {
                        action: ServerOptionAction::RemoveServer,
                        icon: IconName::Trash,
                        label: "Remove Server".to_string(),
                        end_slot: None,
                        is_destructive: true,
                    },
                    Self {
                        action: ServerOptionAction::GoBack,
                        icon: IconName::ArrowLeft,
                        label: "Go Back".to_string(),
                        end_slot: None,
                        is_destructive: false,
                    },
                ]
            }
            ServerConnection::Docker(conn) => {
                let target = conn.container_name.clone();
                vec![
                    Self {
                        action: ServerOptionAction::CopyAddress(target.clone()),
                        icon: IconName::Copy,
                        label: "Copy Container Name".to_string(),
                        end_slot: Some(target),
                        is_destructive: false,
                    },
                    Self {
                        action: ServerOptionAction::RemoveServer,
                        icon: IconName::Trash,
                        label: "Remove Dev Container".to_string(),
                        end_slot: None,
                        is_destructive: true,
                    },
                    Self {
                        action: ServerOptionAction::GoBack,
                        icon: IconName::ArrowLeft,
                        label: "Go Back".to_string(),
                        end_slot: None,
                        is_destructive: false,
                    },
                ]
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerOptionsState {
    pub server: ServerConnection,
    pub selected_index: usize,
    pub copied_flash_time: Option<Instant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RemoteSubView {
    #[default]
    List,
    WslPicker,
    SshPicker(SshPickerState),
    DevContainerPicker(DevContainerPickerState),
    FolderPicker(FolderPickerState),
    ServerOptions(ServerOptionsState),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RemoteNavAction {
    #[default]
    None,
    Navigate(Box<RemoteSubView>),
    Back,
}

impl RemoteNavAction {
    pub fn navigate(subview: RemoteSubView) -> Self {
        Self::Navigate(Box::new(subview))
    }
}

#[derive(Clone, Default)]
pub struct RemoteModalState {
    pub search_query: String,
    pub selected_index: usize,
    pub subview: RemoteSubView,
    pub history: Vec<RemoteSubView>,
}

impl RemoteModalState {
    /// Transitions to `next`, pushing the current subview onto the back-stack and resetting `selected_index`.
    pub fn navigate(&mut self, next: RemoteSubView) {
        let current = std::mem::replace(&mut self.subview, next);
        self.history.push(current);
        self.selected_index = 0;
    }

    /// Pops the previous subview from history. Returns `false` if already at the root subview.
    pub fn back(&mut self) -> bool {
        if let Some(prev) = self.history.pop() {
            self.subview = prev;
            true
        } else {
            false
        }
    }

    /// Resets modal state back to a clean root `List` view.
    pub fn reset(&mut self) {
        self.search_query.clear();
        self.selected_index = 0;
        self.subview = RemoteSubView::List;
        self.history.clear();
    }
}
