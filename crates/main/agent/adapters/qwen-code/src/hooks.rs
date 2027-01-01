//! `hook-manager.ts`: the hooks this app adds to a folder's `.qwen/settings.json`, beside the user's own.
//!
//! Qwen takes no settings on its command line, so every session of a folder shares that file.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::background_shell_hint_hook::BACKGROUND_SHELL_HINT_TEXT;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, HookCommandError, HookShell, safely_update_settings_file,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookPaths, wsl_hook_event_command,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    DirectiveError, ToolWhenRule, TypeWhenRule, WaitKindWhenRule, extract_detail,
    extract_plan_mode, extract_subagent_id, extract_tool, extract_tool_id, mark_subagent_launch,
    set_detail, set_tool_when, set_type_when, set_wait_kind, set_wait_kind_when,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::hooks::{
    background_launch_directive, background_stop_directives, nested_background_shell_hint_entries,
};
use kangentic_shared_domain::agent::{
    BackgroundCallMatch, BackgroundCommandSpec, BackgroundIdSource, BackgroundLaunchMatch,
    PayloadCondition,
};
use kangentic_shared_types::{AgentTool, EventType, IdleReason, PermissionWaitKind};
use serde_json::{Map, Value, json};

use crate::js;

/// Qwen picks an option for the user with this tool, so waiting on it is a question and no approval.
const QUESTION_TOOL: &str = "ask_user_question";
const PLAN_EXIT_TOOL: &str = "exit_plan_mode";
/// The tool that starts a subagent.
pub const SUBAGENT_TOOL: &str = "agent";
/// [`SUBAGENT_TOOL`] and its old name.
pub const SUBAGENT_LAUNCH_TOOLS: [&str; 2] = [SUBAGENT_TOOL, "task"];
/// Keys beside the events that set the hooks up.
const HOOK_CONFIG_KEYS: [&str; 3] = ["enabled", "disabled", "notifications"];
/// On Windows Qwen gives a hook to cmd with every quote escaped, and to Git Bash where it was started from one.
/// Only bare words go through both.
pub(super) const HOOK_SHELL: HookShell = HookShell::BareTokens;

/// Why the hooks of a folder cannot be merged with the app's.
#[derive(Debug, thiserror::Error)]
pub enum HooksError {
    /// The original throws a `TypeError` here, which stops the launch.
    #[error("a hook in .qwen/settings.json is not in Qwen's shape")]
    Malformed,
    #[error(transparent)]
    Directive(#[from] DirectiveError),
    #[error(transparent)]
    Command(#[from] HookCommandError),
}

/// `QWEN_BACKGROUND_COMMAND_SPEC`: how a payload tells of a command that went to the background, or was stopped.
#[must_use]
pub fn background_command_spec() -> &'static BackgroundCommandSpec {
    static SPEC: LazyLock<BackgroundCommandSpec> = LazyLock::new(|| {
        let path = |parts: [&str; 2]| parts.map(str::to_owned).to_vec();
        let call = |tool: &str, when, id_source| BackgroundCallMatch {
            tool_field: "tool_name".to_owned(),
            tools: vec![tool.to_owned()],
            when,
            unless: Vec::new(),
            id_sources: vec![id_source],
        };
        let in_background = PayloadCondition {
            path: path(["tool_input", "is_background"]),
            equals: true.into(),
        };
        // The id has a line of its own. Without the newline the line with the pid would read as one.
        let launched = BackgroundIdSource::Text {
            path: path(["tool_response", "llmContent"]),
            before: "\nid: ".to_owned(),
            after: None,
            at_start: None,
        };
        let stopped = BackgroundIdSource::Value {
            path: path(["tool_input", "task_id"]),
        };
        BackgroundCommandSpec {
            launch: BackgroundLaunchMatch {
                call: call("run_shell_command", vec![in_background], launched),
                command_path: path(["tool_input", "command"]),
            },
            stop: Some(call("task_stop", Vec::new(), stopped)),
            hint_reply: Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PostToolUse",
                    "additionalContext": BACKGROUND_SHELL_HINT_TEXT,
                },
            })),
        }
    });
    &SPEC
}

/// How a folder's hooks call this app.
#[derive(Debug, Clone)]
pub enum HookCall<'a> {
    /// The app's program on this computer, with where it reports to.
    Program {
        hook: AgentHook,
        events_path: String,
    },
    /// The script for a Qwen elsewhere.
    Script {
        paths: WslHookPaths,
        place: &'a CliPlace,
        platform: Platform,
    },
}

impl HookCall<'_> {
    fn command(&self, event: EventType, directives: &[String]) -> Result<String, HookCommandError> {
        match self {
            Self::Program { hook, events_path } => {
                hook.event_command(HOOK_SHELL, events_path, event.as_str(), directives)
            }
            Self::Script {
                paths,
                place,
                platform,
            } => Ok(wsl_hook_event_command(
                paths,
                place,
                event.as_str(),
                directives,
                *platform,
            )),
        }
    }
}

/// `filterOurHooks(entries)`
fn filter_our_hooks(hook: &AgentHook, entries: &[Value]) -> Result<Vec<Value>, HooksError> {
    let mut kept = Vec::new();
    for entry in entries {
        let commands = match entry.get("hooks") {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(commands)) => commands,
            Some(_) => return Err(HooksError::Malformed),
        };
        let mut commands = commands
            .iter()
            .filter_map(|hook| hook.get("command")?.as_str());
        if !commands.any(|command| hook.is_kangentic_hook_command(command)) {
            kept.push(entry.clone());
        }
    }
    Ok(kept)
}

/// The entries of an event. `None` for a key that sets the hooks up, and for what is no list.
fn entries_of<'a>(key: &str, value: &'a Value) -> Option<&'a Vec<Value>> {
    value
        .as_array()
        .filter(|_| !HOOK_CONFIG_KEYS.contains(&key))
}

/// `userHooksOnly(existingHooks)`: our hooks are looked for under every key, because versions before 0.74.0 used
/// other names of events.
fn user_hooks_only(
    hook: &AgentHook,
    existing_hooks: &Value,
) -> Result<Map<String, Value>, HooksError> {
    let mut user_hooks = Map::new();
    for (key, value) in js::entries_of(existing_hooks) {
        let Some(entries) = entries_of(&key, &value) else {
            user_hooks.insert(key, value);
            continue;
        };
        let kept = filter_our_hooks(hook, entries)?;
        if !kept.is_empty() || entries.is_empty() {
            user_hooks.insert(key, Value::Array(kept));
        }
    }
    Ok(user_hooks)
}

/// `buildHooks(eventBridge, eventsPath, existingHooks, options)`: the user's hooks, with the app's after them.
///
/// `ours` is the app's own program, by which its earlier hooks are known.
///
/// # Errors
/// When an entry of the user's is not in Qwen's shape, or no command can call the app.
pub fn build_hooks(
    ours: &AgentHook,
    call: &HookCall<'_>,
    existing_hooks: &Value,
    hint_command: Option<&str>,
    capture_prompt_text: bool,
) -> Result<Map<String, Value>, HooksError> {
    let user_hooks = user_hooks_only(ours, existing_hooks)?;
    let spec = background_command_spec();
    let plan_mode = extract_plan_mode("permission_mode", &["plan"], Some("agent_id"))?;
    let subagent_id = extract_subagent_id(&["agent_id"])?;
    let tool = || extract_tool("tool_name");
    let tool_call = [
        tool(),
        extract_tool_id(&["tool_use_id"], None)?,
        subagent_id.clone(),
    ];
    let approved_plan_exit = set_tool_when(&ToolWhenRule {
        when_tool: PLAN_EXIT_TOOL.to_owned(),
        tool_field: None,
        nested: ("tool_response".to_owned(), "llmContent".to_owned()),
        starts_with: "User approved.".to_owned(),
        to: AgentTool::ExitPlanMode,
    });
    let interrupted = set_type_when(&TypeWhenRule {
        when_tool: None,
        nested: None,
        field: Some("is_interrupt".to_owned()),
        equals: "true".to_owned(),
        to: EventType::Interrupted,
    })?;
    let question = set_wait_kind_when(&WaitKindWhenRule {
        path: vec!["tool_name".to_owned()],
        equals: QUESTION_TOOL.to_owned(),
        to: PermissionWaitKind::Question,
    })?;
    let detail = |fields: &[&str]| extract_detail(fields, None, None);
    let tool_details = [
        "file_path",
        "command",
        "query",
        "pattern",
        "url",
        "description",
    ];
    let subagent = [detail(&["agent_type"])?, subagent_id];
    let with_call = |more: Vec<String>| [&tool_call[..], &more].concat();

    let mut prompt = vec![plan_mode.clone()];
    if capture_prompt_text {
        prompt.insert(0, detail(&["submitted_prompt", "prompt"])?);
    }
    let mut tool_end = vec![approved_plan_exit, background_launch_directive(spec)];
    tool_end.extend(background_stop_directives(spec));
    let events = [
        (
            "PreToolUse",
            EventType::ToolStart,
            with_call(vec![
                extract_detail(&tool_details, Some("tool_input"), None)?,
                mark_subagent_launch(&SUBAGENT_LAUNCH_TOOLS)?,
            ]),
        ),
        ("PostToolUse", EventType::ToolEnd, with_call(tool_end)),
        (
            "PostToolUseFailure",
            EventType::ToolEnd,
            with_call(vec![interrupted, detail(&["error"])?]),
        ),
        ("UserPromptSubmit", EventType::Prompt, prompt),
        ("Stop", EventType::Idle, vec![plan_mode]),
        (
            "StopFailure",
            EventType::TurnFailed,
            vec![detail(&["error", "error_details"])?],
        ),
        (
            "PermissionRequest",
            EventType::Idle,
            vec![
                set_detail(IdleReason::Permission.as_str()),
                tool(),
                set_wait_kind(PermissionWaitKind::Approval),
                question,
            ],
        ),
        ("SubagentStart", EventType::SubagentStart, subagent.to_vec()),
        ("SubagentStop", EventType::SubagentStop, subagent.to_vec()),
        (
            "Notification",
            EventType::Notification,
            vec![detail(&["message", "notification"])?],
        ),
        ("PreCompact", EventType::Compact, Vec::new()),
        ("SessionStart", EventType::SessionStart, Vec::new()),
        ("SessionEnd", EventType::SessionEnd, Vec::new()),
    ];

    let mut hooks = user_hooks;
    for (name, event, directives) in events {
        // A value that is no list is the user's mistake, and Qwen takes none of it.
        let entries = hooks.get(name).and_then(Value::as_array);
        let mut entries = entries.cloned().unwrap_or_default();
        entries.push(json!({
            "matcher": "*",
            "hooks": [{
                "name": format!("kangentic-{}", event.as_str()),
                "type": "command",
                "command": call.command(event, &directives)?,
            }],
        }));
        if name == "PostToolUse" {
            let hints = nested_background_shell_hint_entries(spec, hint_command);
            entries.extend(hints.iter().map(|entry| json!(entry)));
        }
        hooks.insert(name.to_owned(), Value::Array(entries));
    }
    Ok(hooks)
}

/// `stripKangenticEntries(settings)`: takes our hooks and our server out. `true` when something of ours was there.
///
/// # Errors
/// When a hook is not in Qwen's shape.
pub fn strip_kangentic_entries(
    hook: &AgentHook,
    settings: &mut Map<String, Value>,
) -> Result<bool, HooksError> {
    let mut changed = false;
    let is_empty = match settings.get_mut("hooks") {
        Some(Value::Object(hooks)) => {
            let keys: Vec<String> = hooks.keys().cloned().collect();
            for key in keys {
                let Some(entries) = hooks.get(&key).and_then(|value| entries_of(&key, value))
                else {
                    continue;
                };
                let kept = filter_our_hooks(hook, entries)?;
                changed |= kept.len() != entries.len();
                if kept.is_empty() {
                    hooks.shift_remove(&key);
                } else {
                    hooks.insert(key, Value::Array(kept));
                }
            }
            hooks.is_empty()
        }
        Some(Value::Array(hooks)) => hooks.is_empty(),
        _ => false,
    };
    if is_empty {
        settings.shift_remove("hooks");
    }
    if let Some(Value::Object(servers)) = settings.get_mut("mcpServers")
        && servers.shift_remove("kangentic").is_some()
    {
        changed = true;
        if servers.is_empty() {
            settings.shift_remove("mcpServers");
        }
    }
    Ok(changed)
}

/// `qwenSettingsPath(directory)`
#[must_use]
pub fn settings_path(platform: Platform, directory: &str) -> String {
    platform.join(&[directory, ".qwen", "settings.json"])
}

/// `removeHooks(directory)`: takes the app's hooks and its server out of a folder's settings.
pub fn remove_hooks(files: &dyn Files, platform: Platform, hook: &AgentHook, directory: &str) {
    let without_ours = |parsed: Value| {
        let Value::Object(mut settings) = parsed else {
            return None;
        };
        match strip_kangentic_entries(hook, &mut settings) {
            Ok(changed) => changed.then_some(Value::Object(settings)),
            Err(error) => {
                tracing::error!("[qwen] Could not take our hooks out: {error}");
                None
            }
        }
    };
    let path = settings_path(platform, directory);
    safely_update_settings_file(files, platform, &path, without_ours, "removeHooks");
}
