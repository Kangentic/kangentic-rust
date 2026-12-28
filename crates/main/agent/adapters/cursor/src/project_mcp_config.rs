//! The app's MCP server in `.cursor/mcp.json` of a project, which every session of the folder shares.

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_shared_domain::js;

use super::answer_workspace::CursorMcpEntry;
use super::project_file::{self, ProjectFile, path_of};
use crate::json::Record;

const FILE: &str = "mcp.json";
const SERVERS: &str = "mcpServers";
/// The name of the app's server in the file.
const SERVER: &str = "kangentic";

/// `writeCursorProjectMcpConfig(directory, entry)`. False when the entry is not there afterwards.
pub fn write_cursor_project_mcp_config(
    disk: &dyn Disk,
    platform: Platform,
    directory: &str,
    entry: CursorMcpEntry,
) -> bool {
    let path = path_of(directory, FILE, platform);
    let entry = entry.to_json();
    let (mut config, mut servers, is_new) = match project_file::read(disk, &path, SERVERS) {
        ProjectFile::Unusable => {
            tracing::warn!(
                "[cursor] Left {path} as it is: it is not JSON Kangentic can merge its server into."
            );
            return false;
        }
        ProjectFile::Usable { config, part } => (config, part, false),
        ProjectFile::Absent => (Record::new(), Record::new(), true),
    };
    // As text, because an entry whose keys stand in another order is written again.
    if servers.get(SERVER).map(js::stringify) == Some(js::stringify(&entry)) {
        return true;
    }
    servers.insert(SERVER.to_owned(), entry);
    project_file::put_back(&mut config, SERVERS, servers);
    let written = disk.create_directories(&platform.dirname(&path));
    if let Err(error) = written.and_then(|()| project_file::write(disk, &path, config)) {
        tracing::error!("[cursor] Failed to write MCP config: {path} {error}");
        return false;
    }
    if is_new {
        ensure_local_git_excludes(disk, platform, directory, &[".cursor/mcp.json"]);
    }
    true
}

/// `cursorProjectMcpConfigProblem(directory)`: the path of a file the app cannot add to.
#[must_use]
pub fn cursor_project_mcp_config_problem(
    files: &dyn Files,
    platform: Platform,
    directory: &str,
) -> Option<String> {
    let path = path_of(directory, FILE, platform);
    let is_unusable = matches!(
        project_file::read(files, &path, SERVERS),
        ProjectFile::Unusable
    );
    is_unusable.then_some(path)
}

/// `removeCursorProjectMcpConfig(directory)`: takes the app's server out, and the file when nothing else is in it.
pub fn remove_cursor_project_mcp_config(files: &dyn Files, platform: Platform, directory: &str) {
    let path = path_of(directory, FILE, platform);
    let ProjectFile::Usable {
        mut config,
        part: mut servers,
    } = project_file::read(files, &path, SERVERS)
    else {
        return;
    };
    if servers.shift_remove(SERVER).is_none() {
        return;
    }
    project_file::put_back(&mut config, SERVERS, servers);
    let cleaned = if config.is_empty() {
        project_file::remove(files, &path)
    } else {
        project_file::write(files, &path, config)
    };
    if let Err(error) = cleaned {
        tracing::error!("[cursor] Failed to clean up MCP config: {path} {error}");
    }
}
