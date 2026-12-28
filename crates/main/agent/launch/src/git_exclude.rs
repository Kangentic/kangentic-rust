//! Keeps the files the app writes into a checkout out of git, through `.git/info/exclude`.
//!
//! That file is never committed, and every worktree of a repository reads the same one. It only hides files git
//! does not track, so a file of the user's own that they committed stays visible.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files, is_not_a_directory, is_not_found};
use kangentic_agent_common::shared::git_file_pointer::git_dir_pointer_in;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecOptions, exec_run_failure_of};

use crate::disk::{Disk, blocking};
use crate::js;

const EXCLUDE_MARKER: &str = "# kangentic: agent runtime files (local ignore, safe to remove)";
/// What every marker starts with, the ones of older versions included.
const EXCLUDE_MARKER_PREFIX: &str = "# kangentic:";

/// The git folder of this checkout: `.git`, or for a worktree the folder its `.git` file names. `None` when
/// `directory` is no checkout, or its `.git` cannot be read.
pub fn resolve_git_dir(
    files: &(impl Files + ?Sized),
    platform: Platform,
    directory: &str,
) -> Option<String> {
    let dot_git = platform.join(&[directory, ".git"]);
    if files.stat(&dot_git).ok()?.kind == EntryKind::Directory {
        return Some(dot_git);
    }
    let text = files.read_text(&dot_git).ok()?;
    git_dir_pointer_in(&text).map(|pointer| platform.resolve(&[directory, pointer]))
}

/// The git folder whose `info/exclude` this checkout reads. All worktrees of a repository share one.
pub fn resolve_git_common_dir(
    files: &(impl Files + ?Sized),
    platform: Platform,
    directory: &str,
) -> Option<String> {
    let git_dir = resolve_git_dir(files, platform, directory)?;
    // Only a worktree has this file. One that cannot be read leaves the worktree's own folder.
    let Ok(pointer) = files.read_text(&platform.join(&[&git_dir, "commondir"])) else {
        return Some(git_dir);
    };
    Some(platform.resolve(&[&git_dir, js::trim(&pointer)]))
}

/// How long git may take to say whether it tracks a file.
const TRACKED_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// How `git ls-files --error-unmatch` ends for a file it does not track.
const UNTRACKED_EXIT_STATUS: i64 = 1;
/// How git ends when it refuses: no repository, or one it does not trust.
const GIT_FATAL_EXIT_STATUS: i64 = 128;

/// Whether there is no `.git` in this folder or in any above it, which is where git looks. `false` when one
/// cannot be ruled out.
fn has_no_git_entry_above(
    files: &(impl Files + ?Sized),
    platform: Platform,
    directory: &str,
) -> bool {
    let mut current = platform.resolve(&[directory]);
    loop {
        match files.link_stat(&platform.join(&[&current, ".git"])) {
            Err(error) if is_not_found(&error) || is_not_a_directory(&error) => {}
            _ => return false,
        }
        let parent = platform.dirname(&current);
        if parent == current {
            return true;
        }
        current = parent;
    }
}

/// What git says about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTracking {
    Tracked,
    Untracked,
    /// Git said nothing about the file: it refused the checkout, took too long or did not start. A caller that
    /// would delete an untracked file keeps this one.
    Unknown,
}

/// Asks git whether it tracks a file, whose path in the checkout has forward slashes.
pub async fn read_file_tracking<Files_: Files + ?Sized + 'static>(
    off_main: &OffMain,
    files: &Arc<Files_>,
    platform: Platform,
    cwd: &str,
    relative_path: &str,
) -> FileTracking {
    let arguments = ["ls-files", "--error-unmatch", "--", relative_path].map(str::to_owned);
    let options = ExecOptions {
        cwd: Some(cwd.to_owned()),
        timeout: Some(TRACKED_CHECK_TIMEOUT),
        windows_hide: true,
        ..ExecOptions::default()
    };
    let Err(error) = off_main.exec_file_async("git", &arguments, options).await else {
        return FileTracking::Tracked;
    };
    let cwd = cwd.to_owned();
    match exec_run_failure_of(&error).exit_code {
        Some(UNTRACKED_EXIT_STATUS) => FileTracking::Untracked,
        // A folder outside any repository tracks nothing. In one, git refused to answer.
        Some(GIT_FATAL_EXIT_STATUS)
            if blocking(files, move |files| {
                has_no_git_entry_above(files, platform, &cwd)
            })
            .await =>
        {
            FileTracking::Untracked
        }
        _ => FileTracking::Unknown,
    }
}

/// The folder whose settings file a session's own settings start from, for an agent that takes no settings on its
/// command line, so the app writes them over the file in `cwd`.
///
/// A worktree's file that git tracks belongs to the branch, and starting from the project's would put that one
/// into the branch. One git does not track is what an earlier session wrote, so the project's is the better
/// start. Without a sure answer the worktree keeps its own.
pub fn settings_base_directory<'a>(
    files: &(impl Files + ?Sized),
    platform: Platform,
    cwd: &'a str,
    project_root: &'a str,
    settings_folder: &str,
    tracking: Option<FileTracking>,
) -> &'a str {
    let is_untracked = tracking == Some(FileTracking::Untracked);
    if cwd == project_root
        || is_untracked
        || !files.exists(&settings_file(platform, cwd, settings_folder))
    {
        project_root
    } else {
        cwd
    }
}

fn settings_file(platform: Platform, folder: &str, settings_folder: &str) -> String {
    platform.join(&[folder, settings_folder, "settings.json"])
}

/// What git said about the settings file of each folder. An adapter asks before it builds a command, and reads
/// the answer while it builds it.
pub struct SettingsTrackingLedger {
    off_main: Arc<OffMain>,
    disk: Arc<dyn Disk>,
    platform: Platform,
    settings_folder: String,
    answers: Mutex<HashMap<String, FileTracking>>,
}

impl SettingsTrackingLedger {
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        disk: Arc<dyn Disk>,
        platform: Platform,
        settings_folder: impl Into<String>,
    ) -> Self {
        Self {
            off_main,
            disk,
            platform,
            settings_folder: settings_folder.into(),
            answers: Mutex::default(),
        }
    }

    /// Asks git about the settings file in `cwd`, when there is one.
    pub async fn refresh(&self, cwd: &str) {
        let path = settings_file(self.platform, cwd, &self.settings_folder);
        if !blocking(&self.disk, move |disk| disk.exists(&path)).await {
            self.answers().remove(cwd);
            return;
        }
        // Git takes forward slashes on every platform.
        let relative_path = format!("{}/settings.json", self.settings_folder);
        let tracking = read_file_tracking(
            &self.off_main,
            &self.disk,
            self.platform,
            cwd,
            &relative_path,
        )
        .await;
        self.answers().insert(cwd.to_owned(), tracking);
    }

    /// [`settings_base_directory`], from what git last said.
    pub fn base_directory<'a>(&self, cwd: &'a str, project_root: &'a str) -> &'a str {
        let tracking = self.answers().get(cwd).copied();
        settings_base_directory(
            &*self.disk,
            self.platform,
            cwd,
            project_root,
            &self.settings_folder,
            tracking,
        )
    }

    fn answers(&self) -> std::sync::MutexGuard<'_, HashMap<String, FileTracking>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Held from the read of an exclude file to its write. All worktrees of a repository share the file, and two
/// sessions that start at once would both add the same lines.
fn editing() -> MutexGuard<'static, ()> {
    static EDITING: Mutex<()> = Mutex::new(());
    EDITING.lock().unwrap_or_else(PoisonError::into_inner)
}

struct ExcludeFile {
    path: String,
    /// Empty when there is no file yet.
    content: String,
}

/// `None` when `directory` is no checkout. A file that is there and cannot be read is an error, so that nobody
/// takes it for an empty one.
fn read_exclude_file(
    files: &(impl Files + ?Sized),
    platform: Platform,
    directory: &str,
) -> io::Result<Option<ExcludeFile>> {
    let Some(common_dir) = resolve_git_common_dir(files, platform, directory) else {
        return Ok(None);
    };
    let path = platform.join(&[&common_dir, "info", "exclude"]);
    let content = match files.read_text(&path) {
        Err(error) if is_not_found(&error) => String::new(),
        read => read?,
    };
    Ok(Some(ExcludeFile { path, content }))
}

fn append_exclude_lines(
    disk: &(impl Disk + ?Sized),
    platform: Platform,
    file: &ExcludeFile,
    lines: &[&str],
) -> io::Result<()> {
    disk.create_directories(&platform.dirname(&file.path))?;
    let needs_newline = !file.content.is_empty() && !file.content.ends_with('\n');
    let start = if needs_newline { "\n" } else { "" };
    disk.append(
        &file.path,
        format!("{start}{}\n", lines.join("\n")).as_bytes(),
    )
}

/// Hides the files these patterns name. The ones already in the file stay as they are. When it fails the files
/// only stay visible in git, so it is logged and nothing more.
pub fn ensure_local_git_excludes(
    disk: &(impl Disk + ?Sized),
    platform: Platform,
    directory: &str,
    patterns: &[&str],
) {
    let seed = || {
        let _editing = editing();
        let Some(file) = read_exclude_file(disk, platform, directory)? else {
            return Ok(());
        };
        let there: HashSet<&str> = file.content.split('\n').map(js::trim).collect();
        let mut lines: Vec<&str> = patterns
            .iter()
            .copied()
            .filter(|pattern| !there.contains(pattern))
            .collect();
        if lines.is_empty() {
            return Ok(());
        }
        if !there
            .iter()
            .any(|line| line.starts_with(EXCLUDE_MARKER_PREFIX))
        {
            lines.insert(0, EXCLUDE_MARKER);
        }
        append_exclude_lines(disk, platform, &file, &lines)
    };
    if let Err(error) = seed() {
        tracing::error!("[git-exclude] Failed to seed .git/info/exclude {error}");
    }
}

/// Writes a block of patterns under its own marker, once: while the marker is there, a pattern the user deleted
/// stays deleted.
///
/// # Errors
/// When the exclude file cannot be read or written.
pub fn seed_local_git_excludes_once(
    disk: &(impl Disk + ?Sized),
    platform: Platform,
    directory: &str,
    marker: &str,
    patterns: &[&str],
) -> io::Result<()> {
    let _editing = editing();
    let Some(file) = read_exclude_file(disk, platform, directory)? else {
        return Ok(());
    };
    if file
        .content
        .split('\n')
        .any(|line| js::trim(line) == marker)
    {
        return Ok(());
    }
    append_exclude_lines(disk, platform, &file, &[&[marker], patterns].concat())
}

/// Takes the block of [`seed_local_git_excludes_once`] out again: each marker, and the patterns right after it.
/// The same pattern anywhere else is not from that block, and stays.
///
/// # Errors
/// When the exclude file cannot be read or written.
pub fn remove_local_git_exclude_block(
    files: &(impl Files + ?Sized),
    platform: Platform,
    directory: &str,
    marker: &str,
    patterns: &[&str],
) -> io::Result<()> {
    let _editing = editing();
    let Some(file) = read_exclude_file(files, platform, directory)? else {
        return Ok(());
    };
    let mut kept: Vec<&str> = Vec::new();
    let mut in_block = false;
    for line in file.content.split('\n') {
        let trimmed = js::trim(line);
        in_block = trimmed == marker || in_block && patterns.contains(&trimmed);
        if !in_block {
            kept.push(line);
        }
    }
    let kept = kept.join("\n");
    if kept == file.content {
        return Ok(());
    }
    files.write(&file.path, kept.as_bytes())
}
