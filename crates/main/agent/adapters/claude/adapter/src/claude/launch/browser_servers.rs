//! `browser-servers.ts`: the MCP servers of a session that drive a browser, by the names its tools have.
//!
//! Claude takes servers from `.mcp.json` in the session's folder, and from `.claude.json`: the user's own, and those of one
//! project. Servers of a plugin or of an organization are not read. The hook knows the usual names of those.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use indexmap::IndexSet;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir, cli_path_for_target};
use kangentic_agent_common::agent::hooks::browser_policy_hook::McpServerDescription;
use kangentic_shared_domain::js::in_property_order;

use crate::Machine;
use crate::claude::physical_path::physical_path;
use crate::json::{self, Record};
use crate::mcp_servers::{browser_server_names, read_record, servers_in};
use crate::turns::locked;

/// Claude's own browser server, which no file names.
pub const CLAUDE_IN_CHROME_SERVER: &str = "claude-in-chrome";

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
        let Ok(stat) = self.machine.disk.stat(path) else {
            locked(&self.by_file).remove(path);
            return Arc::default();
        };
        if let Some((modified_ns, size, servers)) = locked(&self.by_file).get(path)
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
        locked(&self.by_file).insert(path.to_owned(), cached);
        servers
    }

    /// Every MCP server a session's files name. `cwd` is the session's folder as this computer writes it.
    #[must_use]
    pub fn configured(&self, cwd: &str, place: Option<&CliPlace>) -> Vec<McpServerDescription> {
        let machine = &self.machine;
        let project = read_record(machine, &machine.join(&[cwd, ".mcp.json"]));
        let mut servers = servers_in(
            project
                .as_ref()
                .and_then(|project| project.get("mcpServers")),
        );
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
        let names: IndexSet<String> = [CLAUDE_IN_CHROME_SERVER.to_owned()]
            .into_iter()
            .chain(browser_server_names(self.configured(cwd, place)))
            .collect();
        names.into_iter().collect()
    }
}
