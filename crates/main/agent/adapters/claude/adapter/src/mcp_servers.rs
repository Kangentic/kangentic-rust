//! The MCP servers a CLI's own files name.

use indexmap::IndexSet;
use kangentic_agent_common::agent::browser_policy_hook::{
    McpServerDescription, is_browser_automation_server,
};
use kangentic_shared_domain::js::in_property_order;
use serde_json::Value;

use crate::Machine;
use crate::json::{self, Record};

/// The object in a file, when it holds one.
pub(crate) fn read_record(machine: &Machine, path: &str) -> Option<Record> {
    json::parse_record(&machine.disk.read_text(path).ok()?)
}

/// The servers of one `mcpServers`.
pub(crate) fn servers_in(block: Option<&Value>) -> Vec<McpServerDescription> {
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

/// The names of those that drive a browser, each once.
pub(crate) fn browser_server_names(servers: Vec<McpServerDescription>) -> IndexSet<String> {
    let servers = servers.into_iter().filter(is_browser_automation_server);
    servers.map(|server| server.name).collect()
}
