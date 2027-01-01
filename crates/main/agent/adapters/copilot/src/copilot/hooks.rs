//! The config folder of one launch: the user's own settings, with the app's hooks and status line.
//!
//! The commands start the app's hook program, where the original's start a script with node.

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::background_shell_hint_hook::BACKGROUND_SHELL_HINT_TEXT;
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookScript, HookShell};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookPaths, wsl_hook_event_command, wsl_status_line_command,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    DirectiveError, ToolWhenRule, WaitKindWhenRule, emit_only_when_detail_matches, extract_detail,
    extract_subagent_id, extract_tool, set_detail, set_tool_when, set_wait_kind,
    set_wait_kind_when,
};
use kangentic_agent_common::files::is_not_found;
use kangentic_agent_common::shared::paths::to_forward_slash;
use kangentic_agent_launch::hooks::{
    background_launch_directive, background_stop_directives, background_tool_matcher,
};
use kangentic_shared_domain::agent::{
    BackgroundCallMatch, BackgroundCommandSpec, BackgroundIdSource, BackgroundLaunchMatch,
    PayloadCondition,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentTool, EventType, IdleReason, PermissionWaitKind};
use serde::Serialize;
use serde_json::{Value, json};

use super::command_builder::CopilotCommandError;
use super::home::copilot_home_directory;
use crate::Machine;
use crate::json::{Record, parse_record, text};
use crate::text::{filled, lines};

/// Copilot runs its hooks in PowerShell on Windows.
pub const COPILOT_HOOK_SHELL: HookShell = HookShell::ShOrPowerShell;
/// And the command of its status line in cmd.
const STATUS_LINE_SHELL: HookShell = HookShell::Cmd;
const HOOKS_FOLDER: &str = "hooks";
const HOOKS_FILE: &str = "kangentic.json";
const HOOK_TIMEOUT_SECONDS: u32 = 10;
const PLAN_EXIT_TOOL: &str = "exit_plan_mode";
const QUESTION_NOTIFICATION: &str = "elicitation_dialog";
const APPROVAL_NOTIFICATION: &str = "permission_prompt";

/// `COPILOT_BACKGROUND_COMMAND_SPEC`: which calls start and stop a command in the background.
#[must_use]
pub fn copilot_background_command_spec() -> BackgroundCommandSpec {
    let path = |keys: [&str; 2]| keys.map(str::to_owned).to_vec();
    let result = || path(["toolResult", "textResultForLlm"]);
    let shell_id = |before: &str, after: &str| BackgroundIdSource::Text {
        path: result(),
        before: before.to_owned(),
        after: Some(after.to_owned()),
        at_start: None,
    };
    let call = |tools: [&str; 2]| BackgroundCallMatch {
        tool_field: "toolName".to_owned(),
        tools: tools.map(str::to_owned).to_vec(),
        when: Vec::new(),
        unless: Vec::new(),
        id_sources: Vec::new(),
    };
    BackgroundCommandSpec {
        launch: BackgroundLaunchMatch {
            call: BackgroundCallMatch {
                unless: vec![PayloadCondition {
                    path: path(["toolArgs", "detach"]),
                    equals: Value::Bool(true),
                }],
                id_sources: vec![
                    shell_id("<command started in background with shellId: ", ">"),
                    shell_id("<command with shellId: ", " is still running"),
                ],
                ..call(["powershell", "bash"])
            },
            command_path: path(["toolArgs", "command"]),
        },
        stop: Some(BackgroundCallMatch {
            when: vec![PayloadCondition {
                path: path(["toolResult", "resultType"]),
                equals: Value::String("success".to_owned()),
            }],
            id_sources: vec![BackgroundIdSource::Value {
                path: path(["toolArgs", "shellId"]),
            }],
            ..call(["stop_powershell", "stop_bash"])
        }),
        hint_reply: Some(json!({ "additionalContext": BACKGROUND_SHELL_HINT_TEXT })),
    }
}

/// A hook of Copilot's, and what the app makes of it.
#[derive(Debug, Clone)]
pub struct CopilotHookEvent {
    pub event: &'static str,
    pub event_type: EventType,
    pub directives: Vec<String>,
}

/// `COPILOT_HOOK_EVENTS`
///
/// # Errors
/// When a directive cannot be written, which depends on nothing but the names in here.
pub fn copilot_hook_events() -> Result<Vec<CopilotHookEvent>, DirectiveError> {
    let spec = copilot_background_command_spec();
    let tool = || extract_tool("toolName");
    let subagent = extract_subagent_id(&["agentId"])?;
    let subagent_name = extract_detail(&["agentName"], None, None)?;
    let detail = |field: &str| extract_detail(&[field], None, None);
    // Copilot answers for a plan the user refused as well.
    let approved_plan = set_tool_when(&ToolWhenRule {
        when_tool: PLAN_EXIT_TOOL.to_owned(),
        tool_field: Some("toolName".to_owned()),
        nested: ("toolResult".to_owned(), "textResultForLlm".to_owned()),
        starts_with: "Plan approved".to_owned(),
        to: AgentTool::ExitPlanMode,
    });
    let mut tool_end = vec![
        tool(),
        subagent.clone(),
        approved_plan,
        background_launch_directive(&spec),
    ];
    tool_end.extend(background_stop_directives(&spec));
    let asks = vec![
        detail("notification_type")?,
        emit_only_when_detail_matches(&format!(
            "^({QUESTION_NOTIFICATION}|{APPROVAL_NOTIFICATION})$"
        )),
        set_detail(IdleReason::Permission.as_str()),
        set_wait_kind(PermissionWaitKind::Approval),
        set_wait_kind_when(&WaitKindWhenRule {
            path: vec!["notification_type".to_owned()],
            equals: QUESTION_NOTIFICATION.to_owned(),
            to: PermissionWaitKind::Question,
        })?,
    ];
    let events = [
        (
            "preToolUse",
            EventType::ToolStart,
            vec![tool(), subagent.clone()],
        ),
        ("postToolUse", EventType::ToolEnd, tool_end),
        (
            "postToolUseFailure",
            EventType::ToolEnd,
            vec![tool(), subagent.clone()],
        ),
        ("userPromptSubmitted", EventType::Prompt, Vec::new()),
        (
            "sessionStart",
            EventType::SessionStart,
            vec![detail("source")?],
        ),
        ("sessionEnd", EventType::SessionEnd, vec![detail("reason")?]),
        (
            "subagentStart",
            EventType::SubagentStart,
            vec![subagent_name.clone()],
        ),
        (
            "subagentStop",
            EventType::SubagentStop,
            vec![subagent_name, subagent],
        ),
        ("agentStop", EventType::Idle, vec![detail("stopReason")?]),
        ("preCompact", EventType::Compact, Vec::new()),
        ("notification", EventType::Idle, asks),
    ];
    let events = events.map(|(event, event_type, directives)| CopilotHookEvent {
        event,
        event_type,
        directives,
    });
    Ok(events.into())
}

/// A hook in Copilot's own form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CopilotHookEntry {
    pub command: String,
    pub timeout: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
}

/// What the hooks of a launch are made from: `CopilotSessionHookOptions`, with the paths they write to.
#[derive(Clone)]
pub struct CopilotSessionHooks<'a> {
    pub hook: &'a AgentHook,
    pub events_output_path: &'a str,
    pub status_output_path: Option<&'a str>,
    /// Where Copilot runs when that is not this computer, and the session's transport there.
    pub elsewhere: Option<(&'a CliPlace, &'a WslHookPaths)>,
    pub background_shell_hint_command: Option<String>,
    pub capture_prompt_text: bool,
    pub assisted_approvals: bool,
}

/// `buildHooks(eventsOutputPath, options)`
///
/// # Errors
/// When the hooks' shell cannot carry a path.
pub fn build_copilot_hooks(
    machine: &Machine,
    options: &CopilotSessionHooks<'_>,
) -> Result<IndexMap<&'static str, Vec<CopilotHookEntry>>, CopilotCommandError> {
    let entry = |command: String, matcher| CopilotHookEntry {
        command,
        timeout: HOOK_TIMEOUT_SECONDS,
        matcher,
    };
    let events_path = to_forward_slash(options.events_output_path);
    let mut hooks = IndexMap::new();
    for mut event in copilot_hook_events()? {
        if event.event_type == EventType::Prompt && options.capture_prompt_text {
            event
                .directives
                .push(extract_detail(&["prompt"], None, None)?);
        }
        let (kind, directives) = (event.event_type.as_str(), &event.directives);
        let command = match options.elsewhere {
            Some((place, paths)) => {
                wsl_hook_event_command(paths, place, kind, directives, machine.platform)
            }
            None => {
                let hook = options.hook;
                hook.event_command(COPILOT_HOOK_SHELL, &events_path, kind, directives)?
            }
        };
        hooks.insert(event.event, vec![entry(command, None)]);
    }
    if let Some(command) = filled(options.background_shell_hint_command.as_deref())
        && let Some(after_tools) = hooks.get_mut("postToolUse")
    {
        let tools = copilot_background_command_spec().launch.call.tools;
        after_tools.push(entry(
            command.to_owned(),
            Some(background_tool_matcher(&tools)),
        ));
    }
    Ok(hooks)
}

fn status_line_command(
    machine: &Machine,
    options: &CopilotSessionHooks<'_>,
) -> Result<Option<String>, CopilotCommandError> {
    let Some(status_path) = filled(options.status_output_path) else {
        return Ok(None);
    };
    if let Some((place, paths)) = options.elsewhere {
        return Ok(Some(wsl_status_line_command(
            paths,
            place,
            status_path,
            machine.platform,
        )));
    }
    let hook = options.hook;
    let status_path = hook.quote_path(&to_forward_slash(status_path), STATUS_LINE_SHELL)?;
    let command = hook.command(STATUS_LINE_SHELL, HookScript::Status, &[status_path])?;
    Ok(Some(command))
}

/// `readJsonObject(filePath)`: a config of the user's. Copilot allows lines of comments in it. One that is broken
/// reads as empty, and the user's file stays as it is.
fn read_json_object(machine: &Machine, path: &str) -> Record {
    let name = machine.platform.basename(path);
    let content = match machine.disk.read_text(path) {
        Ok(content) => content,
        Err(error) => {
            if !is_not_found(&error) {
                tracing::warn!("[copilot] {name} could not be read; the session starts without it");
            }
            return Record::new();
        }
    };
    let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
    let kept = lines(content).filter(|line| !js::trim_start(line).starts_with("//"));
    let kept: Vec<&str> = kept.collect();
    parse_record(&kept.join("\n")).unwrap_or_else(|| {
        tracing::warn!("[copilot] {name} is not a JSON object; the session starts without it");
        Record::new()
    })
}

fn commands_of_hook_entry(entry: &Value) -> Vec<String> {
    let Some(entry) = entry.as_object() else {
        return Vec::new();
    };
    let own = ["command", "bash", "powershell"].into_iter();
    let own = own
        .filter_map(|field| text(entry, field))
        .map(str::to_owned);
    let inner = entry.get("hooks").and_then(Value::as_array);
    own.chain(inner.into_iter().flatten().flat_map(commands_of_hook_entry))
        .collect()
}

/// The config without hooks this app wrote, which would report every event twice.
fn without_kangentic_hooks(hook: &AgentHook, mut config: Record) -> Record {
    if !config.get("hooks").is_some_and(Value::is_object) {
        return config;
    }
    let Some(Value::Object(mut hooks)) = config.shift_remove("hooks") else {
        return config;
    };
    hooks.retain(|_, entries| {
        let Value::Array(entries) = entries else {
            return true;
        };
        let was_empty = entries.is_empty();
        *entries = hook.filter_kangentic_hooks(std::mem::take(entries), commands_of_hook_entry);
        was_empty || !entries.is_empty()
    });
    if !hooks.is_empty() {
        config.insert("hooks".to_owned(), Value::Object(hooks));
    }
    config
}

/// `writeSessionConfig(configDir, eventsOutputPath, statusOutputPath, hookOptions)`
///
/// # Errors
/// When the folder or one of its files cannot be written, or the hooks' shell cannot carry a path.
pub fn write_copilot_session_config(
    machine: &Machine,
    config_directory: &str,
    options: &CopilotSessionHooks<'_>,
) -> Result<(), CopilotCommandError> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let hooks_folder = platform.join(&[config_directory, HOOKS_FOLDER]);
    disk.create_directories(&hooks_folder)?;
    let hooks = json!({ "version": 1, "hooks": build_copilot_hooks(machine, options)? });
    let hooks_path = platform.join(&[&hooks_folder, HOOKS_FILE]);
    disk.write(&hooks_path, js::stringify_pretty(&hooks).as_bytes())?;

    let home = copilot_home_directory(machine, options.elsewhere.map(|(place, _)| place));
    let status_line = status_line_command(machine, options)?;
    for name in ["settings.json", "config.json"] {
        let own = read_json_object(machine, &platform.join(&[&home, name]));
        let mut config = without_kangentic_hooks(options.hook, own);
        config.insert("banner".to_owned(), "never".into());
        if options.assisted_approvals {
            config.insert("defaultPermissionMode".to_owned(), "assisted".into());
        }
        if let Some(command) = &status_line {
            let status_line = json!({ "type": "command", "command": command });
            config.insert("statusLine".to_owned(), status_line);
        }
        let content = js::stringify_pretty(&Value::Object(config));
        disk.write(
            &platform.join(&[config_directory, name]),
            content.as_bytes(),
        )?;
    }

    let [own, copy] =
        [&home, config_directory].map(|folder| platform.join(&[folder, "mcp-config.json"]));
    if disk.exists(&own) {
        // Without it the session only lacks the user's own servers.
        let _ = disk.copy(&own, &copy);
    }
    Ok(())
}

/// `removeSessionConfig(sessionConfigDir)`: what the app wrote, and the folders when nothing else is in them. What
/// cannot be removed stays.
pub fn remove_copilot_session_config(machine: &Machine, config_directory: &str) {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let hooks_folder = platform.join(&[config_directory, HOOKS_FOLDER]);
    // A folder stays when something else is in it, and a file that stays is in this session's own.
    let _ = disk.remove_file(&platform.join(&[&hooks_folder, HOOKS_FILE]));
    let _ = disk.remove_directory(&hooks_folder);
    for name in ["settings.json", "config.json", "mcp-config.json"] {
        // As above.
        let _ = disk.remove_file(&platform.join(&[config_directory, name]));
    }
    // As above.
    let _ = disk.remove_directory(config_directory);
}
