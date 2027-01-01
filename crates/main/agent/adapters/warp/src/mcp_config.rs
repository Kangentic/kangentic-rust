//! `mcp-config.ts`: the app's MCP server for one run of Oz.
//!
//! It is in a file and never on the command line, because it holds a token.

use std::io;

use kangentic_agent_common::agent::cli::cli_target::cli_path_for_target;
use kangentic_agent_launch::hooks::{KangenticMcpServer, McpServerInput, kangentic_mcp_server};
use kangentic_shared_domain::js;
use serde_json::{Map, Value, json};

use crate::Machine;
use crate::adapter::SpawnCommandOptions;

/// The server as Oz's file has it.
#[must_use]
pub fn warp_kangentic_server_entry(server: &KangenticMcpServer) -> Value {
    match server {
        KangenticMcpServer::Http { url, token } => {
            json!({ "url": url, "headers": { "X-Kangentic-Token": token } })
        }
        KangenticMcpServer::Stdio {
            launch,
            token_env,
            token,
        } => {
            let environment = Map::from_iter([(token_env.clone(), token.as_str().into())]);
            json!({ "command": launch.command, "args": launch.args, "env": environment })
        }
    }
}

/// Writes the `mcp.json` of a session, and answers its path as the CLI sees it. `None` when the session gets no server,
/// or has no folder.
///
/// # Errors
/// When it cannot be written. The command would name a file that is not there, so the session must not start.
pub fn write_warp_mcp_config(
    machine: &Machine,
    options: &SpawnCommandOptions,
) -> io::Result<Option<String>> {
    let Some((url, token)) = options.mcp_server() else {
        return Ok(None);
    };
    let session_file = options.status_output_path.as_ref();
    let session_file = session_file.or(options.events_output_path.as_ref());
    let Some(session_file) = session_file.filter(|file| !file.is_empty()) else {
        tracing::warn!(
            "[warp] MCP server enabled but no session directory to write mcp.json into - skipping MCP wiring"
        );
        return Ok(None);
    };
    let (disk, platform) = (&*machine.disk, machine.platform);
    let place = options.place();
    let folder = platform.dirname(session_file);
    let input = McpServerInput {
        url,
        token,
        place,
        directory: &folder,
    };
    let server = kangentic_mcp_server(disk, platform, input)?;
    disk.create_directories(&folder)?;
    let path = machine.join(&[&folder, "mcp.json"]);
    let config = json!({ "kangentic": warp_kangentic_server_entry(&server) });
    disk.write(&path, js::stringify_pretty(&config).as_bytes())?;
    Ok(Some(match place {
        Some(_) => cli_path_for_target(&path, place, platform),
        None => path,
    }))
}
