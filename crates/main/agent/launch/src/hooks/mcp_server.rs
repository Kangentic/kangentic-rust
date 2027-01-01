//! The app's MCP server, in the shape a CLI can take.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_path_for_target};
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookScript};
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    McpServerLaunch, WSL_MCP_REQUEST_HEAD, WSL_MCP_TOKEN_ENV, WslHookCopyError,
    copy_wsl_hook_script_into, prepare_wsl_hook_transport, wsl_hook_paths, wsl_mcp_server_launch,
    wsl_reaches_loopback,
};
use kangentic_agent_common::files::Files;
use serde::Serialize;

/// The variable that names the transport's script to a CLI whose settings file every session of a folder shares.
/// The file stays the same, and each session's variable leads to its own script.
pub const KANGENTIC_MCP_BRIDGE_SCRIPT_ENV: &str = "KANGENTIC_MCP_BRIDGE_SCRIPT";

/// [`KANGENTIC_MCP_BRIDGE_SCRIPT_ENV`] for a session or run that keeps its transport in `directory`.
#[must_use]
pub fn mcp_bridge_script_env(
    directory: &str,
    place: &CliPlace,
    platform: Platform,
) -> IndexMap<String, String> {
    let script = wsl_hook_paths(directory, platform).script;
    let script = cli_path_for_target(&script, Some(place), platform);
    IndexMap::from([(KANGENTIC_MCP_BRIDGE_SCRIPT_ENV.to_owned(), script)])
}

/// The app's MCP server as one CLI has to be given it. Each adapter writes it in its CLI's own format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum KangenticMcpServer {
    /// For a CLI that reaches this computer's own address.
    Http { url: String, token: String },
    /// The bridge of the hook transport, for one that does not. The token goes into the server's environment as
    /// `token_env`, never into its arguments.
    Stdio {
        #[serde(flatten)]
        launch: McpServerLaunch,
        token_env: String,
        token: String,
    },
}

/// What [`kangentic_mcp_server`] is made from.
#[derive(Debug, Clone, Copy)]
pub struct McpServerInput<'a> {
    pub url: &'a str,
    pub token: &'a str,
    /// Where the CLI runs when that is not this computer.
    pub place: Option<&'a CliPlace>,
    /// The session's own folder, or that of a headless run.
    pub directory: &'a str,
}

/// The server for a CLI that runs in `place`. The bridge needs its transport, which this makes in `directory`. A
/// session's relay watches that folder. A headless run has to [start one](start_run_mcp_relay).
///
/// # Errors
/// When the transport cannot be written.
pub fn kangentic_mcp_server(
    files: &dyn Files,
    platform: Platform,
    input: McpServerInput<'_>,
) -> io::Result<KangenticMcpServer> {
    let token = input.token.to_owned();
    let Some(place) = input.place.filter(|place| !wsl_reaches_loopback(place)) else {
        let url = input.url.to_owned();
        return Ok(KangenticMcpServer::Http { url, token });
    };
    let paths = prepare_wsl_hook_transport(files, input.directory, platform)?;
    Ok(KangenticMcpServer::Stdio {
        launch: wsl_mcp_server_launch(&paths, place, input.url, platform),
        token_env: WSL_MCP_TOKEN_ENV.to_owned(),
        token,
    })
}

/// An MCP server that a CLI starts, the same for every session of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KangenticMcpRelay {
    pub command: String,
    pub args: Vec<String>,
}

/// The app's MCP server as a program that reads its address and token from the session's environment, which
/// [`kangentic_mcp_relay_env`] fills. For a CLI that takes no token for an address, or that keeps its servers in
/// a file every session of a folder shares. It names no session, so it can be saved and approved once.
///
/// On this computer it is the app's own hook program, and never a copy in the folder, which an entry that was
/// saved would outlive. Elsewhere it is the folder's copy of the transport's script, and the session needs a
/// transport.
///
/// # Errors
/// When the copy cannot be written, or `copy_name` is none that cleanup knows.
pub fn kangentic_mcp_relay(
    files: &dyn Files,
    platform: Platform,
    hook: &AgentHook,
    place: Option<&CliPlace>,
    directory: &str,
    copy_name: &str,
) -> Result<KangenticMcpRelay, WslHookCopyError> {
    if place.is_none() {
        return Ok(KangenticMcpRelay {
            command: hook.program().to_owned(),
            args: vec![HookScript::McpRelay.as_str().to_owned()],
        });
    }
    let script = copy_wsl_hook_script_into(files, directory, copy_name, platform)?;
    Ok(KangenticMcpRelay {
        command: "sh".to_owned(),
        args: vec![
            cli_path_for_target(&script, place, platform),
            WSL_MCP_REQUEST_HEAD.to_owned(),
        ],
    })
}

/// What the relay reads from a session's environment. Without it the relay lists no tools.
#[must_use]
pub fn kangentic_mcp_relay_env(url: &str, token: &str) -> IndexMap<String, String> {
    let entries = [
        (KANGENTIC_MCP_URL_ENV, url),
        (KANGENTIC_MCP_TOKEN_ENV, token),
    ];
    let owned = entries.map(|(name, value)| (name.to_owned(), value.to_owned()));
    IndexMap::from(owned)
}

/// Starts what answers the bridge of a headless run, which has no session whose relay would. Without it every
/// call of a tool waits until the CLI gives up. Drop the answer when the run ends. `start` takes the run's folder
/// and its events file. It is not called for a server the CLI reaches by itself.
pub fn start_run_mcp_relay<Inbox>(
    directory: &str,
    platform: Platform,
    server: Option<&KangenticMcpServer>,
    start: impl FnOnce(&str, &str) -> Inbox,
) -> Option<Inbox> {
    matches!(server, Some(KangenticMcpServer::Stdio { .. }))
        .then(|| start(directory, &platform.join(&[directory, "events.jsonl"])))
}
