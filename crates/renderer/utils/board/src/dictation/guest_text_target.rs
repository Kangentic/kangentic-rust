//! Reads and writes the focused field of a Browser pane's page.
//!
//! The page belongs to a web site and runs in a process of its own, so the only way in is a script. Both
//! scripts stay JavaScript for that reason. They are the original's, letter for letter.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::page::GuestView;

const PROBE_SCRIPT: &str = include_str!("../guest_probe.js");
const WRITE_SCRIPT: &str = include_str!("../guest_write.js");

/// Where a field is, in the guest page's own pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GuestFieldRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GuestFieldRefusal {
    Password,
    NotText,
    /// Nothing that takes text has the focus.
    None,
}

/// What has the focus in the guest page.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum GuestFieldProbe {
    Accepted {
        value: String,
        selection_start: usize,
        selection_end: usize,
        rect: GuestFieldRect,
        /// An editor made of ordinary elements, whose text the script does not read.
        rich_text: bool,
    },
    Refused {
        reason: GuestFieldRefusal,
        rect: Option<GuestFieldRect>,
    },
}

/// Asks the guest page which field has the focus. The script starts at once. `None` when it does not answer.
pub fn probe_guest_field(
    webview: &impl GuestView,
) -> impl Future<Output = Option<GuestFieldProbe>> + 'static {
    let answer = webview.run_script(PROBE_SCRIPT);
    async move { serde_json::from_value(answer.await.ok()?).ok() }
}

/// Sets the focused field's text, or types it over the last `previous_length` characters of an editor. The
/// script starts at once. The answer is false when nothing was written.
pub fn write_guest_field(
    webview: &impl GuestView,
    value: &str,
    caret: usize,
    previous_length: usize,
) -> impl Future<Output = bool> + 'static {
    let value = Value::from(value);
    let answer = webview.run_script(&format!(
        "({WRITE_SCRIPT})({value}, {caret}, {previous_length})"
    ));
    async move { answer.await.is_ok_and(|answer| answer == Value::Bool(true)) }
}
