//! `trust-manager.ts`: the folders Grok trusts, in `trusted_folders.toml`.
//!
//! The file is the user's, so it is read and changed line by line. That keeps their comments and their order.

use std::sync::{LazyLock, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_path_for_target};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::folders::{RewriteOptions, atomic_write_file_with_backup};
use kangentic_shared_domain::js;

use super::relocation::migrate_grok_project_data;
use super::session_paths::grok_home_directory;
use crate::{Machine, lock};

/// Grok's file of trusted folders, which one caller at a time changes, a project that moves included. The app has one.
pub struct GrokTrust {
    machine: Machine,
    /// `withTrustStoreLock`
    changing: Mutex<()>,
}

/// `trustStorePath(place)`
pub(super) fn trust_store_path(machine: &Machine, place: Option<&CliPlace>) -> String {
    let home = grok_home_directory(machine, place);
    machine.platform.join(&[&home, "trusted_folders.toml"])
}

/// `normalizeForCompare(rawPath, place)`: one spelling for all that name the same folder.
#[must_use]
pub fn normalize_for_compare(
    raw_path: &str,
    place: Option<&CliPlace>,
    platform: Platform,
) -> String {
    if place.is_some() {
        return raw_path.trim_end_matches('/').to_owned();
    }
    let resolved = platform.resolve(&[raw_path]).replace('\\', "/");
    let folder = resolved.trim_end_matches('/');
    if platform.is_windows() {
        folder.to_lowercase()
    } else {
        folder.to_owned()
    }
}

/// `parseHeaderLine(line)`: the folder a table is about.
fn folder_of_header(line: &str) -> Option<&str> {
    static HEADER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"^\s*\[folders\.(?:'([^']+)'|"([^"]+)")\]\s*$"#, ""));
    let header = HEADER.captures(line)?;
    header
        .get(1)
        .or_else(|| header.get(2))
        .map(|folder| folder.as_str())
}

fn starts_a_table(line: &str) -> bool {
    js::trim_start(line).starts_with('[')
}

/// What the file says about a folder.
struct TrustEntry<'text> {
    folder: &'text str,
    trusted: Option<bool>,
}

/// `parseTrustEntries(lines)`
fn trust_entries(content: &str) -> Vec<TrustEntry<'_>> {
    static TRUSTED: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^\s*trusted\s*=\s*(true|false)\s*$", ""));
    let mut entries: Vec<TrustEntry<'_>> = Vec::new();
    let mut is_in_entry = false;
    for line in content.split('\n') {
        if let Some(folder) = folder_of_header(line) {
            entries.push(TrustEntry {
                folder,
                trusted: None,
            });
            is_in_entry = true;
        } else if starts_a_table(line) {
            is_in_entry = false;
        } else if let Some(entry) = entries.last_mut().filter(|_| is_in_entry)
            && let Some(answer) = TRUSTED.group(line, 1)
        {
            entry.trusted = Some(answer == "true");
        }
    }
    entries
}

/// `decisionFor(entries, target, place)`: what the nearest folder with an answer says, this one included.
fn decision_for(
    entries: &[TrustEntry<'_>],
    target: &str,
    place: Option<&CliPlace>,
    platform: Platform,
) -> Option<bool> {
    let target = normalize_for_compare(target, place, platform);
    let mut nearest: Option<(usize, bool)> = None;
    for entry in entries {
        let Some(trusted) = entry.trusted else {
            continue;
        };
        let folder = normalize_for_compare(entry.folder, place, platform);
        let rest = target.strip_prefix(&folder);
        let covers = rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        // Every folder that covers the target is a start of it, so their lengths compare in bytes too.
        if covers && nearest.is_none_or(|(length, _)| folder.len() > length) {
            nearest = Some((folder.len(), trusted));
        }
    }
    nearest.map(|(_, trusted)| trusted)
}

impl GrokTrust {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            changing: Mutex::default(),
        }
    }

    /// `trustKeyOf(folderPath, place)`: a folder as Grok writes it.
    fn key_of(&self, folder: &str, place: Option<&CliPlace>) -> String {
        let platform = self.machine.platform;
        let resolved = platform.resolve(&[folder]);
        match place {
            Some(_) => cli_path_for_target(&resolved, place, platform),
            None => resolved,
        }
    }

    /// `ensureWorktreeTrust(workingDirectory, place)`: answers Grok's question about a worktree before it asks. Any
    /// other folder is the user's to answer for.
    pub fn ensure_worktree(&self, working_directory: &str, place: Option<&CliPlace>) {
        let platform = self.machine.platform;
        let marker = ["", ".kangentic", "worktrees", ""].join(platform.separator());
        let resolved = platform.resolve(&[working_directory]);
        if resolved
            .find(&marker)
            .is_some_and(|project_end| project_end > 0)
        {
            self.ensure_folder(&resolved, place);
        }
    }

    /// `ensureAnswerHomeTrust(answerHome, place)`, for the app's own folder of answers. An answer that is there for
    /// the folder or one above it stays. A failure is only logged.
    pub fn ensure_folder(&self, folder: &str, place: Option<&CliPlace>) {
        let _changing = lock(&self.changing);
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let key = self.key_of(folder, place);
        let path = trust_store_path(&self.machine, place);
        let content = disk.read_text(&path).unwrap_or_default();
        let is_answered = decision_for(&trust_entries(&content), &key, place, platform).is_some();
        // The table's name is in single quotes, which cannot hold one.
        if is_answered || key.contains('\'') {
            return;
        }
        let decided_at = self.machine.clock.now_ms().div_euclid(1000);
        let is_whole = content.is_empty() || content.ends_with('\n');
        let separator = if is_whole { "" } else { "\n" };
        let table =
            format!("{separator}\n[folders.'{key}']\ntrusted = true\ndecided_at = {decided_at}\n");
        let written = disk
            .create_directories(&platform.dirname(&path))
            .and_then(|()| disk.append(&path, table.as_bytes()));
        if let Err(error) = written {
            tracing::error!("[grok] Failed to pre-approve folder trust {error}");
        }
    }

    /// `isFolderTrusted(workingDirectory, place)`. Of a folder behind a link, what is said about the real one wins.
    #[must_use]
    pub fn is_trusted(&self, working_directory: &str, place: Option<&CliPlace>) -> bool {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let Ok(content) = disk.read_text(&trust_store_path(&self.machine, place)) else {
            return false;
        };
        let entries = trust_entries(&content);
        let decision = |folder: &str| decision_for(&entries, folder, place, platform);
        let decided = match place {
            Some(_) => decision(&self.key_of(working_directory, place)),
            None => {
                let real_path = disk.real_path(working_directory).ok();
                let of_real_path = real_path.filter(|path| !path.is_empty());
                of_real_path
                    .and_then(|path| decision(&path))
                    .or_else(|| decision(&platform.resolve(&[working_directory])))
            }
        };
        decided == Some(true)
    }

    /// `removeWorktreeTrust(worktreePath, place)`: drops the table of a worktree that is gone, when it holds only
    /// what [`Self::ensure_folder`] writes.
    pub fn remove(&self, worktree: &str, place: Option<&CliPlace>) {
        static OURS: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"^\s*(trusted|decided_at)\s*=", ""));
        let _changing = lock(&self.changing);
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let path = trust_store_path(&self.machine, place);
        let target = match place {
            Some(_) => normalize_for_compare(&self.key_of(worktree, place), place, platform),
            None => normalize_for_compare(worktree, None, platform),
        };
        let Ok(content) = disk.read_text(&path) else {
            return;
        };
        let mut kept: Vec<&str> = Vec::new();
        let mut has_removed = false;
        let mut lines = content.split('\n').peekable();
        while let Some(line) = lines.next() {
            let folder = folder_of_header(line);
            if folder.is_none_or(|folder| normalize_for_compare(folder, place, platform) != target)
            {
                kept.push(line);
                continue;
            }
            let mut body = Vec::new();
            while let Some(line) = lines.next_if(|line| !starts_a_table(line)) {
                body.push(line);
            }
            let is_blank = |line: &str| js::trim(line).is_empty();
            let mut meaningful = body.iter().filter(|line| !is_blank(line)).peekable();
            if meaningful.peek().is_some() && meaningful.all(|line| OURS.is_match(line)) {
                has_removed = true;
                // The empty line that was written in front of the table.
                kept.pop_if(|line| is_blank(line));
            } else {
                kept.push(line);
                kept.append(&mut body);
            }
        }
        if has_removed {
            let options = RewriteOptions {
                log_tag: "[GROK_TRUST]",
                ..RewriteOptions::default()
            };
            atomic_write_file_with_backup(disk, &path, &kept.join("\n"), options);
        }
    }

    /// [`migrate_grok_project_data`], which writes the same file. The original does all of it in one go, so nothing
    /// changes the file, and no other project moves, meanwhile.
    pub fn migrate_project(&self, old_path: &str, new_path: &str) {
        let _changing = lock(&self.changing);
        migrate_grok_project_data(&self.machine, old_path, new_path);
    }
}
