//! The hook that answers a CLI's question about a plan, from the file
//! [`PlanApprovalWriter`](crate::plan_approval::PlanApprovalWriter) keeps. It reads the file each time, so a
//! setting changed while the agent plans counts.

use indexmap::IndexMap;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, HookCommandError, HookScript, HookShell, encode_hook_spec,
};
use kangentic_shared_types::PermissionMode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A text in a reply that the hook replaces with the tool's input.
pub const PLAN_APPROVAL_TOOL_INPUT: &str = "{{toolInput}}";
/// A text in a reply that the hook replaces with the mode the session goes on in.
pub const PLAN_APPROVAL_MODE: &str = "{{mode}}";

/// How the hook answers a CLI's plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanApprovalHookSpec {
    /// The payload's key with the tool's name.
    pub tool_field: String,
    /// The tool that ends a plan. No other is answered.
    pub tool: String,
    /// The key with the tool's input, which the reply repeats as it came.
    pub input_field: String,
    /// What the hook prints to approve, with the two texts above in place.
    pub reply: Value,
    /// The CLI's own names for the modes it calls something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<IndexMap<PermissionMode, String>>,
}

/// The same hook on a second question: a tool the project allows, about which the CLI asks in plan mode anyway.
/// It answers only while the file approves the plan, which covers the sessions nobody watches. `tools` and
/// `prefixes` are what the hook tells the two apart by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanToolApprovalHookSpec {
    pub tool_field: String,
    /// The payload's key with the session's mode.
    pub mode_field: String,
    /// The modes it answers in, in the CLI's own words.
    pub modes: Vec<String>,
    /// The tools it answers, by their whole name.
    pub tools: Vec<String>,
    /// And by how their name starts.
    pub prefixes: Vec<String>,
    /// The tools it never answers, whatever the two above say.
    pub excluded_tools: Vec<String>,
    pub excluded_prefixes: Vec<String>,
    /// Calls it answers by what they ask for. An excluded tool stays unanswered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_judged_tools: Option<Vec<PlanToolInputJudgedCall>>,
    /// What the hook prints to approve, as it is.
    pub reply: Value,
}

/// A tool that only reads or publishes for some values of an argument, and edits or deletes for others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanToolInputJudgedCall {
    pub tool: String,
    /// The payload's key with the tool's input.
    pub input_field: String,
    /// The argument that says what the call does.
    pub action_field: String,
    /// The values the hook answers.
    pub allow: Vec<String>,
    /// What a call without that argument does. `None` leaves such a call alone.
    pub when_missing: Option<String>,
}

/// The hook's command. The spec is one of the two above.
///
/// # Errors
/// When the shell cannot carry one of the paths.
pub fn plan_approval_command(
    hook: &AgentHook,
    windows_shell: HookShell,
    decision_path: &str,
    events_path: &str,
    spec: &impl Serialize,
) -> Result<String, HookCommandError> {
    let arguments = [
        hook.quote_path(decision_path, windows_shell)?,
        hook.quote_path(events_path, windows_shell)?,
        encode_hook_spec(spec),
    ];
    hook.command(windows_shell, HookScript::PlanApproval, &arguments)
}
