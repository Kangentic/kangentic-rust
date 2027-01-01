//! `trust-manager.ts` and `project-relocation.ts`: the folders Qwen trusts, and what it saved about a project
//! that moved.

use std::fmt::Write;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_path_for_target};
use kangentic_agent_common::shared::paths::{
    is_same_path, replace_path_prefix, resolve_forward_slash,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::folders::{
    RewriteOptions, atomic_write_file_with_backup, collect_relocation_pairs,
    rename_or_merge_directory,
};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::home::{QwenHome, project_slug};
use crate::js;

/// The one level the app writes, and so the one it removes. The other two are the user's.
const TRUSTED: &str = "TRUST_FOLDER";
const ANSWERED: [&str; 3] = [TRUSTED, "TRUST_PARENT", "DO_NOT_TRUST"];

/// Qwen's file of trusted folders, which one caller at a time changes. The app has one.
pub struct QwenTrust {
    disk: Arc<dyn Disk>,
    platform: Platform,
    home: QwenHome,
    /// `withQwenTrustLock`
    writing: Mutex<()>,
}

impl QwenTrust {
    #[must_use]
    pub fn new(disk: Arc<dyn Disk>, platform: Platform, home: QwenHome) -> Self {
        Self {
            disk,
            platform,
            home,
            writing: Mutex::default(),
        }
    }

    /// `trustKeyOf(folderPath, place)`: a folder as Qwen writes it.
    fn key_of(&self, folder: &str, place: Option<&CliPlace>) -> String {
        if place.is_none() {
            return resolve_forward_slash(folder, self.platform);
        }
        cli_path_for_target(&self.platform.resolve(&[folder]), place, self.platform)
    }

    /// `readTrustedFolders(place)`
    fn trusted_folders(&self, place: Option<&CliPlace>) -> Option<Map<String, Value>> {
        js::parse_object(
            &self
                .disk
                .read_text(&self.home.trusted_folders(place))
                .ok()?,
        )
    }

    /// `ensureWorktreeTrust(worktreePath, place)`: answers Qwen's question about a folder before it asks, when the
    /// user has the question on. An answer the user gave stays.
    ///
    /// As in the original, a file that is not JSON is written over, and whatever it held is gone.
    ///
    /// # Errors
    /// When the file cannot be written: Qwen would then stop at the question.
    pub fn ensure(&self, worktree: &str, place: Option<&CliPlace>) -> io::Result<()> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.home.is_folder_trust_enabled(place) {
            return Ok(());
        }
        let key = self.key_of(worktree, place);
        let mut entries = self.trusted_folders(place).unwrap_or_default();
        let level = entries.get(&key).and_then(Value::as_str);
        if level.is_some_and(|level| ANSWERED.contains(&level)) {
            return Ok(());
        }
        entries.insert(key, TRUSTED.into());
        self.disk.create_directories(&self.home.home_dir(place))?;
        let contents = js::stringify_pretty(&Value::Object(entries));
        self.disk
            .write(&self.home.trusted_folders(place), contents.as_bytes())
    }

    /// `removeWorktreeTrust(worktreePath, place)`: also with the question off, so an entry from before goes too.
    pub fn remove(&self, worktree: &str, place: Option<&CliPlace>) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(mut entries) = self.trusted_folders(place) else {
            return;
        };
        let elsewhere = place.map(|_| self.key_of(worktree, place));
        let names_worktree = |key: &str| match &elsewhere {
            Some(folder) => key.trim_end_matches('/') == folder.trim_end_matches('/'),
            None => self.platform.is_absolute(key) && is_same_path(key, worktree, self.platform),
        };
        let count = entries.len();
        entries.retain(|key, level| level.as_str() != Some(TRUSTED) || !names_worktree(key));
        if entries.len() < count {
            self.rewrite(place, entries, "[QWEN_TRUST]");
        }
    }

    fn rewrite(&self, place: Option<&CliPlace>, entries: Map<String, Value>, log_tag: &str) {
        let options = RewriteOptions {
            log_tag,
            ..RewriteOptions::default()
        };
        let contents = js::stringify_pretty(&Value::Object(entries));
        atomic_write_file_with_backup(
            &*self.disk,
            &self.home.trusted_folders(place),
            &contents,
            options,
        );
    }

    /// `migrateQwenProjectData(oldPath, newPath)`: only for a Qwen on this computer, as in the original.
    pub fn migrate_project(&self, old_path: &str, new_path: &str) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let (disk, platform) = (&*self.disk, self.platform);
        let (old, new) = (platform.resolve(&[old_path]), platform.resolve(&[new_path]));
        let trusted = self.trusted_folders(None);
        let trusted_paths = trusted.iter().flat_map(js::in_property_order);
        let trusted_paths: Vec<String> = trusted_paths.map(|(path, _)| path.clone()).collect();
        for pair in collect_relocation_pairs(disk, platform, &old, &new, &trusted_paths) {
            // The project has moved already, and with it the setting that says where its conversations are.
            let runtime = self.home.runtime_dir(Some(&pair.new_absolute), None);
            let projects = |path: &str| ("projects", project_slug(path, platform));
            let temporary = |path: &str| ("tmp", tmp_hash(path, platform));
            let (old, new) = (&pair.old_absolute, &pair.new_absolute);
            for (from, to) in [
                (projects(old), projects(new)),
                (temporary(old), temporary(new)),
            ] {
                let store = if from.0 == "tmp" { "tmp" } else { "project" };
                let folder =
                    |(store, name): (&str, String)| platform.join(&[&runtime, store, &name]);
                let (from, to) = (folder(from), folder(to));
                if let Err(error) = rename_or_merge_directory(disk, platform, &from, &to) {
                    tracing::warn!(
                        "[QWEN_RELOCATE] Failed to migrate {store} dir for {}: {error}",
                        pair.old_absolute
                    );
                }
            }
        }
        self.rewrite_trusted_folders(&old, &new);
    }

    /// `rewriteTrustedFolders(oldResolved, newResolved)`: an entry the new place has already wins.
    fn rewrite_trusted_folders(&self, old: &str, new: &str) {
        let Some(entries) = self.trusted_folders(None) else {
            return;
        };
        let moved = |key: &str| {
            let path = replace_path_prefix(key, old, new, self.platform);
            let path = path.filter(|path| !path.is_empty());
            path.map(|path| resolve_forward_slash(&path, self.platform))
        };
        let moves: IndexMap<&String, String> = entries
            .keys()
            .filter_map(|key| Some((key, moved(key)?)))
            .collect();
        if moves.is_empty() {
            return;
        }
        let mut rebuilt = Map::new();
        for (key, value) in js::in_property_order(&entries) {
            match moves.get(key) {
                Some(target) if entries.contains_key(target) => {}
                target => {
                    let key = target.unwrap_or(key).clone();
                    rebuilt.entry(key).or_insert_with(|| value.clone());
                }
            }
        }
        self.rewrite(None, rebuilt, "[QWEN_RELOCATE]");
    }
}

/// `qwenTmpHash(resolvedPath)`
fn tmp_hash(path: &str, platform: Platform) -> String {
    let lowered = platform.is_windows().then(|| path.to_lowercase());
    let digest = Sha256::digest(lowered.as_deref().unwrap_or(path));
    digest.iter().fold(String::new(), |mut name, byte| {
        // Writing to a text cannot fail.
        let _ = write!(name, "{byte:02x}");
        name
    })
}
