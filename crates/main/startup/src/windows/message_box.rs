//! A message with buttons, over a window or alone.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    Warning,
    Error,
}

/// `Electron.MessageBoxOptions`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageBox {
    #[serde(rename = "type")]
    pub kind: MessageKind,
    pub title: String,
    pub message: String,
    pub detail: String,
    pub buttons: Vec<String>,
    /// The button that Enter presses. The system chooses when there is none.
    #[serde(rename = "defaultId", skip_serializing_if = "Option::is_none")]
    pub default_button: Option<usize>,
    /// The button that Escape presses.
    #[serde(rename = "cancelId", skip_serializing_if = "Option::is_none")]
    pub cancel_button: Option<usize>,
}
