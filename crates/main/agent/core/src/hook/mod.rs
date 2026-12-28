//! What an agent's CLI starts as its hook, its status line and its relay to our tools.
//!
//! The original has seven scripts for node. They are one program here, `agent-hook`, whose first argument is the
//! old name of a script. A CLI in a WSL distro or on an SSH host runs a shell script instead, which hands its
//! input to the app, and the app answers it with the same functions ([`Bridges`]).

pub mod background;
pub mod browser_policy;
pub mod design_edit;
pub mod event;
pub mod json;
pub mod plan_approval;
pub mod program;
pub mod relay;
mod spec;

use serde_json::Value;

use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::{
    HookBridges, HookEvent, PlanApproval, PlanApprovalQuestion,
};

use json::Json;

/// The longest input of a hook that answers a tool call. A longer one is a foreground command's output.
const MAX_INPUT_UNITS: usize = 1024 * 1024;

/// `text.length > limit`
fn is_longer_than(text: &str, limit: usize) -> bool {
    // No text has more units than bytes.
    text.len() > limit && text.encode_utf16().nth(limit).is_some()
}

/// The hooks as the app runs them itself, for a CLI that is not on this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bridges;

impl HookBridges for Bridges {
    fn event_lines(&self, event: &HookEvent<'_>, log_error: &dyn Fn(&str)) -> Vec<String> {
        event::transform_hook_event(event, log_error)
    }

    fn background_shell_hint(&self, encoded_spec: &str, input: &str) -> Option<String> {
        background::background_shell_hint_reply(encoded_spec, input)
    }

    fn browser_policy(&self, encoded_spec: &str, input: &str) -> Option<String> {
        browser_policy::browser_policy_reply(encoded_spec, input, |path| {
            SystemFiles.read_text(path)
        })
    }

    fn design_edit(&self, encoded_spec: &str, input: &str) -> Option<String> {
        design_edit::design_edit_reply(encoded_spec, Some(input))
    }

    fn plan_approval(
        &self,
        question: &PlanApprovalQuestion<'_>,
    ) -> Result<Option<PlanApproval>, Caught> {
        let decision = || Json::from(question.decision);
        plan_approval::plan_approval_answer(
            question.encoded_spec,
            question.input,
            decision,
            question.now_ms,
        )
        .map(|answer| {
            answer.map(|answer| PlanApproval {
                // A marker holds a time, a kind and a tool or a short text, so it is always JSON.
                marker: serde_json::from_str(&answer.marker.stringify()).unwrap_or(Value::Null),
                reply: answer.reply,
            })
        })
        .map_err(|error| Caught::named("Error", &error.to_string()))
    }
}

#[cfg(test)]
mod tests;
