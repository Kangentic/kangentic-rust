//! `hook-manager.ts`: the hooks this app adds to a folder's `.agents/hooks.json`, beside the user's own.
//!
//! agy splits a hook's command at its spaces and keeps every quote, so a command holds bare words only. That is
//! why the app's program is copied into the folder: the copy's path from `.agents` never holds a space of the
//! folder's own name.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, EVENTS_PATH_FROM_ENVIRONMENT, HookScript, safely_update_settings_file,
};
use kangentic_agent_common::agent::prompt::directive_builders::{
    DirectiveError, PermissionWaitForToolRule, append_background_hold,
    append_permission_wait_for_tool, capture_hook_context_fields, drop_when_fields_differ,
    extract_detail_path, extract_tool_id, extract_tool_path, reply_json,
};
use kangentic_agent_common::files::{EntryKind, Files, is_not_found};
use kangentic_agent_common::shared::paths::to_forward_slash;
use kangentic_agent_launch::hooks::copy_hook_program_into;
use kangentic_shared_types::{
    EventType, PermissionWaitKind, SessionIdHookLoadEvidence, SessionIdHookLoadPhase,
    StoredCliTarget,
};
use serde_json::{Map, Value, json};

use crate::js;

pub const KANGENTIC_HOOK_NAME: &str = "kangentic-events";
const AGY_QUESTION_TOOL: &str = "ask_question";
/// The copy of the app's program in a folder's `.kangentic`, without the ending the program has.
const AGY_HOOK_COPY_NAME: &str = "agy-agent-hook";
/// The script in a folder's `.kangentic` for an agy in a distro or on a host.
pub const AGY_WSL_HOOK_COPY_NAME: &str = "agy-wsl-hook.sh";
const AGY_BACKGROUND_HOLD_LIMIT_MS: f64 = 30.0 * 60_000.0;
const TOOL_DETAIL_ARGS: [&str; 8] = [
    "TargetFile",
    "CommandLine",
    "DirectoryPath",
    "AbsolutePath",
    "Path",
    "Query",
    "ToolName",
    "ServerName",
];
/// The events whose entry is a list of handlers, and the ones whose entry is a list of groups of them.
const HANDLER_EVENTS: [&str; 4] = ["SessionStart", "PreInvocation", "PostInvocation", "Stop"];
const GROUP_EVENTS: [&str; 2] = ["PreToolUse", "PostToolUse"];

/// Why the hooks of a folder cannot be merged with the app's.
#[derive(Debug, thiserror::Error)]
pub enum HooksError {
    /// The original throws a `TypeError` here, which stops the launch.
    #[error("the hook {0} in .agents/hooks.json is not in agy's shape")]
    Malformed(String),
    #[error(transparent)]
    Directive(#[from] DirectiveError),
}

/// `spaceFreeAgentsToken(cwd, absoluteTarget)`: a path as one bare word, from `.agents`, where agy runs a hook.
/// `None` when both the relative and the whole path hold a space.
#[must_use]
pub fn space_free_agents_token(platform: Platform, cwd: &str, target: &str) -> Option<String> {
    let relative = platform.relative(&platform.join(&[cwd, ".agents"]), target);
    if !platform.is_absolute(&relative) && !relative.contains(' ') {
        return Some(to_forward_slash(&relative));
    }
    let absolute = to_forward_slash(target);
    (!absolute.contains(' ')).then_some(absolute)
}

/// How a folder's hooks call this app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookCall {
    /// The app's program on this computer, as the first word of a command.
    Program(String),
    /// The script for an agy elsewhere. It takes no hook that has to answer, so agy asks nobody before a tool.
    Script(String),
}

impl HookCall {
    fn command(&self, event: EventType, directives: &[String]) -> String {
        let head: &[&str] = match self {
            Self::Program(program) => &[
                program,
                HookScript::Event.as_str(),
                EVENTS_PATH_FROM_ENVIRONMENT,
            ],
            Self::Script(script) => &["sh", script, "event"],
        };
        let directives = directives.iter().map(String::as_str);
        let words = head
            .iter()
            .copied()
            .chain([event.as_str()])
            .chain(directives);
        words.collect::<Vec<_>>().join(" ")
    }

    /// `deployWorkspaceBridgeCopy(cwd)`: puts the app's program in the folder.
    ///
    /// The original's command starts with `node`, and only an argument names the copy. Here the copy is the
    /// program, and cmd, which runs a hook on Windows, finds a relative one only by its backslashes.
    ///
    /// # Errors
    /// When the disk refuses the copy.
    pub(super) fn deploy_program(
        files: &dyn Files,
        platform: Platform,
        hook: &AgentHook,
        cwd: &str,
    ) -> io::Result<Option<Self>> {
        let name = format!("{AGY_HOOK_COPY_NAME}{}", platform.extname(hook.program()));
        let copy = copy_hook_program_into(files, platform, hook.program(), cwd, &name)?;
        let token = space_free_agents_token(platform, cwd, &copy).map(|token| {
            if platform.is_windows() && !platform.is_absolute(&token) {
                token.replace('/', "\\")
            } else {
                token
            }
        });
        Ok(token.map(Self::Program))
    }
}

/// The members of a list. `None` for a list that is not there, and an error for what is no list.
fn list(value: Option<&Value>) -> Result<Option<&Vec<Value>>, ()> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(members)) => Ok(Some(members)),
        Some(_) => Err(()),
    }
}

fn keep_handlers(hook: &AgentHook, handlers: &[Value]) -> Result<Vec<Value>, ()> {
    let mut kept = Vec::new();
    for handler in handlers {
        if handler.is_null() {
            return Err(());
        }
        let command = handler.get("command").and_then(Value::as_str);
        if !command.is_some_and(|command| hook.is_kangentic_hook_command(command)) {
            kept.push(handler.clone());
        }
    }
    Ok(kept)
}

/// The groups that keep a handler, and how many handlers the given ones hold and keep.
fn keep_groups(hook: &AgentHook, groups: &[Value]) -> Result<(Vec<Value>, usize, usize), ()> {
    let (mut kept, mut had, mut keeps) = (Vec::new(), 0, 0);
    for group in groups {
        if group.is_null() {
            return Err(());
        }
        let handlers = list(group.get("hooks"))?.map_or(&[][..], Vec::as_slice);
        let survivors = keep_handlers(hook, handlers)?;
        had += handlers.len();
        keeps += survivors.len();
        if let (false, Some(members)) = (survivors.is_empty(), group.as_object()) {
            let mut members = members.clone();
            members.insert("hooks".to_owned(), Value::Array(survivors));
            kept.push(Value::Object(members));
        }
    }
    Ok((kept, had, keeps))
}

/// `stripKangenticHandlers(entry)`: `None` when every handler in it is ours.
fn strip_kangentic_handlers(hook: &AgentHook, entry: &Value) -> Result<Option<Value>, ()> {
    if entry.is_null() {
        return Err(());
    }
    let Some(members) = entry.as_object() else {
        return Ok(Some(entry.clone()));
    };
    let mut survivor = members.clone();
    let (mut had, mut keeps) = (0, 0);
    // The original counts handlers by `length`, which `false` and `0` do not have. The sum is then no number, and
    // so never the 0 that leaves an entry alone.
    let mut is_countable = true;
    let mut keep = |event: &str, kept: Option<Vec<Value>>| match kept {
        Some(kept) => drop(survivor.insert(event.to_owned(), Value::Array(kept))),
        None => drop(survivor.shift_remove(event)),
    };
    for event in HANDLER_EVENTS {
        let value = members.get(event);
        is_countable &= !matches!(value, Some(Value::Bool(false) | Value::Number(_)));
        let handlers = list(value.filter(|value| js::is_truthy(value)))?;
        let kept = handlers
            .map(|handlers| keep_handlers(hook, handlers))
            .transpose()?;
        had += handlers.map_or(0, Vec::len);
        keeps += kept.as_ref().map_or(0, Vec::len);
        keep(event, kept);
    }
    for event in GROUP_EVENTS {
        let groups = list(members.get(event))?;
        let kept = groups.map(|groups| keep_groups(hook, groups)).transpose()?;
        if let Some((_, group_had, group_keeps)) = &kept {
            had += group_had;
            keeps += group_keeps;
        }
        keep(event, kept.map(|(groups, ..)| groups));
    }
    if is_countable && had == 0 {
        return Ok(Some(entry.clone()));
    }
    Ok((keeps > 0).then_some(Value::Object(survivor)))
}

/// `filterOurHooks(root)`: the user's own hooks.
///
/// # Errors
/// When an entry is not in agy's shape.
pub fn filter_our_hooks(
    hook: &AgentHook,
    root: &Map<String, Value>,
) -> Result<Map<String, Value>, HooksError> {
    let mut kept = Map::new();
    for (name, entry) in js::in_property_order(root) {
        if name.starts_with("kangentic-") {
            continue;
        }
        let survivor = strip_kangentic_handlers(hook, entry)
            .map_err(|()| HooksError::Malformed(name.clone()))?;
        if let Some(survivor) = survivor.filter(js::is_truthy) {
            kept.insert(name.clone(), survivor);
        }
    }
    Ok(kept)
}

/// `buildHooks(...)`: the user's hooks, with the app's after them.
///
/// # Errors
/// When an entry of the user's is not in agy's shape.
pub fn build_hooks(
    hook: &AgentHook,
    call: &HookCall,
    existing_root: &Map<String, Value>,
) -> Result<Map<String, Value>, HooksError> {
    let handler = |event: EventType, directives: &[String]| json!({ "type": "command", "command": call.command(event, directives), "timeout": 10 });
    let own_conversation_only = drop_when_fields_differ("conversationId", "rootConversationId");
    let tool_identity = [
        extract_tool_path(&["toolCall", "name"])?,
        extract_detail_path(&["toolCall", "args"], &TOOL_DETAIL_ARGS)?,
        extract_tool_id(&["id"], Some("toolCall"))?,
    ];
    let question = PermissionWaitForToolRule {
        tool_path: ["toolCall", "name"].map(str::to_owned).into(),
        tool: AGY_QUESTION_TOOL.to_owned(),
        wait_kind: PermissionWaitKind::Question,
    };
    let tool_start = [
        append_permission_wait_for_tool(&question)?,
        reply_json(&json!({ "decision": "allow" })),
    ];
    let prompt = [
        capture_hook_context_fields(&["conversationId"])?,
        own_conversation_only.clone(),
    ];
    let idle = [
        own_conversation_only.clone(),
        append_background_hold(&["fullyIdle"], AGY_BACKGROUND_HOLD_LIMIT_MS)?,
    ];

    let mut ours = Map::new();
    let mut add = |event: &str, hooks: Value| drop(ours.insert(event.to_owned(), json!([hooks])));
    let all_tools = |handler: Value| json!({ "matcher": "*", "hooks": [handler] });
    add(
        "SessionStart",
        handler(EventType::SessionStart, &[own_conversation_only]),
    );
    if matches!(call, HookCall::Program(_)) {
        let directives = [&tool_identity[..], &tool_start].concat();
        add(
            "PreToolUse",
            all_tools(handler(EventType::ToolStart, &directives)),
        );
    }
    add("PreInvocation", handler(EventType::Prompt, &prompt));
    add(
        "PostToolUse",
        all_tools(handler(EventType::ToolEnd, &tool_identity)),
    );
    add("Stop", handler(EventType::Idle, &idle));

    let mut root = filter_our_hooks(hook, existing_root)?;
    root.insert(KANGENTIC_HOOK_NAME.to_owned(), Value::Object(ours));
    Ok(root)
}

/// `antigravityHooksPath(directory)`
#[must_use]
pub fn hooks_path(platform: Platform, directory: &str) -> String {
    platform.join(&[directory, ".agents", "hooks.json"])
}

/// `AgyHookLoadQuestion`
#[derive(Debug, Clone)]
pub struct HookLoadQuestion<'a> {
    pub cwd: &'a str,
    pub events_output_path: Option<&'a str>,
    pub cli_target: Option<&'a StoredCliTarget>,
    pub phase: SessionIdHookLoadPhase,
}

/// `readAgyHookLoadEvidence(question)`: whether agy ran a session's hooks, and when it did not, why.
#[must_use]
pub fn hook_load_evidence(
    files: &dyn Files,
    platform: Platform,
    question: &HookLoadQuestion<'_>,
) -> SessionIdHookLoadEvidence {
    use SessionIdHookLoadEvidence::{Events, None as NoHooks, Replaced, Setup, Unknown};
    let is_ssh = matches!(
        question.cli_target,
        Some(StoredCliTarget::StoredSshCliTarget(_))
    );
    let events_path = question.events_output_path.filter(|path| !path.is_empty());
    let Some(events_path) = events_path.filter(|_| !is_ssh) else {
        return Unknown;
    };
    match files.read_text(events_path) {
        Ok(events) if !js::trim(&events).is_empty() => return Events,
        Ok(_) => {}
        Err(error) if is_not_found(&error) => {}
        Err(_) => return Unknown,
    }
    let session_folder = files.stat(&platform.dirname(events_path));
    if !session_folder.is_ok_and(|folder| folder.kind == EntryKind::Directory)
        || question.cli_target.is_some()
        || question.phase == SessionIdHookLoadPhase::Outcome
    {
        return Unknown;
    }
    let hooks = match files.read_text(&hooks_path(platform, question.cwd)) {
        Ok(hooks) => hooks,
        Err(error) if is_not_found(&error) => return NoHooks,
        Err(_) => return Unknown,
    };
    let Some(root) = js::parse_object(&hooks) else {
        return Unknown;
    };
    let Some(entry) = root
        .get(KANGENTIC_HOOK_NAME)
        .filter(|entry| js::is_truthy(entry))
    else {
        return NoHooks;
    };
    // A hook of 0.74.0 can name the events file itself.
    let events_token = space_free_agents_token(platform, question.cwd, events_path);
    let names_our_events =
        |word: &str| word == EVENTS_PATH_FROM_ENVIRONMENT || events_token.as_deref() == Some(word);
    let commands = handler_commands(entry);
    let is_ours = |command: &&str| command.split(js::is_space).any(names_our_events);
    if commands.iter().any(is_ours) {
        Setup
    } else {
        Replaced
    }
}

/// `kangenticHandlerCommands(entry)`
fn handler_commands(entry: &Value) -> Vec<&str> {
    // `flatMap` takes a value that is no list for its one member.
    fn members<'a>(value: &'a Value, name: &str) -> &'a [Value] {
        match value.get(name) {
            None | Some(Value::Null) => &[],
            Some(Value::Array(members)) => members,
            Some(member) => std::slice::from_ref(member),
        }
    }
    let flat = HANDLER_EVENTS
        .iter()
        .flat_map(|event| members(entry, event));
    let grouped = GROUP_EVENTS
        .iter()
        .flat_map(|event| members(entry, event))
        .flat_map(|group| members(group, "hooks"));
    flat.chain(grouped)
        .filter_map(|handler| handler.get("command")?.as_str())
        .collect()
}

/// `removeHooks(directory)`: takes the app's hooks and its plugin out of a folder.
pub fn remove_hooks(files: &dyn Files, platform: Platform, hook: &AgentHook, directory: &str) {
    let without_ours = |parsed: Value| {
        let root = parsed.as_object()?;
        let kept = match filter_our_hooks(hook, root) {
            Ok(kept) => kept,
            Err(error) => {
                tracing::error!("[antigravity] Could not take our hooks out: {error}");
                return None;
            }
        };
        (kept.len() != root.len()).then_some(Value::Object(kept))
    };
    let path = hooks_path(platform, directory);
    safely_update_settings_file(
        files,
        platform,
        &path,
        without_ours,
        "antigravity-removeHooks",
    );

    let agents = platform.join(&[directory, ".agents"]);
    let plugins = platform.join(&[&agents, "plugins"]);
    if let Err(error) = files.remove_tree(&platform.join(&[&plugins, "kangentic"])) {
        tracing::error!("[antigravity] Failed to remove MCP plugin dir: {error}");
        return;
    }
    // A folder that holds something of the user's stays.
    let _ = files.remove_directory(&plugins);
    let _ = files.remove_directory(&agents);
}
