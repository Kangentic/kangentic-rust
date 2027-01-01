//! `tool-call-logging.ts`: which arguments of a create or an update arrived. A client can drop the labels of
//! a call with a long description before it gets here, and this is how the agent hears of it.

use std::sync::{Mutex, PoisonError};

use kangentic_shared_domain::js::{in_property_order, length};
use serde_json::{Map, Value};

/// From this many characters on, missing labels may have been dropped.
pub const LARGE_DESCRIPTION_WARN_THRESHOLD: usize = 1000;

/// A tool whose arguments are looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectedTool {
    CreateTask,
    UpdateTask,
}

impl InspectedTool {
    const ALL: [Self; 2] = [Self::CreateTask, Self::UpdateTask];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CreateTask => "kangentic_create_task",
            Self::UpdateTask => "kangentic_update_task",
        }
    }
}

/// What was noticed in one request, for the tools it calls.
#[derive(Debug, Default)]
pub struct ToolArgumentNotices {
    without_labels: Mutex<[Option<usize>; 2]>,
}

impl ToolArgumentNotices {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The length of the long description that came without labels.
    #[must_use]
    pub fn labels_absent_with_large_description(&self, tool: InspectedTool) -> Option<usize> {
        self.without_labels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)[tool as usize]
    }

    fn note(&self, tool: InspectedTool, description_length: usize) {
        self.without_labels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)[tool as usize] = Some(description_length);
    }
}

/// Logs the argument names of each create and update in a request's body, never their values.
pub fn log_mcp_tool_arguments(body: &Value, notices: Option<&ToolArgumentNotices>) {
    match body {
        Value::Array(messages) => messages
            .iter()
            .for_each(|message| log_message(message, notices)),
        message => log_message(message, notices),
    }
}

fn log_message(message: &Value, notices: Option<&ToolArgumentNotices>) {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return;
    }
    let Some(params) = message.get("params") else {
        return;
    };
    let called = params.get("name").and_then(Value::as_str);
    let Some(tool) = InspectedTool::ALL
        .into_iter()
        .find(|tool| Some(tool.name()) == called)
    else {
        return;
    };
    let name = tool.name();
    let arguments = params.get("arguments");
    let keys = arguments.map(keys_of).unwrap_or_default().join(", ");
    let none = Map::new();
    let arguments = arguments.and_then(Value::as_object).unwrap_or(&none);
    let has_labels = arguments.contains_key("labels");
    let description_length = arguments
        .get("description")
        .and_then(Value::as_str)
        .map_or(0, length);
    if !has_labels && description_length >= LARGE_DESCRIPTION_WARN_THRESHOLD {
        if let Some(notices) = notices {
            notices.note(tool, description_length);
        }
        tracing::warn!(
            "[mcp-http] {name}: 'labels' absent in received arguments alongside a {description_length}-char description. \
            If labels were expected on this call, this is the known large-payload drop upstream of Kangentic \
            (MCP client tool-call emission); set labels via a separate labels-only kangentic_update_task. \
            Received argument keys: [{keys}]."
        );
    } else {
        tracing::info!(
            "[mcp-http] {name}: received argument keys [{keys}], hasLabels={has_labels}, descriptionLength={description_length}"
        );
    }
}

/// `Object.keys(value)`
fn keys_of(value: &Value) -> Vec<String> {
    match value {
        Value::Object(members) => in_property_order(members)
            .into_iter()
            .map(|(key, _)| key.clone())
            .collect(),
        Value::Array(members) => (0..members.len()).map(|index| index.to_string()).collect(),
        _ => Vec::new(),
    }
}
