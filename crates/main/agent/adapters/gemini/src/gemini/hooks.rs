//! `hook-manager.ts`: the hooks this app adds to a folder's `.gemini/settings.json`, beside the user's own.
//!
//! Gemini takes no settings on its command line, so every session of a folder shares that file.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::background_shell_hint_hook::BACKGROUND_SHELL_HINT_TEXT;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, EVENTS_PATH_FROM_ENVIRONMENT, HookCommandError, HookShell,
    safely_update_settings_file,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookPaths, wsl_hook_event_command,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    DirectiveError, ToolWhenRule, WaitKindWhenRule, emit_only_when_detail_matches, extract_detail,
    extract_tool, set_detail, set_tool_when, set_wait_kind, set_wait_kind_when,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::hooks::{
    background_launch_directive, nested_background_shell_hint_entries,
};
use kangentic_shared_domain::agent::{
    BackgroundCallMatch, BackgroundCommandSpec, BackgroundIdSource, BackgroundLaunchMatch,
};
use kangentic_shared_types::{AgentTool, EventType, IdleReason, PermissionWaitKind};
use serde_json::{Value, json};

use crate::json::{Record, members_of};

const PLAN_EXIT_TOOL: &str = "exit_plan_mode";
/// The notification in which Gemini asks for an approval, or asks the user a question.
const TOOL_PERMISSION_NOTIFICATION: &str = "ToolPermission";
const QUESTION_DETAILS_TYPE: &str = "ask_user";
/// `GEMINI_HOOK_SHELL`
pub const GEMINI_HOOK_SHELL: HookShell = HookShell::ShOrPowerShell;

/// Why the hooks of a folder cannot be merged with the app's.
#[derive(Debug, thiserror::Error)]
pub enum GeminiHooksError {
    /// The original throws a `TypeError` here, which stops the launch.
    #[error("a hook in .gemini/settings.json is not in Gemini's shape")]
    Malformed,
    #[error(transparent)]
    Directive(#[from] DirectiveError),
    #[error(transparent)]
    Command(#[from] HookCommandError),
}

/// `GEMINI_BACKGROUND_COMMAND_SPEC`: how a payload tells of a command that went to the background.
#[must_use]
pub fn gemini_background_command_spec() -> &'static BackgroundCommandSpec {
    static SPEC: LazyLock<BackgroundCommandSpec> = LazyLock::new(|| {
        let path = |parts: [&str; 2]| parts.map(str::to_owned).to_vec();
        let launched = |before: &str| BackgroundIdSource::Text {
            path: path(["tool_response", "llmContent"]),
            before: before.to_owned(),
            after: Some(")".to_owned()),
            at_start: Some(true),
        };
        BackgroundCommandSpec {
            launch: BackgroundLaunchMatch {
                call: BackgroundCallMatch {
                    tool_field: "tool_name".to_owned(),
                    tools: vec!["run_shell_command".to_owned()],
                    when: Vec::new(),
                    unless: Vec::new(),
                    id_sources: vec![
                        launched("<untrusted_context>\nCommand moved to background (PID: "),
                        launched("Command moved to background (PID: "),
                    ],
                },
                command_path: path(["tool_input", "command"]),
            },
            stop: None,
            hint_reply: Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "AfterTool",
                    "additionalContext": BACKGROUND_SHELL_HINT_TEXT,
                },
            })),
        }
    });
    &SPEC
}

/// An event of the app, and the directives that say what of the payload it carries.
type HookedEvent = (EventType, Vec<String>);

/// How a folder's hooks call this app.
#[derive(Debug, Clone)]
pub enum GeminiHookCall<'a> {
    /// The app's program on this computer. Every session of the folder shares the hooks, so each finds its events
    /// file through its environment.
    Program(&'a AgentHook),
    /// The script for a Gemini elsewhere.
    Script {
        paths: WslHookPaths,
        place: &'a CliPlace,
        platform: Platform,
    },
}

impl GeminiHookCall<'_> {
    fn command(&self, event: EventType, directives: &[String]) -> Result<String, HookCommandError> {
        let event = event.as_str();
        match self {
            Self::Program(hook) => hook.event_command(
                GEMINI_HOOK_SHELL,
                EVENTS_PATH_FROM_ENVIRONMENT,
                event,
                directives,
            ),
            Self::Script {
                paths,
                place,
                platform,
            } => Ok(wsl_hook_event_command(
                paths, place, event, directives, *platform,
            )),
        }
    }
}

/// `filterOurHooks(entries)`
fn filter_our_hooks(hook: &AgentHook, entries: &[Value]) -> Result<Vec<Value>, GeminiHooksError> {
    let is_ours = |entry: &Value| {
        let commands = match entry.get("hooks") {
            _ if entry.is_null() => return Err(GeminiHooksError::Malformed),
            None | Some(Value::Null) => return Ok(false),
            Some(Value::Array(commands)) if !commands.contains(&Value::Null) => commands,
            Some(_) => return Err(GeminiHooksError::Malformed),
        };
        let mut commands = commands
            .iter()
            .filter_map(|hook| hook.get("command")?.as_str());
        Ok(commands.any(|command| hook.is_kangentic_hook_command(command)))
    };
    let mut kept = Vec::new();
    for entry in entries {
        if !is_ours(entry)? {
            kept.push(entry.clone());
        }
    }
    Ok(kept)
}

/// `buildHooks(eventBridge, eventsPath, existingHooks, options)`: the user's hooks, with the app's after them.
///
/// `ours` is the app's own program, by which its earlier hooks are known.
///
/// # Errors
/// When an entry of the user's is not in Gemini's shape, or no command can call the app.
pub fn build_gemini_hooks(
    ours: &AgentHook,
    call: &GeminiHookCall<'_>,
    existing_hooks: &Value,
    hint_command: Option<&str>,
) -> Result<Record, GeminiHooksError> {
    let spec = gemini_background_command_spec();
    let tool = || extract_tool("tool_name");
    let approved_plan_exit = set_tool_when(&ToolWhenRule {
        when_tool: PLAN_EXIT_TOOL.to_owned(),
        tool_field: None,
        nested: ("tool_response".to_owned(), "llmContent".to_owned()),
        starts_with: "Plan approved.".to_owned(),
        to: AgentTool::ExitPlanMode,
    });
    let model = || extract_detail(&["model"], Some("llm_request"), None);
    let tool_detail = extract_detail(&["file_path", "command", "query"], Some("tool_input"), None)?;
    let waits_for_user = vec![
        extract_detail(&["notification_type"], None, None)?,
        emit_only_when_detail_matches(&format!("^{TOOL_PERMISSION_NOTIFICATION}$")),
        set_detail(IdleReason::Permission.as_str()),
        set_wait_kind(PermissionWaitKind::Approval),
        set_wait_kind_when(&WaitKindWhenRule {
            path: ["details", "type"].map(str::to_owned).into(),
            equals: QUESTION_DETAILS_TYPE.to_owned(),
            to: PermissionWaitKind::Question,
        })?,
    ];
    let message = extract_detail(&["message", "notification"], None, None)?;
    let tool_end = vec![
        tool(),
        approved_plan_exit,
        background_launch_directive(spec),
    ];
    let events: [(&str, Vec<HookedEvent>); 11] = [
        (
            "BeforeTool",
            vec![(EventType::ToolStart, vec![tool(), tool_detail])],
        ),
        ("AfterTool", vec![(EventType::ToolEnd, tool_end)]),
        ("SessionStart", vec![(EventType::SessionStart, Vec::new())]),
        ("SessionEnd", vec![(EventType::SessionEnd, Vec::new())]),
        ("AfterAgent", vec![(EventType::Idle, Vec::new())]),
        ("BeforeAgent", vec![(EventType::Prompt, Vec::new())]),
        (
            "Notification",
            vec![
                (EventType::Notification, vec![message]),
                (EventType::Idle, waits_for_user),
            ],
        ),
        ("PreCompress", vec![(EventType::Compact, Vec::new())]),
        ("BeforeModel", vec![(EventType::ModelStart, vec![model()?])]),
        ("AfterModel", vec![(EventType::ModelEnd, vec![model()?])]),
        (
            "BeforeToolSelection",
            vec![(EventType::ToolSelectionStart, Vec::new())],
        ),
    ];

    let mut hooks: Record = members_of(existing_hooks).into_iter().collect();
    for (name, calls) in events {
        let mut entries = match hooks.get(name) {
            None | Some(Value::Null | Value::Bool(false)) => Vec::new(),
            Some(Value::Array(entries)) => filter_our_hooks(ours, entries)?,
            Some(Value::String(text)) if text.is_empty() => Vec::new(),
            Some(Value::Number(number)) if number.as_f64() == Some(0.0) => Vec::new(),
            Some(_) => return Err(GeminiHooksError::Malformed),
        };
        for (event, directives) in calls {
            entries.push(json!({
                "matcher": "*",
                "hooks": [{
                    "name": format!("kangentic-{}", event.as_str()),
                    "type": "command",
                    "command": call.command(event, &directives)?,
                }],
            }));
        }
        if name == "AfterTool" {
            let hints = nested_background_shell_hint_entries(spec, hint_command);
            entries.extend(hints.iter().map(|entry| json!(entry)));
        }
        hooks.insert(name.to_owned(), Value::Array(entries));
    }
    Ok(hooks)
}

/// `stripKangenticEntries(settings)`: takes our hooks and our server out. `true` when something of ours was there.
/// An event with no hook left goes too, whoever emptied it.
///
/// # Errors
/// When a hook is not in Gemini's shape. The settings are then half done.
pub fn strip_kangentic_entries(
    hook: &AgentHook,
    settings: &mut Record,
) -> Result<bool, GeminiHooksError> {
    let mut changed = false;
    // Whether the hooks of an event are gone now.
    let mut strip = |entries: &mut Value| -> Result<bool, GeminiHooksError> {
        let Value::Array(entries) = entries else {
            return Ok(false);
        };
        let kept = filter_our_hooks(hook, entries)?;
        changed |= kept.len() != entries.len();
        *entries = kept;
        Ok(entries.is_empty())
    };
    let is_empty = match settings.get_mut("hooks") {
        Some(Value::Object(hooks)) => {
            let events: Vec<String> = hooks.keys().cloned().collect();
            for event in events {
                if hooks.get_mut(&event).map_or(Ok(false), &mut strip)? {
                    hooks.shift_remove(&event);
                }
            }
            hooks.is_empty()
        }
        Some(Value::Array(hooks)) => {
            let mut is_empty = true;
            for entries in hooks {
                if strip(entries)? {
                    // The original leaves a hole in the list, which is written as `null`.
                    *entries = Value::Null;
                } else {
                    is_empty = false;
                }
            }
            is_empty
        }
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

/// `geminiSettingsPath(directory)`
pub(super) fn settings_path(platform: Platform, directory: &str) -> String {
    platform.join(&[directory, ".gemini", "settings.json"])
}

/// `removeHooks(directory)`: takes the app's hooks and its server out of a folder's settings.
pub fn remove_gemini_hooks(
    files: &dyn Files,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
) {
    let path = settings_path(platform, directory);
    let without_ours = |parsed: Value| {
        let Value::Object(mut settings) = parsed else {
            return None;
        };
        match strip_kangentic_entries(hook, &mut settings) {
            Ok(changed) => changed.then_some(Value::Object(settings)),
            Err(error) => {
                tracing::error!("[removeHooks] Failed to update {path}: {error}");
                None
            }
        }
    };
    safely_update_settings_file(files, platform, &path, without_ours, "removeHooks");
}
