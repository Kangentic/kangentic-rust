//! `project-relocation.ts`: what Grok saved about a project that moved.

use std::io;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_cursor::cursor_project_slug;
use kangentic_agent_launch::folders::{
    RelocationPathPair, RewriteOptions, atomic_write_file_with_backup, collect_relocation_pairs,
    rename_or_merge_directory,
};
use kangentic_shared_domain::js;

use super::session_paths::{grok_home_directory, grok_sessions_directory_name};
use super::trust::{normalize_for_compare, trust_store_path};
use crate::Machine;
use crate::disk::names_in;

/// `migrateGrokProjectData(oldProjectPath, newProjectPath)`: only for a Grok on this computer, as in the original.
///
/// The app calls it through `GrokTrust::migrate_project`, because both write the file of trusted folders.
pub fn migrate_grok_project_data(machine: &Machine, old_path: &str, new_path: &str) {
    let mover = Mover {
        machine,
        home: grok_home_directory(machine, None),
    };
    let pairs = collect_relocation_pairs(&*machine.disk, machine.platform, old_path, new_path, &[]);
    for pair in &pairs {
        let old = &pair.old_absolute;
        if let Err(error) = mover.move_sessions(pair) {
            tracing::warn!("[GROK_RELOCATE] Failed to migrate sessions for {old}: {error}");
        }
        if let Err(error) = mover.move_agent_host_transcripts(pair) {
            tracing::warn!(
                "[GROK_RELOCATE] Failed to migrate agent-host transcripts for {old}: {error}"
            );
        }
    }
    mover.rewrite_trusted_folders(&pairs);
}

struct Mover<'a> {
    machine: &'a Machine,
    home: String,
}

impl Mover<'_> {
    fn path(&self, parts: &[&str]) -> String {
        self.machine
            .platform
            .join(&[&[self.home.as_str()], parts].concat())
    }

    /// `pathsEqual(a, b)`
    fn is_same_folder(&self, left: &str, right: &str) -> bool {
        let compared = |path| normalize_for_compare(path, None, self.machine.platform);
        compared(left) == compared(right)
    }

    fn move_folder(&self, from: &str, to: &str) -> io::Result<()> {
        rename_or_merge_directory(&*self.machine.disk, self.machine.platform, from, to)
    }

    fn move_sessions(&self, pair: &RelocationPathPair) -> io::Result<()> {
        let new_name = grok_sessions_directory_name(self.machine, &pair.new_absolute, None);
        let new = self.path(&["sessions", &new_name]);
        self.move_folder(&self.sessions_of(&pair.old_absolute), &new)
    }

    /// `findSessionsDirForCwd(sessionsRoot, cwd)`: by its name, or by the folder another spelling of it names.
    fn sessions_of(&self, cwd: &str) -> String {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let exact = self.path(&[
            "sessions",
            &grok_sessions_directory_name(self.machine, cwd, None),
        ]);
        if disk.exists(&exact) {
            return exact;
        }
        let names = names_in(disk, platform, &self.path(&["sessions"])).unwrap_or_default();
        let is_of_cwd = |name: &&String| {
            js::decode_uri_component(name).is_some_and(|folder| self.is_same_folder(&folder, cwd))
        };
        let found = names.iter().find(is_of_cwd);
        found.map_or(exact, |name| self.path(&["sessions", name]))
    }

    fn move_agent_host_transcripts(&self, pair: &RelocationPathPair) -> io::Result<()> {
        let project =
            |path: &str| self.path(&["agent-host", "projects", &cursor_project_slug(path)]);
        let (old, new) = (project(&pair.old_absolute), project(&pair.new_absolute));
        if self.machine.disk.exists(&new) {
            // A merge moves whole folders, so the conversations of both are put together first.
            let transcripts =
                |folder: &str| self.machine.platform.join(&[folder, "agent-transcripts"]);
            self.move_folder(&transcripts(&old), &transcripts(&new))?;
        }
        self.move_folder(&old, &new)
    }

    /// `rewriteTrustedFolderPaths(pairs)`: the names of the tables, and nothing else of the file.
    fn rewrite_trusted_folders(&self, pairs: &[RelocationPathPair]) {
        static HEADER: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(r#"^(\s*\[folders\.)(?:'([^']+)'|"([^"]+)")(\]\s*)$"#, "")
        });
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let path = trust_store_path(self.machine, None);
        let Ok(content) = disk.read_text(&path) else {
            return;
        };
        let moved = |line: &str| {
            let header = HEADER.captures(line)?;
            let part = |group| header.get(group).map(|part| part.as_str());
            let folder = part(2).or_else(|| part(3))?;
            let mut pairs = pairs.iter();
            let pair = pairs.find(|pair| self.is_same_folder(folder, &pair.old_absolute))?;
            // The table's name is in single quotes, which cannot hold one.
            if pair.new_absolute.contains('\'') {
                return None;
            }
            let new = platform.resolve(&[&pair.new_absolute]);
            Some(format!("{}'{new}'{}", part(1)?, part(4)?))
        };
        let mut has_moved = false;
        let mut rewritten = Vec::new();
        for line in content.split('\n') {
            let moved = moved(line);
            has_moved |= moved.is_some();
            rewritten.push(moved.unwrap_or_else(|| line.to_owned()));
        }
        if has_moved {
            let options = RewriteOptions {
                log_tag: "[GROK_RELOCATE]",
                ..RewriteOptions::default()
            };
            atomic_write_file_with_backup(disk, &path, &rewritten.join("\n"), options);
        }
    }
}
