//! `hook-manager.ts`: the hooks Droid gets with `--settings`, a file for one session. The user's own hooks run beside
//! them.
//!
//! A subagent of Droid is a session of its own, which runs the same hooks. Its start names the session that called it,
//! and it runs in the background: the turn of the main agent ends while it still works. So its start and its end are
//! events under its own id, which keep the task active in between.

use std::sync::LazyLock;

use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::browser_policy_hook::{
    BROWSER_POLICY_DENY_TEXT, BrowserPolicyHookSpec, BrowserPolicyInput, browser_policy_spec,
};
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookCommandError, HookShell};
use kangentic_agent_common::agent::prompt::directive_builders::*;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::hooks::{
    DesignEditHookSpec, DesignEditInput, FileChangeTool, design_edit_spec,
};
use kangentic_shared_types::{EventType, PermissionWaitKind, SessionStartReport};
use serde_json::{Value, json};

use crate::hook_settings::{denial, fixed, texts};
use crate::{EventCommand, Machine, MatchedCommand, json};

/// The shell Droid runs a hook in on Windows.
pub const DROID_HOOK_SHELL: HookShell = HookShell::Cmd;

/// The copy of the transport's script in the session's folder, which the MCP entry of a distro or a host runs.
pub const DROID_WSL_HOOK_COPY_NAME: &str = "droid-wsl-hook.sh";

/// The reasons of a session that ended itself. One that ended for another reason is a subagent's, or a late second one
/// for the conversation a `/clear` left, and names a message.
const OWN_SESSION_END: &str = "^(clear|logout|prompt_input_exit|other)$";
const MESSAGE_ID: &str = "^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$";

const HOOK_TIMEOUT_SECONDS: u32 = 10;

/// What a session's hooks have beside those every session has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DroidHookOptions {
    /// Reports the text of each prompt, for a Command Terminal to name itself by.
    pub capture_prompt_text: bool,
    /// Refuses the browsers of others.
    pub browser_policy: Option<MatchedCommand>,
    /// Keeps a Design agent to its drawings.
    pub design_edit: Option<MatchedCommand>,
}

/// The id in what a SessionStart hook was given. The app keeps only the start of a long one, so an id is also read from
/// a text that was cut. `None` for the start of a subagent.
#[must_use]
pub fn parse_droid_session_id_from_hook(hook_context: &str) -> Option<String> {
    static CUT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#""session_id"\s*:\s*"([^"]+)""#, ""));
    static UUID: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new("^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$", "i"));
    if hook_context.contains(r#""calling_session_id""#) {
        return None;
    }
    let candidate = match json::parse(hook_context) {
        Some(payload) => payload.get("session_id")?.as_str()?.to_owned(),
        None => CUT.group(hook_context, 1)?.to_owned(),
    };
    UUID.is_match(&candidate).then_some(candidate)
}

/// What a SessionStart says about the terminal's conversation. A `/clear` gives it a new id.
#[must_use]
pub fn parse_droid_session_start(hook_context: &str) -> Option<SessionStartReport> {
    static SOURCE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#""source"\s*:\s*"([^"]+)""#, ""));
    let agent_session_id = parse_droid_session_id_from_hook(hook_context)?;
    let source = SOURCE.group(hook_context, 1);
    Some(SessionStartReport {
        agent_session_id,
        moves_conversation: matches!(source, Some("resume" | "clear" | "compact")),
        in_background_session: false,
        transcript_path: None,
    })
}

/// Droid names an MCP tool `<server>___<tool>`.
#[must_use]
pub fn droid_browser_policy_spec(servers: Vec<String>, config_path: &str) -> BrowserPolicyHookSpec {
    browser_policy_spec(BrowserPolicyInput {
        tool_field: "tool_name".to_owned(),
        tool_prefix: Some(String::new()),
        server_separator: Some("___".to_owned()),
        servers,
        config_path: config_path.to_owned(),
        reply: denial(BROWSER_POLICY_DENY_TEXT),
    })
}

/// `DROID_FILE_CHANGE_TOOLS`: Droid's tools that change a file, each with the field that names it. `ApplyPatch` has no
/// such field, so a Design agent cannot use it at all. It is listed because a tool that is not may write anywhere.
#[must_use]
pub fn droid_file_change_tools() -> Vec<FileChangeTool> {
    ["Create", "Edit", "ApplyPatch"]
        .map(|tool| FileChangeTool {
            tool: tool.to_owned(),
            path_field: "file_path".to_owned(),
        })
        .into()
}

#[must_use]
pub fn droid_design_edit_spec(
    machine: &Machine,
    edit_folders: &[String],
    place: Option<&CliPlace>,
) -> DesignEditHookSpec {
    let input = DesignEditInput {
        edit_folders,
        file_change_tools: &droid_file_change_tools(),
        place,
        temp_directory: &machine.temp_directory,
    };
    design_edit_spec(&*machine.disk, machine.platform, input, denial)
}

/// The [`EventCommand`] of a Droid on this computer. One elsewhere takes `wsl_hook_event_command` instead.
pub fn droid_event_command<'a>(
    hook: &'a AgentHook,
    events_path: &'a str,
) -> impl Fn(EventType, &[String]) -> Result<String, HookCommandError> + 'a {
    move |event, directives| {
        hook.event_command(DROID_HOOK_SHELL, events_path, event.as_str(), directives)
    }
}

fn entry(command: &str, matcher: Option<&str>) -> Value {
    let hooks = json!([{ "type": "command", "command": command, "timeout": HOOK_TIMEOUT_SECONDS }]);
    match matcher {
        Some(matcher) => json!({ "matcher": matcher, "hooks": hooks }),
        None => json!({ "hooks": hooks }),
    }
}

/// A question to the user, or a tool to allow. Every other notice is dropped.
fn notification_directives() -> Vec<String> {
    let question = WaitKindWhenRule {
        path: texts(&["notification_type"]),
        equals: "elicitation_dialog".to_owned(),
        to: PermissionWaitKind::Question,
    };
    vec![
        fixed(extract_detail(&["notification_type"], None, None)),
        emit_only_when_detail_matches("^(elicitation_dialog|permission_prompt)$"),
        set_detail("permission"),
        set_wait_kind(PermissionWaitKind::Approval),
        fixed(set_wait_kind_when(&question)),
    ]
}

/// The start of the session, or of a subagent, which names its caller. With the source `resume` Droid reads a finished
/// subagent again, and no end follows.
fn session_start_directives() -> Vec<String> {
    let read_again = TypeWhenRule {
        when_tool: None,
        nested: None,
        field: Some("source".to_owned()),
        equals: "resume".to_owned(),
        to: EventType::SessionStart,
    };
    vec![
        fixed(extract_subagent_id(&["session_id"])),
        fixed(extract_detail(&["calling_session_id"], None, None)),
        set_type_when_detail_matches(".", EventType::SubagentStart),
        fixed(set_type_when(&read_again)),
    ]
}

/// The end of the session, or of a subagent the user stopped, for which this is the only hook.
fn session_end_directives() -> Vec<String> {
    vec![
        fixed(extract_subagent_id(&["session_id"])),
        fixed(extract_detail(&["message_id", "reason"], None, None)),
        emit_only_when_detail_matches(&format!("{OWN_SESSION_END}|{MESSAGE_ID}")),
        set_type_when_detail_matches(MESSAGE_ID, EventType::SubagentStop),
    ]
}

/// The settings file: the app's hooks and nothing else.
///
/// # Errors
/// When the shell cannot carry a path in a command.
pub fn build_droid_hook_settings(
    event_command: &EventCommand<'_>,
    options: &DroidHookOptions,
) -> Result<Value, HookCommandError> {
    let event =
        |event, directives: &[String]| Ok(json!([entry(&event_command(event, directives)?, None)]));
    let of_tool =
        |event, directives: &[String]| Ok(entry(&event_command(event, directives)?, Some("*")));

    let tool = extract_tool("tool_name");
    let arguments = ["command", "file_path", "path", "pattern"];
    let details = fixed(extract_detail(&arguments, Some("tool_input"), None));
    let mut before_tool = vec![of_tool(EventType::ToolStart, &[tool.clone(), details])?];
    for matched in [&options.browser_policy, &options.design_edit]
        .into_iter()
        .flatten()
    {
        before_tool.push(entry(&matched.command, Some(&matched.matcher)));
    }
    let prompt = options
        .capture_prompt_text
        .then(|| fixed(extract_detail(&["prompt"], None, None)));
    let subagent = fixed(extract_subagent_id(&["session_id"]));
    Ok(json!({ "hooks": {
        "PreToolUse": before_tool,
        "PostToolUse": [of_tool(EventType::ToolEnd, &[tool])?],
        "UserPromptSubmit": event(EventType::Prompt, prompt.as_slice())?,
        "Notification": event(EventType::Idle, &notification_directives())?,
        "Stop": event(EventType::Idle, &[])?,
        "SessionStart": event(EventType::SessionStart, &session_start_directives())?,
        "SubagentStop": event(EventType::SubagentStop, &[subagent])?,
        "SessionEnd": event(EventType::SessionEnd, &session_end_directives())?,
        "PreCompact": event(EventType::Compact, &[])?,
    } }))
}
