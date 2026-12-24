//! `browser-servers.ts`: the MCP servers of a session that drive a browser, by the names its tools have.
//!
//! Claude takes servers from `.mcp.json` in the session's folder, and from `.claude.json`: the user's own, and those of one
//! project. Servers of a plugin or of an organization are not read. The hook knows the usual names of those.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexSet;
use kangentic_agent_common::agent::browser_policy_hook::{
    McpServerDescription, is_browser_automation_server,
};
use kangentic_agent_common::agent::cli_target::{CliPlace, cli_home_dir, cli_path_for_target};
use kangentic_shared_domain::js::in_property_order;
use serde_json::Value;

use super::physical_path::physical_path;
use crate::Machine;
use crate::json::{self, Record};

/// Claude's own browser server, which no file names.
pub const CLAUDE_IN_CHROME_SERVER: &str = "claude-in-chrome";

fn read_record(machine: &Machine, path: &str) -> Option<Record> {
    json::parse_record(&machine.disk.read_text(path).ok()?)
}

/// The servers of one `mcpServers`.
fn servers_in(block: Option<&Value>) -> Vec<McpServerDescription> {
    let servers = block.and_then(Value::as_object).map(in_property_order);
    let servers = servers.into_iter().flatten();
    // A list is an object with no such members.
    let servers = servers.filter(|(_, server)| server.is_object() || server.is_array());
    servers
        .map(|(name, server)| McpServerDescription {
            name: name.clone(),
            command: server.get("command").cloned(),
            args: server.get("args").cloned(),
            url: server.get("url").cloned(),
        })
        .collect()
}

/// The servers of a `.claude.json`.
#[derive(Debug, Default)]
struct ClaudeJsonServers {
    user: Vec<McpServerDescription>,
    /// Each project that has some, by the path Claude keeps it under.
    projects: Vec<(String, Vec<McpServerDescription>)>,
}

impl ClaudeJsonServers {
    fn of(claude_json: &Record) -> Self {
        let projects = json::object(claude_json, "projects").map(in_property_order);
        let projects = projects.into_iter().flatten();
        Self {
            user: servers_in(claude_json.get("mcpServers")),
            projects: projects
                .map(|(key, project)| (key.clone(), servers_in(project.get("mcpServers"))))
                .filter(|(_, servers)| !servers.is_empty())
                .collect(),
        }
    }
}

/// What a file held, by its time of change and its size.
type CachedServers = (i128, u64, Arc<ClaudeJsonServers>);

/// The servers of every session. The app has one, because it keeps what a `.claude.json` holds: that file grows to
/// megabytes, and each start of a session asks.
#[derive(Debug)]
pub struct ClaudeBrowserServers {
    machine: Machine,
    by_file: Mutex<HashMap<String, CachedServers>>,
}

impl ClaudeBrowserServers {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            by_file: Mutex::default(),
        }
    }

    fn claude_json_servers(&self, path: &str) -> Arc<ClaudeJsonServers> {
        let mut by_file = self.by_file.lock().unwrap_or_else(PoisonError::into_inner);
        let Ok(stat) = self.machine.disk.stat(path) else {
            by_file.remove(path);
            return Arc::default();
        };
        if let Some((modified_ns, size, servers)) = by_file.get(path)
            && (*modified_ns, *size) == (stat.modified_ns, stat.size)
        {
            return Arc::clone(servers);
        }
        let claude_json = read_record(&self.machine, path);
        let servers = Arc::new(
            claude_json
                .as_ref()
                .map(ClaudeJsonServers::of)
                .unwrap_or_default(),
        );
        let cached = (stat.modified_ns, stat.size, Arc::clone(&servers));
        by_file.insert(path.to_owned(), cached);
        servers
    }

    /// Every MCP server a session's files name. `cwd` is the session's folder as this computer writes it.
    #[must_use]
    pub fn configured(&self, cwd: &str, place: Option<&CliPlace>) -> Vec<McpServerDescription> {
        let machine = &self.machine;
        let project = read_record(machine, &machine.join(&[cwd, ".mcp.json"]));
        let mut servers = servers_in(project.as_ref().and_then(|project| project.get("mcpServers")));
        let home = cli_home_dir(place, &machine.home);
        let claude_json = self.claude_json_servers(&machine.join(&[home, ".claude.json"]));
        servers.extend(claude_json.user.iter().cloned());
        // Claude's own name for the folder. Windows does not tell capital letters apart.
        let folder = if place.is_some() {
            cwd.to_owned()
        } else {
            physical_path(machine, cwd)
        };
        let any_case = place.is_none() && machine.platform.is_windows();
        let normalized = |key: &str| {
            if any_case {
                key.replace('\\', "/").to_lowercase()
            } else {
                key.to_owned()
            }
        };
        let wanted = normalized(&cli_path_for_target(&folder, place, machine.platform));
        for (key, project) in &claude_json.projects {
            if normalized(key) == wanted {
                servers.extend(project.iter().cloned());
            }
        }
        servers
    }

    /// The names of those that drive a browser, and Claude's own.
    #[must_use]
    pub fn names(&self, cwd: &str, place: Option<&CliPlace>) -> Vec<String> {
        let servers = self.configured(cwd, place).into_iter();
        let names = servers
            .filter(is_browser_automation_server)
            .map(|server| server.name);
        let names: IndexSet<String> = [CLAUDE_IN_CHROME_SERVER.to_owned()]
            .into_iter()
            .chain(names)
            .collect();
        names.into_iter().collect()
    }
}
