//! `hook-manager.ts`: the activity plugin OpenCode loads, and the copies of it in a project.
//!
//! OpenCode 1 is told where the app keeps its plugin. OpenCode 2, and an OpenCode 1 on another host, load a copy from
//! the project's `.opencode/plugins`.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::bridge_utils::resolve_plugin_script;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_shared_types::{EventType, SessionIdHookLoadEvidence};

use crate::js;
use crate::spawn::PluginFolders;

/// A plugin that stays JavaScript, because OpenCode loads it.
#[derive(Debug, Clone, Copy)]
pub struct PluginFile {
    /// The file is `<name>.mjs`, and an installed app has it in `plugins/opencode` beside its program.
    pub name: &'static str,
    pub contents: &'static str,
}

pub const OPENCODE_1_PLUGIN: PluginFile = PluginFile {
    name: "kangentic-activity",
    contents: include_str!("../../../../src/main/agent/adapters/opencode/plugin/kangentic-activity.mjs"),
};
pub const OPENCODE_2_PLUGIN: PluginFile = PluginFile {
    name: "kangentic-activity-v2",
    contents: include_str!("../../../../src/main/agent/adapters/opencode/plugin/kangentic-activity-v2.mjs"),
};

/// `OPENCODE_HOOK_EVENTS`: what OpenCode 1's plugin hears, and the event it writes for it.
pub const OPENCODE_HOOK_EVENTS: [(&str, EventType); 5] = [
    ("event:session.created", EventType::SessionStart),
    ("event:session.idle", EventType::Idle),
    ("event:session.error", EventType::Idle),
    ("tool.execute.before", EventType::ToolStart),
    ("tool.execute.after", EventType::ToolEnd),
];

const PLUGIN_FILENAME: &str = "kangentic-activity.js";
/// OpenCode never loaded a file of this name. Earlier builds of the app wrote it.
const LEGACY_PLUGIN_FILENAME: &str = "kangentic-activity.mjs";
/// The first line of a file this app may remove.
const PLUGIN_SENTINEL: &str = "// kangentic-activity";
const V2_PLUGIN_DIRNAME: &str = "kangentic-activity";
const V2_PLUGIN_ENTRY: &str = "index.js";

fn plugins_directory(project_root: &str, platform: Platform) -> String {
    platform.join(&[project_root, ".opencode", "plugins"])
}

/// Whether the file was one of this app's, and is gone.
fn remove_plugin_file(files: &dyn Files, file: &str) -> bool {
    if !files.exists(file) {
        return false;
    }
    let removed = files.read_text(file).and_then(|text| {
        let first_line = text.split('\n').next().unwrap_or_default();
        if !first_line.contains(PLUGIN_SENTINEL) {
            return Ok(false);
        }
        files.remove_file(file).map(|()| true)
    });
    removed.unwrap_or_else(|error| {
        tracing::error!("[opencode-hooks] Failed to remove {file}: {error}");
        false
    })
}

/// A folder with something of the user's in it stays, because this removes only an empty one.
fn remove_empty_plugin_folders(files: &dyn Files, platform: Platform, project_root: &str) {
    let _ = files.remove_directory(&plugins_directory(project_root, platform));
    let _ = files.remove_directory(&platform.join(&[project_root, ".opencode"]));
}

fn remove_open_code_1_plugin(files: &dyn Files, platform: Platform, project_root: &str) -> bool {
    let directory = plugins_directory(project_root, platform);
    let removed = [PLUGIN_FILENAME, LEGACY_PLUGIN_FILENAME]
        .map(|name| remove_plugin_file(files, &platform.join(&[&directory, name])));
    removed.contains(&true)
}

/// `removeLeftoverPlugin(projectRoot)`: takes out the copy an earlier build made for OpenCode 1.
pub fn remove_leftover_plugin(files: &dyn Files, platform: Platform, project_root: &str) {
    if remove_open_code_1_plugin(files, platform, project_root) {
        remove_empty_plugin_folders(files, platform, project_root);
    }
}

/// `packagedPluginScript(openCode2)`: the app's own copy. `None` when it is missing.
#[must_use]
pub fn packaged_plugin_script(
    files: &dyn Files,
    platform: Platform,
    folders: &PluginFolders,
    open_code_2: bool,
) -> Option<String> {
    let plugin = if open_code_2 {
        OPENCODE_2_PLUGIN
    } else {
        OPENCODE_1_PLUGIN
    };
    let script = resolve_plugin_script(
        files,
        platform,
        &folders.program,
        &folders.working,
        "opencode",
        plugin.name,
    );
    if files.exists(&script) {
        return Some(script);
    }
    tracing::warn!("[opencode-hooks] Plugin source not found at {script}; the session runs without it.");
    None
}

const LOAD_MARKER_FILENAME: &str = "opencode-plugin.json";
/// How much earlier than the spawn the plugin's clock may say it was loaded.
pub const LOAD_MARKER_CLOCK_SLACK_MS: i64 = 1_000;
pub const LOAD_MARKER_DISTRO_CLOCK_SLACK_MS: i64 = 30_000;

/// `readPluginLoadEvidence(eventsOutputPath, spawnedAt, clockSlackMs)`: the file the plugin leaves beside the session's
/// events says whether it was loaded, and whether it heard anything. It blocks.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "a time in milliseconds is far below 2^53"
)]
pub fn read_plugin_load_evidence(
    files: &dyn Files,
    platform: Platform,
    events_output_path: &str,
    spawned_at_ms: Option<i64>,
    clock_slack_ms: i64,
) -> SessionIdHookLoadEvidence {
    let session_folder = platform.dirname(events_output_path);
    let text = match files.read_text(&platform.join(&[&session_folder, LOAD_MARKER_FILENAME])) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let folder = files.stat(&session_folder);
            return if folder.is_ok_and(|folder| folder.kind == EntryKind::Directory) {
                SessionIdHookLoadEvidence::None
            } else {
                SessionIdHookLoadEvidence::Unknown
            };
        }
        Err(_) => return SessionIdHookLoadEvidence::Unknown,
    };
    let marker = js::parse_json(&text).unwrap_or_default();
    let Some(setup_at) = js::number(marker.get("setupAt")) else {
        return SessionIdHookLoadEvidence::Unknown;
    };
    if spawned_at_ms.is_some_and(|spawned_at| setup_at.get() < (spawned_at - clock_slack_ms) as f64) {
        // An earlier run of the same session left it.
        return SessionIdHookLoadEvidence::None;
    }
    if js::number(marker.get("firstEventAt")).is_some() {
        SessionIdHookLoadEvidence::Events
    } else {
        SessionIdHookLoadEvidence::Setup
    }
}

/// `buildHooks(projectRoot, openCode2)`: puts a copy of the plugin into the project, and hides it from git. A failure is
/// logged, and the session runs without the plugin.
pub fn build_hooks(
    disk: &dyn Disk,
    platform: Platform,
    folders: &PluginFolders,
    project_root: &str,
    open_code_2: bool,
) {
    let Some(source) = packaged_plugin_script(disk, platform, folders, open_code_2) else {
        return;
    };
    let plugins = plugins_directory(project_root, platform);
    let (directory, entry, exclude_pattern) = if open_code_2 {
        let directory = platform.join(&[&plugins, V2_PLUGIN_DIRNAME]);
        (
            directory,
            V2_PLUGIN_ENTRY,
            ".opencode/plugins/kangentic-activity/",
        )
    } else {
        (
            plugins.clone(),
            PLUGIN_FILENAME,
            ".opencode/plugins/kangentic-activity.js",
        )
    };
    if let Err(error) = disk.create_directories(&directory) {
        tracing::error!("[opencode-hooks] Failed to create {directory}: {error}");
        return;
    }
    remove_plugin_file(disk, &platform.join(&[&plugins, LEGACY_PLUGIN_FILENAME]));
    let file = platform.join(&[&directory, entry]);
    let is_current = match (disk.read(&source), disk.read(&file)) {
        (Ok(ours), Ok(installed)) => ours == installed,
        _ => false,
    };
    if !is_current && let Err(error) = disk.copy(&source, &file) {
        tracing::error!("[opencode-hooks] Failed to copy plugin to {file}: {error}");
    }
    if disk.exists(&file) {
        ensure_local_git_excludes(disk, platform, project_root, &[exclude_pattern]);
    }
}

/// `removeHooks(directory)`: takes out every copy of this app's, and the folders that leaves empty.
pub fn remove_hooks(files: &dyn Files, platform: Platform, directory: &str) {
    let removed_v1 = remove_open_code_1_plugin(files, platform, directory);
    let v2_directory = platform.join(&[&plugins_directory(directory, platform), V2_PLUGIN_DIRNAME]);
    let removed_v2 = remove_plugin_file(files, &platform.join(&[&v2_directory, V2_PLUGIN_ENTRY]));
    if removed_v2 {
        let _ = files.remove_directory(&v2_directory);
    }
    if removed_v1 || removed_v2 {
        remove_empty_plugin_folders(files, platform, directory);
    }
}
