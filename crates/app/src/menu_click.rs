//! What the page tells the window's program of a right click: the parts of `ContextMenuParams` that the original reads.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuClick {
    pub x: f64,
    pub y: f64,
    /// `editFlags.canPaste`: what has the keyboard takes text.
    pub can_paste: bool,
    /// The address of the picture that was clicked, in the main window alone.
    pub picture: Option<String>,
    /// The window's program has no language of its own.
    pub language: String,
}
