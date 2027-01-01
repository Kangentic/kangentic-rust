//! `trust-manager.ts`: the folders Gemini trusts, in `trustedFolders.json`.

use std::sync::Mutex;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, cli_platform_for_target,
};
use kangentic_agent_common::shared::paths::{resolve_forward_slash, to_forward_slash};
use kangentic_shared_domain::js;
use serde_json::Value;

use super::home::gemini_home_directory;
use super::relocation::migrate_gemini_project_data;
use crate::json::{Record, parse_record};
use crate::{Machine, lock};

/// The one level the app writes, and so the one it removes. The other two are the user's.
const TRUSTED: &str = "TRUST_FOLDER";
const DENIED: &str = "DO_NOT_TRUST";
const ANSWERED: [&str; 3] = [TRUSTED, "TRUST_PARENT", DENIED];

/// Gemini's file of trusted folders, which one caller at a time changes, a project that moves included. The app has
/// one.
pub struct GeminiTrust {
    machine: Machine,
    /// `withGeminiTrustLock`
    changing: Mutex<()>,
}

/// A path as two of them are compared.
pub(super) fn comparable(path: &str, platform: Platform) -> String {
    let forward = to_forward_slash(path);
    let trimmed = forward.trim_end_matches('/');
    if platform.is_windows() {
        trimmed.to_lowercase()
    } else {
        trimmed.to_owned()
    }
}

/// `String(level)`, as far as it can spell a level: a list of one is written as what it holds.
fn spelled(level: &Value) -> Option<&str> {
    match level {
        Value::Array(items) => match items.as_slice() {
            [item] => spelled(item),
            _ => None,
        },
        level => level.as_str(),
    }
}

fn covers(ancestor: &str, folder: &str, platform: Platform) -> bool {
    let (ancestor, folder) = (comparable(ancestor, platform), comparable(folder, platform));
    let rest = folder.strip_prefix(&ancestor);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl GeminiTrust {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            changing: Mutex::default(),
        }
    }

    /// `trustKeyOf(folderPath, place)`: a folder as Gemini writes it.
    fn key_of(&self, folder: &str, place: Option<&CliPlace>) -> String {
        let platform = self.machine.platform;
        match place {
            Some(_) => cli_path_for_target(&platform.resolve(&[folder]), place, platform),
            None => resolve_forward_slash(folder, platform),
        }
    }

    fn file(&self, place: Option<&CliPlace>) -> String {
        let home = gemini_home_directory(&self.machine, place);
        self.machine.platform.join(&[&home, "trustedFolders.json"])
    }

    fn entries(&self, path: &str) -> Option<Record> {
        parse_record(&self.machine.disk.read_text(path).ok()?)
    }

    fn write(&self, path: &str, entries: Record) -> std::io::Result<()> {
        let contents = js::stringify_pretty(&Value::Object(entries));
        self.machine.disk.write(path, contents.as_bytes())
    }

    /// `ensureWorktreeTrust(worktreePath, place)`: answers Gemini's question about a folder before it asks. An
    /// answer the user gave to it or to a folder above it stays. A failure is only logged.
    ///
    /// As in the original, a file that is not JSON is written over, and whatever it held is gone.
    pub fn ensure(&self, worktree: &str, place: Option<&CliPlace>) {
        let _changing = lock(&self.changing);
        let platform = cli_platform_for_target(place, self.machine.platform);
        let path = self.file(place);
        let key = self.key_of(worktree, place);
        let mut entries = self.entries(&path).unwrap_or_default();
        let level = entries.get(&key).and_then(spelled);
        let is_answered = level.is_some_and(|level| ANSWERED.contains(&level));
        // The nearest folder does not win: either answer on any folder above is enough to leave the file alone.
        let is_covered = entries.iter().any(|(folder, level)| {
            level
                .as_str()
                .is_some_and(|level| [TRUSTED, DENIED].contains(&level))
                && covers(folder, &key, platform)
        });
        if is_answered || is_covered {
            return;
        }
        entries.insert(key, TRUSTED.into());
        let home = gemini_home_directory(&self.machine, place);
        let written = self.machine.disk.create_directories(&home);
        if let Err(error) = written.and_then(|()| self.write(&path, entries)) {
            tracing::error!("[gemini] Failed to pre-approve folder trust {error}");
        }
    }

    /// `removeWorktreeTrust(worktreePath, place)`: takes out the entry for a folder that is gone.
    pub fn remove(&self, worktree: &str, place: Option<&CliPlace>) {
        let _changing = lock(&self.changing);
        let platform = cli_platform_for_target(place, self.machine.platform);
        let path = self.file(place);
        let Some(mut entries) = self.entries(&path) else {
            return;
        };
        let target = comparable(&self.key_of(worktree, place), platform);
        let count = entries.len();
        entries.retain(|folder, level| {
            level.as_str() != Some(TRUSTED) || comparable(folder, platform) != target
        });
        if entries.len() == count {
            return;
        }
        if let Err(error) = self.write(&path, entries) {
            tracing::error!("[gemini] Failed to drop folder trust for a removed worktree {error}");
        }
    }

    /// [`migrate_gemini_project_data`], which writes the same file. The original does all of it in one go, so nothing
    /// changes the file, and no other project moves, meanwhile.
    pub fn migrate_project(&self, old_path: &str, new_path: &str) {
        let _changing = lock(&self.changing);
        migrate_gemini_project_data(&self.machine, old_path, new_path);
    }
}
