//! `hook-manager.ts`: the hooks this app writes to a folder's `.grok/hooks/kangentic.json`, a file of its own.

use std::io;
use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, EVENTS_PATH_FROM_ENVIRONMENT, HookCommandError, HookShell,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, WslHookPaths, copy_wsl_hook_script_into, prepare_wsl_hook_transport,
    wsl_hook_event_command,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    DirectiveError, PermissionWaitForToolRule, TypeWhenRule, append_permission_wait_for_tool,
    emit_only_when_detail_matches, extract_detail, extract_plan_mode, extract_tool,
    extract_tool_id, set_detail, set_type_when, set_type_when_detail_contains,
    set_type_when_detail_matches, set_wait_kind,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::hooks::{background_launch_directive, background_stop_directives};
use kangentic_shared_domain::agent::{
    BackgroundCallMatch, BackgroundCommandSpec, BackgroundIdSource, BackgroundLaunchMatch,
    PayloadCondition,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{EventType, IdleReason, PermissionWaitKind};
use serde_json::{Value, json};

use super::mcp_config::remove_if_there;
use crate::json::Record;

/// The script in a folder's `.kangentic` for a Grok in a distro or on a host.
pub const GROK_WSL_HOOK_COPY_NAME: &str = "grok-wsl-hook.sh";
const GROK_HOOK_SHELL: HookShell = HookShell::ShOrPowerShell;
const QUESTION_TOOL: &str = "ask_user_question";
const PLAN_EXIT_TOOL: &str = "exit_plan_mode";

/// Why a folder has no hooks.
#[derive(Debug, thiserror::Error)]
pub enum GrokHooksError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Script(#[from] WslHookCopyError),
    #[error(transparent)]
    Directive(#[from] DirectiveError),
    #[error(transparent)]
    Command(#[from] HookCommandError),
}

/// `GROK_BACKGROUND_COMMAND_SPEC`: how a payload tells of a command that went to the background, and of its end.
#[must_use]
pub fn grok_background_command_spec() -> &'static BackgroundCommandSpec {
    static SPEC: LazyLock<BackgroundCommandSpec> = LazyLock::new(|| {
        let path = |parts: [&str; 2]| parts.map(str::to_owned).to_vec();
        let call = |tool: &str, result: &str, id: [&str; 2]| BackgroundCallMatch {
            tool_field: "toolName".to_owned(),
            tools: vec![tool.to_owned()],
            when: vec![PayloadCondition {
                path: path(["toolResult", "type"]),
                equals: result.into(),
            }],
            unless: Vec::new(),
            id_sources: vec![BackgroundIdSource::Value { path: path(id) }],
        };
        BackgroundCommandSpec {
            launch: BackgroundLaunchMatch {
                call: call(
                    "run_terminal_command",
                    "BackgroundTaskStarted",
                    ["toolResult", "task_id"],
                ),
                command_path: path(["toolInput", "command"]),
            },
            stop: Some(call(
                "kill_command_or_subagent",
                "KillTask",
                ["toolInput", "task_id"],
            )),
            hint_reply: None,
        }
    });
    &SPEC
}

/// How a folder's hooks call this app.
#[derive(Debug, Clone)]
pub enum GrokHookCall<'a> {
    /// The app's program on this computer. Every session of the folder shares the hooks, so each finds its events
    /// file through its environment.
    Program(&'a AgentHook),
    /// The script for a Grok elsewhere.
    Script {
        paths: WslHookPaths,
        place: &'a CliPlace,
        platform: Platform,
    },
}

impl GrokHookCall<'_> {
    fn command(&self, event: EventType, directives: &[String]) -> Result<String, HookCommandError> {
        let event = event.as_str();
        match self {
            Self::Program(hook) => hook.event_command(
                GROK_HOOK_SHELL,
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

/// `buildGrokHooks(eventBridge, eventCommand)`
///
/// # Errors
/// When no command can call the app.
pub fn build_grok_hooks(call: &GrokHookCall<'_>) -> Result<Record, GrokHooksError> {
    let spec = grok_background_command_spec();
    let detail = |fields: &[&str]| extract_detail(fields, None, None);
    let tool = || extract_tool("toolName");
    let tool_id = || extract_tool_id(&["toolUseId"], None);
    let waits_for = |tool: &str, wait_kind| {
        append_permission_wait_for_tool(&PermissionWaitForToolRule {
            tool_path: vec!["toolName".to_owned()],
            tool: tool.to_owned(),
            wait_kind,
        })
    };
    let plan_mode = || extract_plan_mode("permissionMode", &["plan"], Some("subagentType"));
    let tool_fields = [
        "command",
        "target_file",
        "file_path",
        "path",
        "query",
        "pattern",
        "url",
        "description",
    ];
    let mut tool_end = vec![tool(), tool_id()?, background_launch_directive(spec)];
    tool_end.extend(background_stop_directives(spec));
    let idle_hint = set_type_when(&TypeWhenRule {
        when_tool: None,
        nested: None,
        field: Some("notificationType".to_owned()),
        equals: "idle_prompt".to_owned(),
        to: EventType::IdleHint,
    })?;
    let hooks: [(&str, EventType, Vec<String>); 15] = [
        (
            "PreToolUse",
            EventType::ToolStart,
            vec![
                tool(),
                tool_id()?,
                extract_detail(&tool_fields, Some("toolInput"), None)?,
                waits_for(QUESTION_TOOL, PermissionWaitKind::Question)?,
                waits_for(PLAN_EXIT_TOOL, PermissionWaitKind::Approval)?,
            ],
        ),
        ("PostToolUse", EventType::ToolEnd, tool_end),
        (
            "PostToolUseFailure",
            EventType::ToolEnd,
            vec![tool(), tool_id()?, detail(&["error", "errorDetails"])?],
        ),
        ("UserPromptSubmit", EventType::Prompt, vec![plan_mode()?]),
        (
            "Stop",
            EventType::Idle,
            vec![detail(&["reason"])?, plan_mode()?],
        ),
        (
            "StopFailure",
            EventType::TurnFailed,
            vec![
                detail(&["error", "errorDetails"])?,
                set_type_when_detail_contains("rate_limit", EventType::TurnRetrying),
                set_type_when_detail_contains("server_error", EventType::TurnRetrying),
            ],
        ),
        (
            "StopCancelled",
            EventType::Interrupted,
            vec![
                detail(&["subagentType"])?,
                // Any detail is that of a subagent, whose end is not the turn's.
                set_type_when_detail_matches(".", EventType::Notification),
                detail(&["reason", "cancelTrigger"])?,
            ],
        ),
        ("SessionStart", EventType::SessionStart, Vec::new()),
        ("SessionEnd", EventType::SessionEnd, Vec::new()),
        (
            "SubagentStart",
            EventType::SubagentStart,
            vec![detail(&["subagentType", "agentType"])?],
        ),
        (
            "SubagentStop",
            EventType::SubagentStop,
            vec![detail(&["subagentType", "agentType"])?],
        ),
        (
            "PermissionDenied",
            EventType::Notification,
            vec![detail(&["toolName", "message"])?],
        ),
        (
            "Notification",
            EventType::Idle,
            vec![
                detail(&["notificationType"])?,
                emit_only_when_detail_matches("^permission_prompt$"),
                set_detail(IdleReason::Permission.as_str()),
                set_wait_kind(PermissionWaitKind::Approval),
            ],
        ),
        (
            "Notification",
            EventType::Notification,
            vec![detail(&["message", "notification", "text"])?, idle_hint],
        ),
        ("PreCompact", EventType::Compact, Vec::new()),
    ];

    let mut built = Record::new();
    for (name, event, directives) in hooks {
        let command = call.command(event, &directives)?;
        let entry = json!({ "hooks": [{ "type": "command", "command": command }] });
        let entries = built.entry(name).or_insert_with(|| json!([]));
        if let Value::Array(entries) = entries {
            entries.push(entry);
        }
    }
    Ok(built)
}

/// `hooksFilePath(directory)`
fn hooks_path(platform: Platform, directory: &str) -> String {
    platform.join(&[directory, ".grok", "hooks", "kangentic.json"])
}

/// `writeHooksFile(directory, wsl)`. `elsewhere` is the place of a Grok that is not on this computer, and the folder
/// of its session. A failure is only logged, and Grok then starts without the hooks.
pub fn write_grok_hooks_file(
    files: &dyn Files,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
    elsewhere: Option<(&CliPlace, &str)>,
) {
    let path = hooks_path(platform, directory);
    let write = || -> Result<(), GrokHooksError> {
        let call = match elsewhere {
            None => GrokHookCall::Program(hook),
            Some((place, session_directory)) => {
                let session = prepare_wsl_hook_transport(files, session_directory, platform)?;
                // Every session of the folder shares the commands, and one session's own script goes with its task.
                let script =
                    copy_wsl_hook_script_into(files, directory, GROK_WSL_HOOK_COPY_NAME, platform)?;
                GrokHookCall::Script {
                    paths: WslHookPaths { script, ..session },
                    place,
                    platform,
                }
            }
        };
        let contents = js::stringify_pretty(&json!({ "hooks": build_grok_hooks(&call)? }));
        files.create_directories(&platform.dirname(&path))?;
        Ok(files.write(&path, contents.as_bytes())?)
    };
    if let Err(error) = write() {
        tracing::error!("[grok] Failed to write hooks file: {path} {error}");
    }
}

/// `removeHooksFile(directory)`: with the folders the file was in, unless something else is in them.
pub fn remove_grok_hooks_file(files: &dyn Files, platform: Platform, directory: &str) {
    let path = hooks_path(platform, directory);
    if let Err(error) = remove_if_there(files, &path) {
        tracing::error!("[grok] Failed to remove hooks file: {path} {error}");
        return;
    }
    let hooks_folder = platform.dirname(&path);
    // Each fails while something else is in the folder, and then the folder has to stay.
    let _ = files.remove_directory(&hooks_folder);
    let _ = files.remove_directory(&platform.dirname(&hooks_folder));
}
