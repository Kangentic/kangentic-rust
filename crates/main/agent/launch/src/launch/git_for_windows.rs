//! Finds the `sh` and `bash` of Git for Windows. A `bash` looked up by name would be the one of WSL.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::{Environment, variable};

use crate::js;

/// The folders that may hold them, best first: beside each `git.exe` of PATH, then where the installer puts
/// them.
pub fn git_for_windows_bin_candidates(
    environment: &Environment,
    path_folders: &[String],
    mut exists: impl FnMut(&str) -> bool,
) -> Vec<String> {
    let windows = Platform::Windows;
    let mut is_git_folder = |folder: &&String| {
        windows.basename(folder).to_lowercase() == "cmd"
            && exists(&windows.join(&[folder, "git.exe"]))
    };
    let on_path = path_folders.iter().filter(&mut is_git_folder);
    let mut candidates: Vec<String> = on_path
        .map(|folder| windows.join(&[&windows.dirname(folder), "bin"]))
        .collect();
    let set = |name| variable(environment, name, windows).filter(|value| !value.is_empty());
    let programs = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"];
    candidates.extend(
        programs
            .into_iter()
            .filter_map(set)
            .map(|root| windows.join(&[root, "Git", "bin"])),
    );
    let of_user = set("LOCALAPPDATA").map(|root| windows.join(&[root, "Programs", "Git", "bin"]));
    candidates.extend(of_user);
    candidates
}

/// How the environment spells PATH.
#[must_use]
pub fn path_key_of(environment: &Environment) -> &str {
    let is_path = |name: &&String| name.to_uppercase() == "PATH";
    environment
        .keys()
        .find(is_path)
        .map_or("Path", String::as_str)
}

/// The folders of a PATH of Windows, where one may stand in quotes.
#[must_use]
pub fn windows_path_folders(path: &str) -> Vec<String> {
    let unquoted = |folder: &str| {
        let folder = js::trim(folder);
        let inside = folder
            .strip_prefix('"')
            .and_then(|folder| folder.strip_suffix('"'));
        inside.unwrap_or(folder).to_owned()
    };
    path.split(';')
        .map(unquoted)
        .filter(|folder| !folder.is_empty())
        .collect()
}

/// A PATH of Windows with one more folder. It goes last, so that everything found before is found where it was.
#[must_use]
pub fn append_path_folder(path: &str, folder: &str) -> String {
    if path.is_empty() {
        folder.to_owned()
    } else {
        format!("{};{folder}", path.trim_end_matches(';'))
    }
}
