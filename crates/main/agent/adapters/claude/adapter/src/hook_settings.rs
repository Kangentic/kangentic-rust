//! What the hooks of Claude and of Droid have in common. Droid took Claude's settings and its replies.

use kangentic_agent_common::agent::directive_builders::Directive;
use kangentic_agent_common::agent::hook_utils::HookCommandError;
use kangentic_shared_types::EventType;
use serde_json::{Value, json};

/// A command of one of the app's other hooks, and the tools the CLI runs it for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedCommand {
    pub matcher: String,
    pub command: String,
}

/// Writes the command that reports an event.
pub type EventCommand<'a> = dyn Fn(EventType, &[String]) -> Result<String, HookCommandError> + 'a;

/// What makes the CLI refuse a tool, and tell the model why. It holds in every mode, and for a subagent.
pub(crate) fn denial(reason: &str) -> Value {
    json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    } })
}

pub(crate) fn texts(values: &[&str]) -> Vec<String> {
    values.iter().map(|&value| value.to_owned()).collect()
}

/// A directive that is written out in the code.
pub(crate) fn fixed(directive: Directive) -> String {
    #[expect(
        clippy::expect_used,
        reason = "only an empty list is refused, and each list here is written out"
    )]
    directive.expect("a directive of a hook")
}
