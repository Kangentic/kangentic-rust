//! How an agent's own reports tell that a command went to the background, or stopped.
//!
//! Each adapter writes one [`BackgroundCommandSpec`], and it reaches the hook scripts as JSON.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use kangentic_shared_types::{SessionEvent, text_enum};

/// A shell id an agent may report, as a pattern for JavaScript. `\w` is ASCII only there.
pub const SHELL_ID_PATTERN_SOURCE: &str = r"^[\w-]{1,64}$";

/// Whether [`SHELL_ID_PATTERN_SOURCE`] matches. Of a start ask [`named_shell_id_of`], because a command of one
/// word matches too.
#[must_use]
pub fn is_shell_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// The id of the shell that a `background_shell_start` names. `None` when it has the command in its place, as
/// an agent writes it that has no id yet.
#[must_use]
pub fn named_shell_id_of(event: &SessionEvent) -> Option<&String> {
    let is_command = event.detail_is_command == Some(true);
    event
        .detail
        .as_ref()
        .filter(|detail| !is_command && is_shell_id(detail))
}

/// The keys that lead to a value in a hook's payload.
pub type PayloadPath = Vec<String>;

/// The value at `path` is exactly this one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PayloadCondition {
    pub path: PayloadPath,
    /// A text, a number, a boolean or `null`.
    pub equals: Value,
}

/// Where a call's payload holds the shell's id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum BackgroundIdSource {
    /// Inside a text, after `before` and up to `after`.
    Text {
        path: PayloadPath,
        before: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        /// `before` has to be the start of the text.
        #[serde(skip_serializing_if = "Option::is_none")]
        at_start: Option<bool>,
    },
    /// The value is the id.
    Value { path: PayloadPath },
}

/// Which tool calls count, and where their shell ids are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCallMatch {
    /// The payload's key with the tool's name.
    pub tool_field: String,
    pub tools: Vec<String>,
    /// All of these hold.
    pub when: Vec<PayloadCondition>,
    /// None of these holds.
    pub unless: Vec<PayloadCondition>,
    /// The first one that gives an id wins.
    pub id_sources: Vec<BackgroundIdSource>,
}

/// A call that starts a command in the background.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundLaunchMatch {
    #[serde(flatten)]
    pub call: BackgroundCallMatch,
    pub command_path: PayloadPath,
}

/// What an adapter knows about its agent's background commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCommandSpec {
    pub launch: BackgroundLaunchMatch,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<BackgroundCallMatch>,
    /// The answer to a launch hook that carries the hint text. Any JSON, and `null` is an answer too.
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub hint_reply: Option<Value>,
}

/// Keeps a `null` that is there apart from a missing key.
fn present_value<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

text_enum! {
    /// What reports an agent's background commands.
    pub enum BackgroundCommandSource {
        Hooks = "hooks",
        SessionHistory = "session-history",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCommandSupport {
    pub source: BackgroundCommandSource,
    /// A launch gets a hint back about commands that keep running.
    pub launch_hint: bool,
}
