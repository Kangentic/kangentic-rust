//! `repository-root.ts`: the repository Claude decides a folder's trust by.

use std::io;

use kangentic_agent_common::files::{EntryKind, is_not_found};
use kangentic_agent_common::shared::git_file_pointer::git_dir_pointer_in;
use kangentic_agent_common::shared::path_containment::is_lexically_inside;
use kangentic_shared_domain::js;

use crate::Machine;

use super::physical_path::physical_path;

/// The folder that holds `.git`, and for a linked worktree the main checkout. Read from files alone, so no git runs.
///
/// `None` where Claude knows no such root, or one the app must not trust: a folder in no repository, one behind a
/// linked `.git`, a worktree of a bare repository, a `.git` that cannot be read or names a folder that is not
/// here, and a root that is one of `homes_never_trusted` or holds one. That last would trust everything in the home.
#[must_use]
pub fn claude_repository_root(
    machine: &Machine,
    directory: &str,
    homes_never_trusted: &[String],
) -> Option<String> {
    let platform = machine.platform;
    let root = repository_root_of(machine, platform.resolve(&[directory]))?;
    let physical_root = physical_path(machine, &root);
    let holds_a_home = homes_never_trusted.iter().any(|home| {
        let home = physical_path(machine, &platform.resolve(&[home]));
        is_lexically_inside(&home, &physical_root, platform)
    });
    (!holds_a_home).then_some(root)
}

fn repository_root_of(machine: &Machine, start: String) -> Option<String> {
    let mut directory = start;
    loop {
        let dot_git = machine.join(&[&directory, ".git"]);
        match machine.disk.link_stat(&dot_git).map(|stat| stat.kind) {
            Ok(EntryKind::Link) => return None,
            Ok(EntryKind::Directory) => return Some(directory),
            Ok(EntryKind::File) => {
                return root_from_git_file(machine, &directory, &dot_git).ok()?;
            }
            Ok(EntryKind::Other) => {}
            Err(error) if is_not_found(&error) => {}
            Err(_) => return None,
        }
        let parent = machine.platform.dirname(&directory);
        if parent == directory {
            return None;
        }
        directory = parent;
    }
}

/// The main checkout for a linked worktree, and otherwise the folder of the `.git` file.
fn root_from_git_file(
    machine: &Machine,
    directory: &str,
    dot_git: &str,
) -> io::Result<Option<String>> {
    let (disk, platform) = (&machine.disk, machine.platform);
    let text = disk.read_text(dot_git)?;
    let Some(pointer) = git_dir_pointer_in(&text) else {
        return Ok(None);
    };
    let git_directory = platform.resolve(&[directory, pointer]);
    let line = match disk.read_text(&machine.join(&[&git_directory, "commondir"])) {
        // A submodule, or a git folder that sits apart.
        Err(error) if is_not_found(&error) => {
            let is_folder = disk.stat(&git_directory)?.kind == EntryKind::Directory;
            return Ok(is_folder.then(|| directory.to_owned()));
        }
        read => read?,
    };
    let common_directory = platform.resolve(&[&git_directory, js::trim(&line)]);
    let is_dot_git = platform.basename(&common_directory) == ".git";
    Ok(is_dot_git.then(|| platform.dirname(&common_directory)))
}
