//! What a system dialog is asked for.

use serde::{Deserialize, Serialize};

use crate::{NotificationEventKey, OrUnknown};

/// Optional native folder-picker dialog customization (dialog.selectFolder).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectFolderOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_label: Option<String>,
    /// macOS only; ignored on Windows/Linux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_path: Option<String>,
}

/// Optional native file-picker dialog customization (dialog.selectFile).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectFileOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The folder the dialog opens in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationInput {
    pub title: String,
    pub body: String,
    pub project_id: String,
    pub task_id: String,
    /// The event this notice reports, which picks its sound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<OrUnknown<NotificationEventKey>>,
}

/// The answer to a Custom file choice in the sound picker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CustomSoundPick {
    Picked { file_name: String },
    Cancelled,
    Refused { reason: String },
}
