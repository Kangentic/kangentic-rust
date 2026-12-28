//! `project-setup.ts`: keeps what the app writes into a project out of its git.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::git_exclude::{
    remove_local_git_exclude_block, seed_local_git_excludes_once,
};

/// `KANGENTIC_FOLDER_GITIGNORE`
pub const KANGENTIC_FOLDER_GITIGNORE: &str =
    "# Written by Kangentic: this folder is local to this machine.\n*\n";

/// `PROJECT_EXCLUDE_MARKER`
pub const PROJECT_EXCLUDE_MARKER: &str =
    "# kangentic: local project files (added once; delete a line to track that file)";

/// `PROJECT_EXCLUDE_PATTERNS`
pub const PROJECT_EXCLUDE_PATTERNS: [&str; 3] = [
    ".kangentic/",
    ".claude/settings.local.json",
    "kangentic.local.json",
];

fn ignore_kangentic_folder(
    disk: &dyn Disk,
    platform: Platform,
    project_path: &str,
) -> io::Result<()> {
    let folder = platform.join(&[project_path, ".kangentic"]);
    let ignore_file = platform.join(&[&folder, ".gitignore"]);
    let current = disk.read_text(&ignore_file).ok();
    if current.as_deref() == Some(KANGENTIC_FOLDER_GITIGNORE) {
        return Ok(());
    }
    // Not the project's own folder: one that is gone stays gone.
    if !disk.exists(project_path) {
        return Err(io::ErrorKind::NotFound.into());
    }
    disk.create_directories(&folder)?;
    disk.write(&ignore_file, KANGENTIC_FOLDER_GITIGNORE.as_bytes())
}

/// `ensureLocalIgnores`. Neither step stops the project from opening.
pub fn ensure_local_ignores(disk: &dyn Disk, platform: Platform, project_path: &str) {
    if let Err(error) = ignore_kangentic_folder(disk, platform, project_path) {
        tracing::warn!(
            "[PROJECT_OPEN] Could not write .kangentic/.gitignore at {project_path}: {error}"
        );
    }
    // `isGitRepo`
    if !disk.exists(&platform.join(&[project_path, ".git"])) {
        return;
    }
    let seeded = seed_local_git_excludes_once(
        disk,
        platform,
        project_path,
        PROJECT_EXCLUDE_MARKER,
        &PROJECT_EXCLUDE_PATTERNS,
    );
    if let Err(error) = seeded {
        tracing::warn!(
            "[PROJECT_OPEN] Could not update .git/info/exclude at {project_path}: {error}"
        );
    }
}

/// `removeLocalIgnores`
///
/// # Errors
/// When the exclude file is there and cannot be read or written.
pub fn remove_local_ignores(
    files: &dyn Files,
    platform: Platform,
    project_path: &str,
) -> io::Result<()> {
    remove_local_git_exclude_block(
        files,
        platform,
        project_path,
        PROJECT_EXCLUDE_MARKER,
        &PROJECT_EXCLUDE_PATTERNS,
    )
}
