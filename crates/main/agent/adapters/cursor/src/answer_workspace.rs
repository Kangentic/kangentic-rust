//! The folder Cursor answers questions in: its MCP file, and what a run there may do.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir};
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WSL_MCP_REQUEST_HEAD, WSL_MCP_TOKEN_ENV,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::hooks::{KANGENTIC_MCP_BRIDGE_SCRIPT_ENV, KangenticMcpServer};
use kangentic_shared_domain::js;
use serde_json::{Value, json};

use crate::Machine;

/// The app's MCP server as an entry of Cursor's file. It names variables and no values, so it is the same for every
/// session, and the file holds no secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorMcpEntry {
    /// `CURSOR_KANGENTIC_MCP_ENTRY`: the server's own address.
    Address,
    /// `CURSOR_KANGENTIC_BRIDGE_MCP_ENTRY`: a script that hands requests on, for a place the address does not reach.
    Bridge,
}

impl CursorMcpEntry {
    /// `cursorKangenticMcpEntry(server)`
    #[must_use]
    pub const fn for_server(server: &KangenticMcpServer) -> Self {
        match server {
            KangenticMcpServer::Http { .. } => Self::Address,
            KangenticMcpServer::Stdio { .. } => Self::Bridge,
        }
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        let variable = |name: &str| format!("${{env:{name}}}");
        let (url, token) = (
            variable(KANGENTIC_MCP_URL_ENV),
            variable(KANGENTIC_MCP_TOKEN_ENV),
        );
        match self {
            Self::Address => json!({ "url": url, "headers": { "X-Kangentic-Token": token } }),
            Self::Bridge => json!({
                "command": "sh",
                "args": [variable(KANGENTIC_MCP_BRIDGE_SCRIPT_ENV), WSL_MCP_REQUEST_HEAD, url],
                "env": { WSL_MCP_TOKEN_ENV: token },
            }),
        }
    }
}

fn write_if_changed(
    files: &dyn Files,
    platform: Platform,
    path: &str,
    content: &str,
) -> io::Result<()> {
    if files
        .read_text(path)
        .is_ok_and(|existing| existing == content)
    {
        return Ok(());
    }
    files.create_directories(&platform.dirname(path))?;
    files.write(path, content.as_bytes())
}

/// `writeCursorAnswerWorkspace(answerHome, entry)`
///
/// # Errors
/// When one of the files cannot be written.
pub fn write_cursor_answer_workspace(
    files: &dyn Files,
    platform: Platform,
    answer_home: &str,
    entry: CursorMcpEntry,
) -> io::Result<()> {
    let servers = json!({ "mcpServers": { "kangentic": entry.to_json() } });
    let permissions = json!({
        "permissions": {
            "allow": ["Mcp(kangentic:kangentic_search)"],
            "deny": ["Shell(*)", "Write(**)"],
        },
    });
    for (name, content) in [("mcp.json", servers), ("cli.json", permissions)] {
        let path = platform.join(&[answer_home, ".cursor", name]);
        write_if_changed(files, platform, &path, &js::stringify_pretty(&content))?;
    }
    Ok(())
}

/// `removeCursorChat(chatId, place)`: an answer is no conversation of the user's. What cannot be removed stays.
pub fn remove_cursor_chat(machine: &Machine, chat_id: &str, place: Option<&CliPlace>) {
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    // The id becomes a part of a path that is removed with all in it.
    if chat_id.is_empty() || !chat_id.bytes().all(is_word) {
        return;
    }
    let (disk, platform) = (&*machine.disk, machine.platform);
    let chats = platform.join(&[cli_home_dir(place, &machine.home), ".cursor", "chats"]);
    let workspaces = disk.names_in(&chats).unwrap_or_default().into_iter();
    let mut found = workspaces.map(|workspace| platform.join(&[&chats, &workspace, chat_id]));
    if let Some(chat) = found.find(|chat| disk.exists(chat)) {
        // A chat that stays is only one more in Cursor's list.
        let _ = disk.remove_tree(&chat);
    }
}
