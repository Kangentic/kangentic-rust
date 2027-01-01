//! The app's hooks in `.cursor/hooks.json` of a project, which every Cursor of the folder reads.
//!
//! A hook does nothing unless a variable of the session says where its events go, so the user's own Cursor and a run
//! that prints its events are left alone.

use std::io;
use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, HookCommandError, HookShell, parse_bridge_event_line,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, WslHookPaths, copy_wsl_hook_script_into, prepare_wsl_hook_transport,
    wsl_hook_event_command,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    DirectiveError, TypeWhenRule, capture_hook_context_fields, extract_detail, extract_subagent_id,
    extract_tool, extract_tool_id, reply_json, set_type_when,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_shared_domain::js;
use kangentic_shared_types::{EventType, SessionEvent};
use serde_json::{Value, json};

use super::project_file::{self, ProjectFile, path_of};
use crate::json::{Record, text};

/// Tells a session's hooks where its events go.
pub(super) const CURSOR_HOOK_EVENTS_ENV: &str = "KANGENTIC_EVENTS_PATH_INTERACTIVE";
/// What the variable holds in a distro or on a host, where the script knows the place itself.
pub(super) const CURSOR_WSL_HOOK_FLAG: &str = "1";
/// The script of these hooks there, in the project's `.kangentic`.
const CURSOR_WSL_HOOK_COPY_NAME: &str = "cursor-wsl-hook.sh";
/// The shells Cursor runs a hook in.
const CURSOR_HOOK_SHELL: HookShell = HookShell::ShOrPowerShell;

const HOOK_TIMEOUT_SECONDS: u32 = 10;
const FILE: &str = "hooks.json";
const HOOKS: &str = "hooks";

/// Why the hooks' commands could not be made.
#[derive(Debug, thiserror::Error)]
enum CursorHookError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    HookCopy(#[from] WslHookCopyError),
    #[error(transparent)]
    Command(#[from] HookCommandError),
    #[error(transparent)]
    Directive(#[from] DirectiveError),
}

/// What runs the hooks.
#[derive(Clone, Copy)]
enum CursorHookRunner<'a> {
    /// The app's hook program, on this computer.
    Program(&'a AgentHook),
    /// The script, in a distro or on a host.
    Script {
        paths: &'a WslHookPaths,
        place: &'a CliPlace,
        platform: Platform,
    },
}

impl CursorHookRunner<'_> {
    fn command(
        self,
        event_type: EventType,
        mut directives: Vec<String>,
        reply: Option<&Value>,
    ) -> Result<String, HookCommandError> {
        let kind = event_type.as_str();
        match self {
            Self::Program(hook) => {
                directives.extend(reply.map(reply_json));
                let events_path = format!("env:{CURSOR_HOOK_EVENTS_ENV}");
                hook.event_command(CURSOR_HOOK_SHELL, &events_path, kind, &directives)
            }
            Self::Script {
                paths,
                place,
                platform,
            } => {
                let publish = wsl_hook_event_command(paths, place, kind, &directives, platform);
                // Cursor refuses a tool when a hook fails, so this one never does.
                let gated =
                    format!("if [ -n \"${CURSOR_HOOK_EVENTS_ENV}\" ]; then {publish} || true; fi");
                Ok(match reply {
                    Some(reply) => {
                        let reply = js::stringify(reply).replace('\'', r"'\''");
                        format!("{gated}; printf '%s' '{reply}'")
                    }
                    None => gated,
                })
            }
        }
    }
}

/// `buildCursorHookCommands(eventBridge, wsl)`: a command for each event of Cursor's that the app reports on.
///
/// # Errors
/// When the hooks' shell cannot carry the program's path.
fn build_cursor_hook_commands(
    runner: CursorHookRunner<'_>,
) -> Result<IndexMap<&'static str, String>, CursorHookError> {
    let tool = vec![
        extract_tool("tool_name"),
        extract_tool_id(&["tool_use_id"], None)?,
    ];
    let subagent_type = extract_detail(&["subagent_type"], None, None)?;
    let when_status = |status: &str, to| {
        set_type_when(&TypeWhenRule {
            when_tool: None,
            nested: None,
            field: Some("status".to_owned()),
            equals: status.to_owned(),
            to,
        })
    };
    let events = [
        ("sessionStart", EventType::SessionStart, Vec::new()),
        ("sessionEnd", EventType::SessionEnd, Vec::new()),
        (
            "beforeSubmitPrompt",
            EventType::Prompt,
            vec![capture_hook_context_fields(&["conversation_id"])?],
        ),
        ("preToolUse", EventType::ToolStart, tool.clone()),
        ("postToolUse", EventType::ToolEnd, tool.clone()),
        ("postToolUseFailure", EventType::ToolEnd, tool),
        (
            "subagentStart",
            EventType::SubagentStart,
            vec![
                extract_subagent_id(&["subagent_id"])?,
                subagent_type.clone(),
            ],
        ),
        ("subagentStop", EventType::SubagentStop, vec![subagent_type]),
        ("preCompact", EventType::Compact, Vec::new()),
        (
            "stop",
            EventType::Idle,
            vec![
                when_status("aborted", EventType::Interrupted)?,
                when_status("error", EventType::TurnFailed)?,
            ],
        ),
    ];
    // Cursor holds the prompt back until this hook answers.
    let go_on = json!({ "continue": true });
    let commands = events.map(|(event, event_type, directives)| {
        let reply = (event_type == EventType::Prompt).then_some(&go_on);
        Ok((event, runner.command(event_type, directives, reply)?))
    });
    commands.into_iter().collect()
}

/// Where a session that runs in a distro or on a host publishes its events.
#[derive(Clone, Copy)]
pub struct CursorWslHooks<'a> {
    pub place: &'a CliPlace,
    pub session_directory: &'a str,
}

fn commands_for(
    disk: &dyn Disk,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
    elsewhere: Option<CursorWslHooks<'_>>,
) -> Result<IndexMap<&'static str, String>, CursorHookError> {
    let Some(CursorWslHooks {
        place,
        session_directory,
    }) = elsewhere
    else {
        return build_cursor_hook_commands(CursorHookRunner::Program(hook));
    };
    let transport = prepare_wsl_hook_transport(disk, session_directory, platform)?;
    let paths = WslHookPaths {
        // The file outlives the session, and so does the project's own copy of the script.
        script: copy_wsl_hook_script_into(disk, directory, CURSOR_WSL_HOOK_COPY_NAME, platform)?,
        ..transport
    };
    build_cursor_hook_commands(CursorHookRunner::Script {
        paths: &paths,
        place,
        platform,
    })
}

/// The hooks of a file by event. `None` when one of them is no list.
fn read_hooks(files: &dyn Files, path: &str) -> ProjectFile {
    match project_file::read(files, path, HOOKS) {
        ProjectFile::Usable { part, .. } if !part.values().all(Value::is_array) => {
            ProjectFile::Unusable
        }
        file => file,
    }
}

fn command_of(entry: &Value) -> Vec<String> {
    let command = entry.as_object().and_then(|entry| text(entry, "command"));
    command.map(str::to_owned).into_iter().collect()
}

/// The hooks without the app's own. An event that only the app had is gone, and one the user left empty stays.
fn without_own_hooks(hook: &AgentHook, mut hooks: Record) -> Record {
    hooks.retain(|_, entries| {
        let Value::Array(entries) = entries else {
            return true;
        };
        let was_empty = entries.is_empty();
        *entries = hook.filter_kangentic_hooks(std::mem::take(entries), command_of);
        was_empty || !entries.is_empty()
    });
    hooks
}

/// `writeCursorProjectHooks(directory, { wsl })`. False when the hooks are not there afterwards, and the session then
/// goes by what its terminal shows.
pub fn write_cursor_project_hooks(
    disk: &dyn Disk,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
    elsewhere: Option<CursorWslHooks<'_>>,
) -> bool {
    let path = path_of(directory, FILE, platform);
    let (config, existing) = match read_hooks(disk, &path) {
        ProjectFile::Unusable => {
            tracing::warn!(
                "[cursor] Left {path} as it is: it is not JSON Kangentic can merge its hooks into."
            );
            return false;
        }
        ProjectFile::Usable { config, part } => (Some(config), part),
        ProjectFile::Absent => (None, Record::new()),
    };
    let commands = match commands_for(disk, platform, hook, directory, elsewhere) {
        Ok(commands) => commands,
        Err(error) => {
            tracing::error!(
                "[cursor] Could not build the hook commands; the session runs on terminal activity: {path} {error}"
            );
            return false;
        }
    };
    let before = js::stringify(&Value::Object(existing.clone()));
    let mut merged = without_own_hooks(hook, existing);
    for (event, command) in commands {
        let entries = merged.entry(event).or_insert_with(|| json!([]));
        if let Value::Array(entries) = entries {
            entries.push(json!({ "command": command, "timeout": HOOK_TIMEOUT_SECONDS }));
        }
    }
    if config.is_some() && js::stringify(&Value::Object(merged.clone())) == before {
        return true;
    }
    let is_new = config.is_none();
    let mut config =
        config.unwrap_or_else(|| Record::from_iter([("version".to_owned(), json!(1))]));
    project_file::put_back(&mut config, HOOKS, merged);
    let written = disk.create_directories(&platform.dirname(&path));
    if let Err(error) = written.and_then(|()| project_file::write(disk, &path, config)) {
        tracing::error!("[cursor] Failed to write hooks config: {path} {error}");
        return false;
    }
    if is_new {
        ensure_local_git_excludes(disk, platform, directory, &[".cursor/hooks.json"]);
    }
    true
}

/// `removeCursorProjectHooks(directory)`: takes the app's hooks out, and the file when only its version is left.
pub fn remove_cursor_project_hooks(
    files: &dyn Files,
    platform: Platform,
    hook: &AgentHook,
    directory: &str,
) {
    let path = path_of(directory, FILE, platform);
    let ProjectFile::Usable {
        mut config,
        part: hooks,
    } = read_hooks(files, &path)
    else {
        return;
    };
    let kept = without_own_hooks(hook, hooks.clone());
    if kept == hooks {
        return;
    }
    project_file::put_back(&mut config, HOOKS, kept);
    let cleaned = if config.keys().all(|key| key == "version") {
        project_file::remove(files, &path)
    } else {
        project_file::write(files, &path, config)
    };
    if let Err(error) = cleaned {
        tracing::error!("[cursor] Failed to clean up hooks config: {path} {error}");
    }
}

/// `parseCursorHookEvent(line)`: a line of the events file.
#[must_use]
pub fn parse_cursor_hook_event(line: &str) -> Option<SessionEvent> {
    parse_bridge_event_line(line)
}

/// `cursorSessionIdFromHook(hookContext)`: the conversation a hook names, also in a text that was cut.
#[must_use]
pub fn cursor_session_id_from_hook(hook_context: &str) -> Option<String> {
    static CONVERSATION: LazyLock<JsRegex> = LazyLock::new(|| {
        let id = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
        let source = format!(r#""(?:session_id|conversation_id)"\s*:\s*"({id})""#);
        JsRegex::new(&source, "i")
    });
    let id = CONVERSATION.group(hook_context, 1)?;
    Some(id.to_lowercase())
}
