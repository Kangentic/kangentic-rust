//! `mcp-config.ts`: the app's MCP server in a folder's `.grok/config.toml`, between two lines that say whose it is.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WSL_MCP_REQUEST_HEAD, WSL_MCP_TOKEN_ENV,
};
use kangentic_agent_common::files::{Files, is_not_found};
use kangentic_agent_launch::folders::{RewriteOptions, atomic_write_file_with_backup};
use kangentic_agent_launch::hooks::{KANGENTIC_MCP_BRIDGE_SCRIPT_ENV, KangenticMcpServer};
use kangentic_shared_domain::js;

const BLOCK_BEGIN: &str =
    "# BEGIN KANGENTIC MANAGED BLOCK (written by Kangentic; removed automatically)";
const BLOCK_END: &str = "# END KANGENTIC MANAGED BLOCK";
const REWRITE: RewriteOptions<'static> = RewriteOptions {
    backup: false,
    log_tag: "[grok]",
};

/// `GrokMcpBlockKind`: how Grok reaches the app's server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrokMcpBlock {
    Url,
    /// Through the script of a run elsewhere.
    Bridge,
}

impl GrokMcpBlock {
    #[must_use]
    pub const fn for_server(server: &KangenticMcpServer) -> Self {
        match server {
            KangenticMcpServer::Http { .. } => Self::Url,
            KangenticMcpServer::Stdio { .. } => Self::Bridge,
        }
    }

    /// Grok fills in `${...}` from its environment, so neither the address nor the token is in the file.
    fn text(self) -> String {
        let (url, token) = (KANGENTIC_MCP_URL_ENV, KANGENTIC_MCP_TOKEN_ENV);
        let server = match self {
            Self::Url => {
                format!(
                    "url = \"${{{url}}}\"\nheaders = {{ \"X-Kangentic-Token\" = \"${{{token}}}\" }}"
                )
            }
            Self::Bridge => format!(
                "command = \"sh\"\nargs = [\"${{{KANGENTIC_MCP_BRIDGE_SCRIPT_ENV}}}\", \"{WSL_MCP_REQUEST_HEAD}\", \"${{{url}}}\"]\nenv = {{ \"{WSL_MCP_TOKEN_ENV}\" = \"${{{token}}}\" }}"
            ),
        };
        format!("{BLOCK_BEGIN}\n[mcp_servers.kangentic]\n{server}\n{BLOCK_END}\n")
    }
}

/// `configTomlPath(directory)`
#[must_use]
pub fn grok_config_path(platform: Platform, directory: &str) -> String {
    platform.join(&[directory, ".grok", "config.toml"])
}

/// `stripManagedBlock(content)`. As in the original, a block whose last line is missing takes the rest of the file
/// with it.
fn without_managed_block(content: &str) -> String {
    let Some((before, block)) = content.split_once(BLOCK_BEGIN) else {
        return content.to_owned();
    };
    let Some((_, after)) = block.split_once(BLOCK_END) else {
        return before.to_owned();
    };
    let after = after
        .strip_prefix("\r\n")
        .or_else(|| after.strip_prefix('\n'))
        .unwrap_or(after);
    format!("{before}{after}")
}

/// `writeMcpConfig(directory, kind)`. A failure is only logged, and Grok then starts without the app's tools.
pub fn write_grok_mcp_config(
    files: &dyn Files,
    platform: Platform,
    directory: &str,
    block: GrokMcpBlock,
) {
    let path = grok_config_path(platform, directory);
    let base = without_managed_block(&files.read_text(&path).unwrap_or_default());
    let is_whole = base.is_empty() || base.ends_with('\n');
    let separator = if is_whole { "" } else { "\n" };
    if let Err(error) = files.create_directories(&platform.dirname(&path)) {
        tracing::error!("[grok] Failed to write MCP config: {path} {error}");
        return;
    }
    let contents = format!("{base}{separator}{}", block.text());
    atomic_write_file_with_backup(files, &path, &contents, REWRITE);
}

/// `removeMcpConfig(directory)`: takes the block out, and the file with it when nothing else is in it.
pub fn remove_grok_mcp_config(files: &dyn Files, platform: Platform, directory: &str) {
    let path = grok_config_path(platform, directory);
    let Ok(content) = files.read_text(&path) else {
        return;
    };
    if !content.contains(BLOCK_BEGIN) {
        return;
    }
    let remaining = without_managed_block(&content);
    if !js::trim(&remaining).is_empty() {
        atomic_write_file_with_backup(files, &path, &remaining, REWRITE);
        return;
    }
    if let Err(error) = remove_if_there(files, &path) {
        tracing::error!("[grok] Failed to clean up MCP config: {path} {error}");
        return;
    }
    // A folder with something else in it stays.
    let _ = files.remove_directory(&platform.dirname(&path));
}

/// `fs.rmSync(path, { force: true })`
pub(super) fn remove_if_there(files: &dyn Files, path: &str) -> io::Result<()> {
    match files.remove_file(path) {
        Err(error) if is_not_found(&error) => Ok(()),
        result => result,
    }
}
