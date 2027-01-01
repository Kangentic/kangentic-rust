//! `browser-servers.ts`: the MCP servers of a session that drive a browser, by the names its tools have.
//!
//! Droid takes servers from the user's `.factory/mcp.json` and from the project's. Those of a folder above, of a plugin
//! or of an organization are not read. The hook knows the usual names of those.

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir};

use crate::Machine;
use crate::mcp_servers::{browser_server_names, read_record, servers_in};

/// `cwd` is the session's folder as this computer writes it.
#[must_use]
pub fn droid_browser_server_names(
    machine: &Machine,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Vec<String> {
    let folders = [cwd, cli_home_dir(place, &machine.home)];
    let servers = folders.into_iter().flat_map(|folder| {
        let file = read_record(machine, &machine.join(&[folder, ".factory", "mcp.json"]));
        servers_in(file.as_ref().and_then(|file| file.get("mcpServers")))
    });
    browser_server_names(servers.collect())
        .into_iter()
        .collect()
}
