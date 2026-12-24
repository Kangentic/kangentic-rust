//! The hooks that report a command an agent left running, and tell the agent how to mark it.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::background_shell_hint_hook::{
    BackgroundShellHintSpecV2, background_shell_hint_command,
};
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_common::agent::directive_builders::{
    BackgroundLaunchDirective, append_background_launch, append_background_stop,
};
use kangentic_agent_common::agent::hook_utils::{AgentHook, HookCommandError, HookShell, encode_hook_spec};
use kangentic_agent_common::agent::wsl_hook_transport::{
    WslHookPaths, WslHookReplyKind, wsl_hook_reply_command,
};
use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::agent::BackgroundCommandSpec;
use serde::Serialize;

/// The name of the hint's entry in a CLI's settings file.
const HINT_HOOK_NAME: &str = "kangentic-background-shell-hint";

/// What the directive and the hint both look for, so that they answer the same calls.
fn launch_of(spec: &BackgroundCommandSpec) -> BackgroundLaunchDirective {
    BackgroundLaunchDirective {
        launch: spec.launch.clone(),
        opt_out_flag: NO_ACTIVITY_HOLD_FLAG.to_owned(),
    }
}

/// Reports a launch. It goes on the entry the shell tool has already for a call that worked.
#[must_use]
pub fn background_launch_directive(spec: &BackgroundCommandSpec) -> String {
    append_background_launch(&launch_of(spec))
}

/// Reports a stop, on the entry of the stop tool. Empty when the CLI has no such tool.
#[must_use]
pub fn background_stop_directives(spec: &BackgroundCommandSpec) -> Vec<String> {
    spec.stop.iter().map(append_background_stop).collect()
}

/// What the hint hook needs to know, or `None` when the CLI takes no text beside a tool's result.
#[must_use]
pub fn background_shell_hint_spec_of(spec: &BackgroundCommandSpec) -> Option<BackgroundShellHintSpecV2> {
    let reply = spec.hint_reply.clone()?;
    Some(BackgroundShellHintSpecV2 {
        launch: launch_of(spec),
        reply,
    })
}

/// A hook matcher for these tools. It means the same to a CLI that compares names as to one that reads a
/// pattern.
#[must_use]
pub fn background_tool_matcher(tools: &[impl AsRef<str>]) -> String {
    let escaped = tools.iter().map(|tool| {
        let mut escaped = String::new();
        for character in tool.as_ref().chars() {
            if r".*+?^${}()|[]\".contains(character) {
                escaped.push('\\');
            }
            escaped.push(character);
        }
        escaped
    });
    escaped.collect::<Vec<_>>().join("|")
}

/// The app's MCP server, as the options of a launch have it.
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionMcpServer<'a> {
    /// `None` counts as on.
    pub enabled: Option<bool>,
    pub url: Option<&'a str>,
    pub token: Option<&'a str>,
}

/// Whether the session gets the tool that marks a background command, so that a hint may name it. A task's
/// agent and a Command Terminal do. `names_task_session` says whether the server's address names one of them
/// as the caller.
pub fn offers_mark_background_service(
    server: SessionMcpServer<'_>,
    names_task_session: impl FnOnce(&str) -> bool,
) -> bool {
    server.enabled != Some(false)
        && server.token.is_some_and(|token| !token.is_empty())
        && server.url.is_some_and(names_task_session)
}

/// One command of a [`NestedHookEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NestedHook {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub command: String,
}

/// A hook in the settings of a CLI that keeps the commands of one matcher together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NestedHookEntry {
    pub matcher: String,
    pub hooks: Vec<NestedHook>,
}

/// The hint's entry for such a CLI. Empty when the session gets no hint.
#[must_use]
pub fn nested_background_shell_hint_entries(
    spec: &BackgroundCommandSpec,
    hint_command: Option<&str>,
) -> Vec<NestedHookEntry> {
    let entry = |command: &str| NestedHookEntry {
        matcher: background_tool_matcher(&spec.launch.call.tools),
        hooks: vec![NestedHook {
            name: HINT_HOOK_NAME.to_owned(),
            kind: "command".to_owned(),
            command: command.to_owned(),
        }],
    };
    let command = hint_command.filter(|command| !command.is_empty());
    command.map(entry).into_iter().collect()
}

/// The hint's command, or `None` when the session [is not offered](offers_mark_background_service) the tool or
/// its CLI shows no hint.
///
/// # Errors
/// When the shell cannot carry the program's path.
pub fn background_shell_hint_command_for(
    is_offered: bool,
    spec: &BackgroundCommandSpec,
    windows_shell: HookShell,
    hook: &AgentHook,
) -> Result<Option<String>, HookCommandError> {
    let hint = background_shell_hint_spec_of(spec).filter(|_| is_offered);
    hint.map(|hint| background_shell_hint_command(hook, windows_shell, &hint))
        .transpose()
}

/// [`background_shell_hint_command_for`] for a CLI in a distro, where the app answers through the transport.
#[must_use]
pub fn wsl_background_shell_hint_command_for(
    is_offered: bool,
    spec: &BackgroundCommandSpec,
    paths: &WslHookPaths,
    place: &CliPlace,
    platform: Platform,
) -> Option<String> {
    let hint = background_shell_hint_spec_of(spec).filter(|_| is_offered)?;
    let kind = WslHookReplyKind::BackgroundShellHint;
    Some(wsl_hook_reply_command(
        paths,
        place,
        kind,
        &encode_hook_spec(&hint),
        platform,
    ))
}
