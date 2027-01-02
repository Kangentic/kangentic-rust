//! `hook-manager.ts`: the hooks a session's settings give Claude.

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::background_shell_hint_hook::{
    BACKGROUND_SHELL_HINT_TEXT, BackgroundShellHintSpec,
};
use kangentic_agent_common::agent::hooks::browser_policy_hook::{
    BROWSER_POLICY_DENY_TEXT, BrowserPolicyHookSpec, BrowserPolicyInput, browser_policy_spec,
};
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, HookCommandError, HookShell, safely_update_settings_file,
};
use kangentic_agent_common::agent::prompt::directive_builders::*;
use kangentic_agent_launch::hooks::{
    DesignEditHookSpec, DesignEditInput, PLAN_APPROVAL_MODE, PLAN_APPROVAL_TOOL_INPUT,
    PlanApprovalHookSpec, design_edit_spec,
};
use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::agent::{BackgroundCallMatch, BackgroundIdSource};
use kangentic_shared_types::{EventType, Number, PermissionWaitKind};
use serde_json::{Value, json};

use crate::Machine;
use crate::claude::plan::plan_tool_approval::claude_plan_tool_approval_matcher;
use crate::claude::plan::question_tool::CLAUDE_QUESTION_TOOL;
use crate::claude::transcript::file_change_tools::claude_file_change_tools;
use crate::claude::transcript::subagent_usage_parser::CLAUDE_SUBAGENT_SPAWN_TOOL;
pub use crate::hook_settings::{EventCommand, MatchedCommand};
use crate::hook_settings::{denial, fixed, texts};

/// The tool that publishes a page to claude.ai.
pub const CLAUDE_ARTIFACT_PUBLISH_TOOL: &str = "Artifact";

/// The shell Claude runs its hooks and its status line in on Windows: Git Bash, or PowerShell without one.
pub const CLAUDE_BRIDGE_SHELL: HookShell = HookShell::ShOrPowerShell;

/// The tool that ends a plan.
const PLAN_EXIT_TOOL: &str = "ExitPlanMode";

/// The tools that can leave a command running.
const BACKGROUND_SHELL_TOOLS: [&str; 2] = ["Bash", "PowerShell"];

/// The `hooks` of a settings file: the entries of each event. A user's own entry can hold anything.
pub type ClaudeHooks = IndexMap<String, Vec<Value>>;

/// One entry of [`ClaudeHooks`] that runs a command.
fn entry(matcher: &str, command: &str) -> Value {
    json!({ "matcher": matcher, "hooks": [{ "type": "command", "command": command }] })
}

/// A publish answers with the link of the page. The tool also reads, lists and deletes, and names a page in those
/// answers too, so only a publish counts, which is also what a call with no action is. A page made from a type names the
/// type's link second, so only the first counts.
fn artifact_publish_spec() -> ToolUrlsSpec {
    ToolUrlsSpec {
        tool_field: "tool_name".to_owned(),
        tools: texts(&[CLAUDE_ARTIFACT_PUBLISH_TOOL]),
        response_path: texts(&["tool_response"]),
        action_path: Some(texts(&["tool_input", "action"])),
        actions: Some(texts(&["publish"])),
        allow_no_action: Some(true),
        title_path: Some(texts(&["tool_input", "title"])),
        limit: Some(Number::new(1.0)),
    }
}

/// What a session's hooks have beside those every session has. An empty command is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildHooksOptions {
    /// Reports the text of each prompt, for a Command Terminal to name itself by. A task keeps its prompts out of its
    /// events.
    pub capture_prompt_text: bool,
    /// Answers the plan, and nothing else Claude asks.
    pub plan_approval_command: Option<String>,
    /// Answers for the tools of [`plan_tool_approval_rules`](crate::claude::plan::plan_tool_approval::plan_tool_approval_rules).
    pub plan_tool_approval_command: Option<String>,
    /// Tells the agent how to mark a server it left running. Only for a session that has the tool for it.
    pub background_shell_hint_command: Option<String>,
    /// Refuses the browsers of others.
    pub browser_policy: Option<MatchedCommand>,
    /// Keeps a Design agent to its drawings.
    pub design_edit: Option<MatchedCommand>,
    /// What the model is told as the session starts, without a turn. A resume, a compaction and a `/clear` tell it again.
    pub session_start_context: Option<String>,
    /// The same through a command of its own, for a Claude in WSL or on a host, whose events print nothing.
    pub session_start_context_command: Option<String>,
}

/// Claude's reply that approves a plan. It has to repeat the input as it came, and names the mode to go on in, because
/// Claude would else go back to the mode before the plan, and a session that started in plan mode had none.
#[must_use]
pub fn claude_plan_approval_spec() -> PlanApprovalHookSpec {
    PlanApprovalHookSpec {
        tool_field: "tool_name".to_owned(),
        tool: PLAN_EXIT_TOOL.to_owned(),
        input_field: "tool_input".to_owned(),
        reply: json!({ "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": {
                "behavior": "allow",
                "updatedInput": PLAN_APPROVAL_TOOL_INPUT,
                "updatedPermissions": [{ "type": "setMode", "mode": PLAN_APPROVAL_MODE, "destination": "session" }],
            },
        } }),
        modes: None,
    }
}

/// How the hint finds a command that was left running, and tells Claude about it.
#[must_use]
pub fn claude_background_shell_hint_spec() -> BackgroundShellHintSpec {
    BackgroundShellHintSpec {
        tool_field: "tool_name".to_owned(),
        tools: texts(&BACKGROUND_SHELL_TOOLS),
        input_field: "tool_input".to_owned(),
        command_field: "command".to_owned(),
        response_field: "tool_response".to_owned(),
        id_fields: texts(&["backgroundTaskId", "shellId", "shell_id"]),
        opt_out_flag: NO_ACTIVITY_HOLD_FLAG.to_owned(),
        reply: json!({ "hookSpecificOutput": {
            "hookEventName": "PostToolUse",
            "additionalContext": BACKGROUND_SHELL_HINT_TEXT,
        } }),
    }
}

#[must_use]
pub fn claude_browser_policy_spec(
    servers: Vec<String>,
    config_path: &str,
) -> BrowserPolicyHookSpec {
    browser_policy_spec(BrowserPolicyInput {
        tool_field: "tool_name".to_owned(),
        tool_prefix: None,
        server_separator: None,
        servers,
        config_path: config_path.to_owned(),
        reply: denial(BROWSER_POLICY_DENY_TEXT),
    })
}

#[must_use]
pub fn claude_design_edit_spec(
    machine: &Machine,
    edit_folders: &[String],
    place: Option<&CliPlace>,
) -> DesignEditHookSpec {
    let input = DesignEditInput {
        edit_folders,
        file_change_tools: &claude_file_change_tools(),
        place,
        temp_directory: &machine.temp_directory,
    };
    design_edit_spec(&*machine.disk, machine.platform, input, denial)
}

/// The reply that adds a text to the conversation as the session starts.
#[must_use]
pub fn claude_session_start_context_reply(text: &str) -> Value {
    json!({ "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": text } })
}

/// The one of a Claude on this computer. A Claude in WSL takes `wsl_hook_event_command` instead.
pub fn claude_event_command<'a>(
    hook: &'a AgentHook,
    events_path: &'a str,
) -> impl Fn(EventType, &[String]) -> Result<String, HookCommandError> + 'a {
    move |event, directives| {
        hook.event_command(CLAUDE_BRIDGE_SHELL, events_path, event.as_str(), directives)
    }
}

/// The start of a tool, with its id and the agent that ran it. A command started in the background and the end of one are
/// events of their own, or the session would look idle while the command still runs.
///
/// PowerShell is left out of that on purpose: its start stays open, and its end reports the shell by name.
fn tool_start_directives() -> Vec<String> {
    let type_when = |rule: TypeWhenRule| fixed(set_type_when(&rule));
    let details = [
        "shell_id",
        "file_path",
        "command",
        "query",
        "pattern",
        "url",
        "description",
    ];
    vec![
        extract_tool("tool_name"),
        fixed(extract_tool_id(&["tool_use_id"], None)),
        fixed(extract_tool_id(&["tool_use_id"], Some("tool_input"))),
        fixed(extract_subagent_id(&["agent_id"])),
        fixed(extract_detail(&details, Some("tool_input"), None)),
        type_when(TypeWhenRule {
            when_tool: Some("Bash".to_owned()),
            nested: Some(("tool_input".to_owned(), "run_in_background".to_owned())),
            field: None,
            equals: "true".to_owned(),
            to: EventType::BackgroundShellStart,
        }),
        // That start has no id yet, so its detail is the command.
        mark_command_detail("Bash", ("tool_input", "command")),
        type_when(TypeWhenRule {
            when_tool: None,
            nested: None,
            field: Some("tool_name".to_owned()),
            equals: "KillBash".to_owned(),
            to: EventType::BackgroundShellEnd,
        }),
        // Older CLIs call the tool `Task`.
        fixed(mark_subagent_launch(&["Agent", CLAUDE_SUBAGENT_SPAWN_TOOL])),
    ]
}

/// The end of a tool. The order counts: the first detail found stays, and the check of its shape comes after.
///
/// A result with a shell's id means the command runs on, whether the agent asked for that or Claude moved a long one to
/// the background. The status in a result says nothing here, because an agent's result has one too.
fn tool_end_directives() -> Vec<String> {
    let shell_ids = ["shellId", "shell_id", "backgroundTaskId", "bash_id"];
    vec![
        extract_tool("tool_name"),
        fixed(extract_tool_id(&["tool_use_id"], None)),
        fixed(extract_tool_id(&["tool_use_id"], Some("tool_response"))),
        fixed(extract_subagent_id(&["agent_id"])),
        fixed(extract_detail(&shell_ids, Some("tool_response"), None)),
        // A Monitor waits in the background as well, at most as long as its own limit.
        fixed(extract_detail(
            &["taskId"],
            Some("tool_response"),
            Some("Monitor"),
        )),
        extract_holder_timeout(
            "timeoutMs",
            "Monitor",
            Some("tool_response"),
            Some("persistent"),
        ),
        // From 2.1.334 on. Nothing else tells where the file is, see `background_task_output.rs`.
        extract_shell_output_path("backgroundOutputPath", Some("tool_response")),
        fixed(extract_tool_urls(&artifact_publish_spec())),
        set_type_when_detail_matches(r"^[\w-]{1,64}$", EventType::BackgroundShellStart),
        // The only sign that a command was stopped. Claude runs no hook for a stop that failed.
        append_background_stop(&BackgroundCallMatch {
            tool_field: "tool_name".to_owned(),
            tools: texts(&["TaskStop"]),
            when: Vec::new(),
            unless: Vec::new(),
            id_sources: vec![BackgroundIdSource::Value {
                path: texts(&["tool_input", "task_id"]),
            }],
        }),
    ]
}

fn failed_tool_directives() -> Vec<String> {
    let interrupted = TypeWhenRule {
        when_tool: None,
        nested: None,
        field: Some("is_interrupt".to_owned()),
        equals: "true".to_owned(),
        to: EventType::Interrupted,
    };
    vec![
        extract_tool("tool_name"),
        fixed(extract_tool_id(&["tool_use_id"], None)),
        fixed(extract_tool_id(&["tool_use_id"], Some("tool_input"))),
        fixed(extract_subagent_id(&["agent_id"])),
        fixed(set_type_when(&interrupted)),
        fixed(extract_detail(&["error"], None, None)),
    ]
}

/// A turn that ended with an error. Claude tries again after some of them, and then the turn goes on.
fn failed_turn_directives() -> Vec<String> {
    let retried = ["overloaded", "server_error", "rate_limit", "api_error"];
    let retried =
        retried.map(|error| set_type_when_detail_contains(error, EventType::TurnRetrying));
    let mut directives = vec![fixed(extract_detail(
        &["error", "error_details"],
        None,
        None,
    ))];
    directives.extend(retried);
    directives
}

fn permission_directives() -> Vec<String> {
    let question = WaitKindWhenRule {
        path: texts(&["tool_name"]),
        equals: CLAUDE_QUESTION_TOOL.to_owned(),
        to: PermissionWaitKind::Question,
    };
    vec![
        set_detail("permission"),
        extract_tool("tool_name"),
        set_wait_kind(PermissionWaitKind::Approval),
        fixed(set_wait_kind_when(&question)),
    ]
}

/// The settings' hooks with the app's own after those that are there.
///
/// # Errors
/// When the shell cannot carry a path in a command.
pub fn build_hooks(
    event_command: &EventCommand<'_>,
    existing_hooks: ClaudeHooks,
    options: &BuildHooksOptions,
) -> Result<ClaudeHooks, HookCommandError> {
    let detail = |fields: &[&str]| fixed(extract_detail(fields, None, None));
    let when_filled = |command: &Option<String>, matcher: &str| {
        let command = command.as_deref().filter(|command| !command.is_empty())?;
        Some(entry(matcher, command))
    };
    let matched = |matched: &Option<MatchedCommand>| {
        let MatchedCommand { matcher, command } = matched.as_ref()?;
        Some(entry(matcher, command))
    };
    // A subagent has a mode of its own, and its stop runs the same hook as the main agent's.
    let plan_mode = fixed(extract_plan_mode(
        "permission_mode",
        &["plan"],
        Some("agent_id"),
    ));
    let prompt = if options.capture_prompt_text {
        vec![detail(&["prompt"]), plan_mode.clone()]
    } else {
        vec![plan_mode.clone()]
    };
    let context = options
        .session_start_context
        .as_deref()
        .filter(|text| !text.is_empty());
    let context = context.map(|text| reply_json(&claude_session_start_context_reply(text)));
    let subagent = || {
        vec![
            detail(&["agent_type", "subagent_type"]),
            fixed(extract_subagent_id(&["agent_id"])),
        ]
    };
    let worktree = || vec![detail(&["name", "path"])];
    let waiting = set_type_when_detail_contains("waiting for your input", EventType::IdleHint);

    use EventType as Event;
    let events: [HookOfEvent; 18] = [
        (
            "PreToolUse",
            Event::ToolStart,
            tool_start_directives(),
            vec![
                matched(&options.browser_policy),
                matched(&options.design_edit),
            ],
        ),
        (
            "PostToolUse",
            Event::ToolEnd,
            tool_end_directives(),
            vec![when_filled(
                &options.background_shell_hint_command,
                &BACKGROUND_SHELL_TOOLS.join("|"),
            )],
        ),
        (
            "PostToolUseFailure",
            Event::ToolEnd,
            failed_tool_directives(),
            vec![],
        ),
        ("UserPromptSubmit", Event::Prompt, prompt, vec![]),
        ("Stop", Event::Idle, vec![plan_mode], vec![]),
        // Claude runs this one instead of `Stop`.
        (
            "StopFailure",
            Event::TurnFailed,
            failed_turn_directives(),
            vec![],
        ),
        (
            "PermissionRequest",
            Event::Idle,
            permission_directives(),
            vec![
                when_filled(&options.plan_approval_command, PLAN_EXIT_TOOL),
                when_filled(
                    &options.plan_tool_approval_command,
                    &claude_plan_tool_approval_matcher(),
                ),
            ],
        ),
        (
            "SessionStart",
            Event::SessionStart,
            context.into_iter().collect(),
            vec![when_filled(&options.session_start_context_command, "")],
        ),
        ("SessionEnd", Event::SessionEnd, vec![], vec![]),
        ("SubagentStart", Event::SubagentStart, subagent(), vec![]),
        ("SubagentStop", Event::SubagentStop, subagent(), vec![]),
        (
            "Notification",
            Event::Notification,
            vec![detail(&["message", "notification"]), waiting],
            vec![],
        ),
        ("PreCompact", Event::Compact, vec![], vec![]),
        (
            "TeammateIdle",
            Event::TeammateIdle,
            vec![detail(&["agent", "teammate", "name"])],
            vec![],
        ),
        (
            "TaskCompleted",
            Event::TaskCompleted,
            vec![detail(&["task", "description", "name"])],
            vec![],
        ),
        ("ConfigChange", Event::ConfigChange, vec![], vec![]),
        ("WorktreeCreate", Event::WorktreeCreate, worktree(), vec![]),
        ("WorktreeRemove", Event::WorktreeRemove, worktree(), vec![]),
    ];

    let mut hooks = existing_hooks;
    for (name, event, directives, more) in events {
        let entries = hooks.entry(name.to_owned()).or_default();
        entries.push(entry("", &event_command(event, &directives)?));
        entries.extend(more.into_iter().flatten());
    }
    Ok(hooks)
}

/// A hook of Claude, what it tells the app, the directives of its command, and the entries after that one.
type HookOfEvent = (&'static str, EventType, Vec<String>, Vec<Option<Value>>);

/// An entry the original fails on. The file then stays as it is.
#[derive(Debug, thiserror::Error)]
#[error("a hook in it is null, or its hooks are no list")]
struct BrokenHookEntry;

/// The commands of an entry.
fn commands_of(entry: &Value) -> Result<Vec<String>, BrokenHookEntry> {
    if entry.is_null() {
        return Err(BrokenHookEntry);
    }
    let hooks = match entry.get("hooks") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(hooks) => hooks.as_array().ok_or(BrokenHookEntry)?,
    };
    if hooks.iter().any(Value::is_null) {
        return Err(BrokenHookEntry);
    }
    let commands = hooks
        .iter()
        .filter_map(|hook| hook.get("command")?.as_str());
    Ok(commands.map(str::to_owned).collect())
}

/// The settings without the app's hooks, or `None` when there is nothing to change.
fn without_our_hooks(
    hook: &AgentHook,
    mut settings: Value,
) -> Result<Option<Value>, BrokenHookEntry> {
    let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return Ok(None);
    };
    let mut changed = false;
    let names: Vec<String> = events.keys().cloned().collect();
    for name in names {
        let Some(entries) = events.get_mut(&name).and_then(Value::as_array_mut) else {
            continue;
        };
        let before = entries.len();
        for entry in entries.iter() {
            commands_of(entry)?;
        }
        *entries = hook.filter_kangentic_hooks(std::mem::take(entries), |entry| {
            commands_of(entry).unwrap_or_default()
        });
        changed |= entries.len() != before;
        if entries.is_empty() {
            events.shift_remove(&name);
        }
    }
    if !changed {
        return Ok(None);
    }
    if events.is_empty()
        && let Some(settings) = settings.as_object_mut()
    {
        settings.shift_remove("hooks");
    }
    Ok(Some(settings))
}

/// Takes the app's hooks out of a folder's `.claude/settings.local.json`. Only versions before the one that started
/// Claude with settings of its own wrote them there.
pub fn remove_hooks(machine: &Machine, hook: &AgentHook, directory: &str) {
    let path = machine.join(&[directory, ".claude", "settings.local.json"]);
    let transform = |settings| {
        without_our_hooks(hook, settings).unwrap_or_else(|error| {
            tracing::error!("[removeHooks] Failed to update {path}: {error}");
            None
        })
    };
    safely_update_settings_file(
        &*machine.disk,
        machine.platform,
        &path,
        transform,
        "removeHooks",
    );
}
