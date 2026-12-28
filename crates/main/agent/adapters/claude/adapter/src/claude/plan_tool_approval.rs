//! `plan-tool-approval.ts`: which tools the plan approval hook answers for, while a plan is approved by itself.
//!
//! In plan mode Claude asks about every tool that is not marked as only reading, also about one the user allowed. A
//! session nobody watches would wait there. So the hook answers for the MCP tools the user's own rules allow. Its answer
//! outranks a rule that asks, so a tool with such a rule, or with one that denies, is left out here.
//!
//! The app's own server is never answered for: the app allows it in every session, and what changes the board has to ask
//! while the agent plans.

use indexmap::IndexSet;
use kangentic_agent_launch::hooks::{PlanToolApprovalHookSpec, PlanToolInputJudgedCall};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The built-in tools the hook answers for by what the call asks, without a rule. No tool that edits files or runs
/// commands is ever among them.
#[must_use]
pub fn claude_plan_input_judged_tools() -> Vec<PlanToolInputJudgedCall> {
    vec![PlanToolInputJudgedCall {
        tool: "Artifact".to_owned(),
        input_field: "tool_input".to_owned(),
        action_field: "action".to_owned(),
        allow: ["read", "list", "publish"].map(str::to_owned).to_vec(),
        when_missing: Some("publish".to_owned()),
    }]
}

/// The `permissions` of one settings file. They can hold anything.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ClaudePermissionLists {
    pub allow: Option<Value>,
    pub deny: Option<Value>,
    pub ask: Option<Value>,
}

/// The tools the hook may answer for, and those it never does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanToolApprovalRules {
    pub tools: Vec<String>,
    pub prefixes: Vec<String>,
    pub excluded_tools: Vec<String>,
    pub excluded_prefixes: Vec<String>,
    /// Those of [`claude_plan_input_judged_tools`] that no rule names.
    pub input_judged_tools: Vec<PlanToolInputJudgedCall>,
}

const MCP_TOOL_PREFIX: &str = "mcp__";
const KANGENTIC_TOOLS_PREFIX: &str = "mcp__kangentic__";

/// The hook's matcher: every MCP tool, and the built-in ones above.
#[must_use]
pub fn claude_plan_tool_approval_matcher() -> String {
    let built_in = claude_plan_input_judged_tools()
        .into_iter()
        .map(|call| call.tool);
    let all: Vec<String> = [format!("{MCP_TOOL_PREFIX}.*")]
        .into_iter()
        .chain(built_in)
        .collect();
    all.join("|")
}

enum McpRule {
    Tool(String),
    Prefix(String),
}

/// `mcp__server` and `mcp__server__*` are every tool of a server, and `mcp__server__tool` is one. No other rule allows
/// anything here.
fn parse_mcp_rule(rule: &str) -> Option<McpRule> {
    let rest = rule
        .strip_prefix(MCP_TOOL_PREFIX)
        .filter(|rest| !rest.contains('('))?;
    let Some((server, tool)) = rest.split_once("__") else {
        let is_server = !rest.is_empty() && !rest.contains('*');
        return is_server.then(|| McpRule::Prefix(format!("{rule}__")));
    };
    if server.is_empty() || server.contains('*') || tool.is_empty() {
        None
    } else if tool == "*" {
        Some(McpRule::Prefix(format!("{MCP_TOOL_PREFIX}{server}__")))
    } else {
        (!tool.contains('*')).then(|| McpRule::Tool(rule.to_owned()))
    }
}

/// The texts of a list of rules.
fn rules_in(list: Option<&Value>) -> impl Iterator<Item = &str> {
    let rules = list.and_then(Value::as_array).into_iter().flatten();
    rules.filter_map(Value::as_str)
}

/// What a rule that asks or denies keeps from the hook. One that is read too widely costs a question, never a call the
/// user meant to see.
fn exclusion_of(rule: &str) -> Option<McpRule> {
    if let Some(parsed) = parse_mcp_rule(rule) {
        return Some(parsed);
    }
    let names = |tool: &str| {
        let rest = rule.strip_prefix(tool);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('('))
    };
    let mut built_in = claude_plan_input_judged_tools().into_iter();
    if let Some(call) = built_in.find(|call| names(&call.tool)) {
        return Some(McpRule::Tool(call.tool));
    }
    let literal = rule.split(['*', '(']).next().unwrap_or(rule);
    rule.starts_with(MCP_TOOL_PREFIX)
        .then(|| McpRule::Prefix(literal.to_owned()))
}

/// The rules of a session, from every settings file Claude reads for it. `None` when the hook may answer nothing.
///
/// `always_excluded_prefixes` are those of the browser servers that are refused anyway.
#[must_use]
pub fn plan_tool_approval_rules(
    layers: &[ClaudePermissionLists],
    always_excluded_prefixes: &[String],
) -> Option<PlanToolApprovalRules> {
    let (mut tools, mut prefixes) = (IndexSet::new(), IndexSet::new());
    let mut excluded_tools = IndexSet::new();
    let mut excluded_prefixes = IndexSet::from([KANGENTIC_TOOLS_PREFIX.to_owned()]);
    excluded_prefixes.extend(always_excluded_prefixes.iter().cloned());
    for layer in layers {
        for rule in rules_in(layer.allow.as_ref()).filter_map(parse_mcp_rule) {
            match rule {
                McpRule::Tool(name) => tools.insert(name),
                McpRule::Prefix(prefix) => prefixes.insert(prefix),
            };
        }
        let refused = rules_in(layer.deny.as_ref()).chain(rules_in(layer.ask.as_ref()));
        for rule in refused.filter_map(exclusion_of) {
            match rule {
                McpRule::Tool(name) => excluded_tools.insert(name),
                McpRule::Prefix(prefix) => excluded_prefixes.insert(prefix),
            };
        }
    }
    // The hook checks each call against the exclusions again, so a server that stays still loses the tools they name.
    let is_left = |name: &str| {
        let mut prefixes = excluded_prefixes.iter();
        !excluded_tools.contains(name) && !prefixes.any(|prefix| name.starts_with(prefix.as_str()))
    };
    tools.retain(|name: &String| is_left(name));
    prefixes.retain(|prefix: &String| is_left(prefix));
    let mut input_judged_tools = claude_plan_input_judged_tools();
    input_judged_tools.retain(|call| is_left(&call.tool));
    if tools.is_empty() && prefixes.is_empty() && input_judged_tools.is_empty() {
        return None;
    }
    Some(PlanToolApprovalRules {
        tools: tools.into_iter().collect(),
        prefixes: prefixes.into_iter().collect(),
        excluded_tools: excluded_tools.into_iter().collect(),
        excluded_prefixes: excluded_prefixes.into_iter().collect(),
        input_judged_tools,
    })
}

/// What the hook has to know for these rules. Its reply repeats no input, which only a tool that asks something needs.
#[must_use]
pub fn claude_plan_tool_approval_spec(rules: PlanToolApprovalRules) -> PlanToolApprovalHookSpec {
    PlanToolApprovalHookSpec {
        tool_field: "tool_name".to_owned(),
        mode_field: "permission_mode".to_owned(),
        modes: vec!["plan".to_owned()],
        tools: rules.tools,
        prefixes: rules.prefixes,
        excluded_tools: rules.excluded_tools,
        excluded_prefixes: rules.excluded_prefixes,
        input_judged_tools: Some(rules.input_judged_tools),
        reply: json!({ "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": { "behavior": "allow" },
        } }),
    }
}

/// Whether the hook of any session could answer for this tool.
#[must_use]
pub fn may_approve_claude_plan_tool(tool_name: &str) -> bool {
    let mut built_in = claude_plan_input_judged_tools().into_iter();
    built_in.any(|call| call.tool == tool_name)
        || (tool_name.starts_with(MCP_TOOL_PREFIX)
            && !tool_name.starts_with(KANGENTIC_TOOLS_PREFIX))
}
