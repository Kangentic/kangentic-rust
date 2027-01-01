//! The hook that keeps a Design agent to its drawings.
//!
//! Its tools that change files may write in its drawing folder and in the temp folder, where agents keep scratch
//! files. Only a Design agent gets the hook. It watches those tools, so a shell command gets past it.

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_path_for_target};
use kangentic_agent_common::agent::hooks::hook_utils::{
    AgentHook, DESIGN_EDIT_SAVE_TOOL, HookCommandError, HookScript, HookShell, encode_hook_spec,
};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::paths::to_forward_slash;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How the CLI writes paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PathStyle {
    Win32,
    Posix,
}

/// What the hook has to know about its CLI and its session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignEditHookSpec {
    /// The payload's key with the tool's name.
    pub tool_field: String,
    /// The one with the tool's arguments.
    pub input_field: String,
    /// The one with the folder a relative path is in.
    pub cwd_field: String,
    /// Each watched tool, with the argument that names its file.
    pub tools: IndexMap<String, String>,
    /// Where it may write, as the CLI sees the folders.
    pub folders: Vec<String>,
    pub path_style: PathStyle,
    /// What the hook prints to refuse.
    pub reply: Value,
}

/// A tool of a CLI that changes files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeTool {
    pub tool: String,
    /// Its argument that names the file.
    pub path_field: String,
}

/// What a refused call is told.
#[must_use]
pub fn design_edit_deny_text(drawing_folder: &str) -> String {
    format!(
        "You only draw. Write the drawing in {drawing_folder}, then save it with {DESIGN_EDIT_SAVE_TOOL}."
    )
}

/// This computer's temp folders, each with every name a CLI may know it by: macOS keeps them behind links, and
/// Windows may write the user's in its short form.
fn local_temp_folders(
    files: &dyn Files,
    platform: Platform,
    temp_directory: &str,
) -> Vec<Vec<String>> {
    let system = (!platform.is_windows()).then_some("/tmp");
    let folders = [temp_directory].into_iter().chain(system);
    let names_of = |folder: &str| {
        let mut names = vec![folder.to_owned()];
        // One that is missing holds no scratch files.
        let real = files.real_path(folder).ok();
        names.extend(real.filter(|real| real != folder));
        names
    };
    folders.map(names_of).collect()
}

fn is_under(platform: Platform, folder: &str, child: &str) -> bool {
    let relative = platform.relative(folder, child);
    // A name that only starts with two dots is inside.
    let is_outside =
        relative == ".." || relative.starts_with(&format!("..{}", platform.separator()));
    !is_outside && !platform.is_absolute(&relative)
}

/// What [`design_edit_spec`] is made from.
#[derive(Debug, Clone, Copy)]
pub struct DesignEditInput<'a> {
    /// Where the agent draws, as this computer writes the folders. The first is the one a refusal names.
    pub edit_folders: &'a [String],
    pub file_change_tools: &'a [FileChangeTool],
    /// Where the CLI runs when that is not this computer.
    pub place: Option<&'a CliPlace>,
    /// `os.tmpdir()`
    pub temp_directory: &'a str,
}

/// What the hook of a Design agent has to know. `reply` puts the text of a refusal into what the CLI reads as one.
pub fn design_edit_spec(
    files: &dyn Files,
    platform: Platform,
    input: DesignEditInput<'_>,
    reply: impl FnOnce(&str) -> Value,
) -> DesignEditHookSpec {
    let place = input.place;
    let drawing_folders: Vec<String> = input
        .edit_folders
        .iter()
        .map(|folder| cli_path_for_target(folder, place, platform))
        .collect();
    // A project kept in the temp folder would else be open to every edit. The hook compares names, so a temp
    // folder that holds the drawings goes with all its names.
    let mut temp_folders: Vec<String> = Vec::new();
    if place.is_some() {
        let holds_drawings = drawing_folders
            .iter()
            .any(|folder| folder.starts_with("/tmp/"));
        temp_folders.extend((!holds_drawings).then(|| "/tmp".to_owned()));
    } else {
        let holds_drawings = |names: &Vec<String>| {
            names.iter().any(|temp| {
                let mut drawings = input.edit_folders.iter();
                drawings.any(|folder| is_under(platform, temp, folder))
            })
        };
        let folders = local_temp_folders(files, platform, input.temp_directory);
        for name in folders
            .iter()
            .filter(|names| !holds_drawings(names))
            .flatten()
        {
            let name = to_forward_slash(name);
            if !temp_folders.contains(&name) {
                temp_folders.push(name);
            }
        }
    }
    let refusal =
        design_edit_deny_text(drawing_folders.first().map_or("undefined", String::as_str));
    let tools = input.file_change_tools.iter();
    DesignEditHookSpec {
        tool_field: "tool_name".to_owned(),
        input_field: "tool_input".to_owned(),
        cwd_field: "cwd".to_owned(),
        tools: tools
            .map(|change| (change.tool.clone(), change.path_field.clone()))
            .collect(),
        folders: [drawing_folders, temp_folders].concat(),
        path_style: if place.is_none() && platform.is_windows() {
            PathStyle::Win32
        } else {
            PathStyle::Posix
        },
        reply: reply(&refusal),
    }
}

/// A hook matcher for the watched tools.
#[must_use]
pub fn design_edit_matcher(tools: &IndexMap<String, String>) -> String {
    tools
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("|")
}

/// The hook's command.
///
/// # Errors
/// When the shell cannot carry the program's path.
pub fn design_edit_command(
    hook: &AgentHook,
    windows_shell: HookShell,
    spec: &DesignEditHookSpec,
) -> Result<String, HookCommandError> {
    hook.command(
        windows_shell,
        HookScript::DesignEdit,
        &[encode_hook_spec(spec)],
    )
}
