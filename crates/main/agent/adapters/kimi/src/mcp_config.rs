//! The app's MCP server in `.kimi-code/mcp.json` of a project, which every session of the folder shares.
//!
//! The original can write the server's address when no node runs the relay. The relay always runs here, so that
//! entry is gone.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WslHookCopyError, prepare_wsl_hook_transport,
};
use kangentic_agent_common::files::{EntryKind, Files, is_not_found};
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_agent_launch::hooks::{KangenticMcpRelay, kangentic_mcp_relay};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use serde_json::{Map, Value, json};

const PROJECT_MCP_FOLDER: &str = ".kimi-code";
const PROJECT_MCP_FILE: &str = "mcp.json";
/// The name of the app's server in the file.
const SERVER: &str = "kangentic";

/// The script a session in a distro or on a host starts its relay through, in the project's `.kangentic`.
pub const KIMI_WSL_HOOK_COPY_NAME: &str = "kimi-wsl-hook.sh";

/// Why the app's server could not be put into the project.
#[derive(Debug, thiserror::Error)]
pub enum KimiMcpError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    HookCopy(#[from] WslHookCopyError),
}

enum ProjectMcpConfig {
    Absent,
    Usable {
        config: Map<String, Value>,
        servers: Map<String, Value>,
    },
    Unusable,
}

fn config_path_of(directory: &str, platform: Platform) -> String {
    platform.join(&[directory, PROJECT_MCP_FOLDER, PROJECT_MCP_FILE])
}

fn read_config(files: &dyn Files, platform: Platform, path: &str) -> ProjectMcpConfig {
    let text = match files.read_text(path) {
        Ok(text) => text,
        // Windows also says that nothing is there when the folder is a file.
        Err(error) if is_not_found(&error) => {
            let folder = files.stat(&platform.dirname(path));
            return if folder.is_ok_and(|folder| folder.kind == EntryKind::File) {
                ProjectMcpConfig::Unusable
            } else {
                ProjectMcpConfig::Absent
            };
        }
        Err(_) => return ProjectMcpConfig::Unusable,
    };
    // Half an emoji is refused here, unlike in the original, because writing the file back would lose it.
    let Ok(Value::Object(config)) = serde_json::from_str(&text) else {
        return ProjectMcpConfig::Unusable;
    };
    let servers = match config.get("mcpServers") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(servers)) => servers.clone(),
        Some(_) => return ProjectMcpConfig::Unusable,
    };
    ProjectMcpConfig::Usable { config, servers }
}

/// `kimiKangenticMcpEntry(input)`: the app's relay, and what a session elsewhere needs to reach it.
pub(super) fn kimi_kangentic_mcp_entry(
    disk: &dyn Disk,
    platform: Platform,
    hook: &AgentHook,
    place: Option<&CliPlace>,
    working_directory: &str,
    session_directory: &str,
) -> Result<KangenticMcpRelay, KimiMcpError> {
    if place.is_some() {
        prepare_wsl_hook_transport(disk, session_directory, platform)?;
        ensure_local_git_excludes(disk, platform, working_directory, &[".kangentic/"]);
    }
    let copy_name = KIMI_WSL_HOOK_COPY_NAME;
    let relay = kangentic_mcp_relay(disk, platform, hook, place, working_directory, copy_name)?;
    Ok(relay)
}

/// `writeKimiProjectMcpConfig(directory, entry)`. False when the file is not one the app can add to.
///
/// # Errors
/// When the file cannot be written.
pub fn write_kimi_project_mcp_config(
    disk: &dyn Disk,
    platform: Platform,
    directory: &str,
    relay: &KangenticMcpRelay,
) -> io::Result<bool> {
    let path = config_path_of(directory, platform);
    let entry = json!({ "command": relay.command, "args": relay.args });
    let (mut config, mut servers) = match read_config(disk, platform, &path) {
        ProjectMcpConfig::Unusable => {
            tracing::warn!(
                "[kimi] Left {path} as it is: it is not JSON Kangentic can merge its server into."
            );
            return Ok(false);
        }
        ProjectMcpConfig::Usable { config, servers } => (config, servers),
        ProjectMcpConfig::Absent => {
            ensure_local_git_excludes(disk, platform, directory, &[".kimi-code/mcp.json"]);
            (Map::new(), Map::new())
        }
    };
    // As text, because an entry whose keys stand in another order is written again.
    let current = servers.get(SERVER).map(js::stringify);
    if current == Some(js::stringify(&entry)) {
        return Ok(true);
    }
    servers.insert(SERVER.to_owned(), entry);
    config.insert("mcpServers".to_owned(), Value::Object(servers));
    disk.create_directories(&platform.dirname(&path))?;
    disk.write(
        &path,
        js::stringify_pretty(&Value::Object(config)).as_bytes(),
    )?;
    Ok(true)
}

/// `kimiProjectMcpConfigProblem(directory)`: why sessions of the folder go without the app's tools.
#[must_use]
pub fn kimi_project_mcp_config_problem(
    files: &dyn Files,
    platform: Platform,
    directory: &str,
) -> Option<String> {
    let path = config_path_of(directory, platform);
    let is_unusable = matches!(
        read_config(files, platform, &path),
        ProjectMcpConfig::Unusable
    );
    is_unusable.then(|| {
        t!(
            "{configPath} is not JSON Kangentic can add its server to",
            configPath = path
        )
    })
}

/// `removeKimiProjectMcpConfig(directory)`: takes the app's server out, and the file when nothing else is in it.
pub fn remove_kimi_project_mcp_config(files: &dyn Files, platform: Platform, directory: &str) {
    let path = config_path_of(directory, platform);
    let ProjectMcpConfig::Usable {
        mut config,
        mut servers,
    } = read_config(files, platform, &path)
    else {
        return;
    };
    if servers.shift_remove(SERVER).is_none() {
        return;
    }
    if servers.is_empty() {
        config.shift_remove("mcpServers");
    } else {
        config.insert("mcpServers".to_owned(), Value::Object(servers));
    }
    let cleaned = if config.is_empty() {
        files.remove_file(&path).or_else(|error| {
            let is_gone = is_not_found(&error);
            if is_gone { Ok(()) } else { Err(error) }
        })
    } else {
        files.write(
            &path,
            js::stringify_pretty(&Value::Object(config)).as_bytes(),
        )
    };
    if let Err(error) = cleaned {
        tracing::error!("[kimi] Failed to clean up MCP config: {path} {error}");
    }
}
