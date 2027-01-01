//! `trust-manager.ts` and `project-relocation.ts`: the folders agy trusts, and what it saved about a project
//! that moved.

use std::sync::{Arc, Mutex, PoisonError};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, cli_platform_for_target,
};
use kangentic_agent_common::files::is_not_found;
use kangentic_agent_launch::disk::Disk;
use kangentic_agent_launch::folders::{RewriteOptions, atomic_write_file_with_backup};
use serde_json::{Map, Value};

use super::data_paths::AntigravityData;
use crate::js;

const TRUSTED_WORKSPACES: &str = "trustedWorkspaces";

/// agy's settings file, which one caller at a time changes. The app has one.
pub struct AntigravityTrust {
    disk: Arc<dyn Disk>,
    platform: Platform,
    home: String,
    /// `withAntigravityTrustLock`
    writing: Mutex<()>,
}

impl AntigravityTrust {
    #[must_use]
    pub fn new(disk: Arc<dyn Disk>, platform: Platform, home: String) -> Self {
        Self {
            disk,
            platform,
            home,
            writing: Mutex::default(),
        }
    }

    fn data(&self, place: Option<&CliPlace>) -> AntigravityData {
        AntigravityData::new(self.platform, &self.home, place)
    }

    /// `readSettings(settingsPath)`: nothing for a file that is not there or holds no object.
    #[must_use]
    pub fn settings(&self, place: Option<&CliPlace>) -> Map<String, Value> {
        // Else it could read a file that is half written.
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.read_object(&self.data(place).settings())
            .unwrap_or_default()
    }

    fn read_object(&self, path: &str) -> Option<Map<String, Value>> {
        js::parse_object(&self.disk.read_text(path).ok()?)
    }

    fn entry_of(&self, workspace: &str, place: Option<&CliPlace>) -> String {
        if place.is_none() {
            return workspace.to_owned();
        }
        cli_path_for_target(&self.platform.resolve(&[workspace]), place, self.platform)
    }

    /// `ensureWorkspaceTrust(workspacePath, place)`: says yes to agy's question about a folder before it asks.
    ///
    /// As in the original, a settings file that is not JSON is written over, and whatever it held is gone.
    pub fn ensure(&self, workspace: &str, place: Option<&CliPlace>) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let path = self.data(place).settings();
        let mut settings = self.read_object(&path).unwrap_or_default();
        let mut entries = trusted_workspaces(&settings);
        let platform = cli_platform_for_target(place, self.platform);
        let entry = self.entry_of(workspace, place);
        let target = normalize_for_compare(&entry, platform);
        if entries
            .iter()
            .any(|existing| normalize_for_compare(existing, platform) == target)
        {
            return;
        }
        entries.push(entry);
        settings.insert(TRUSTED_WORKSPACES.to_owned(), entries.into());
        let folder = self.disk.create_directories(&self.platform.dirname(&path));
        if let Err(error) = folder.and_then(|()| self.write(&path, settings)) {
            tracing::error!("[antigravity] Failed to pre-approve workspace trust: {error}");
        }
    }

    /// `removeWorkspaceTrust(workspacePath, place)`
    pub fn remove(&self, workspace: &str, place: Option<&CliPlace>) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let path = self.data(place).settings();
        let Some(mut settings) = self.read_object(&path) else {
            return;
        };
        let platform = cli_platform_for_target(place, self.platform);
        let target = normalize_for_compare(&self.entry_of(workspace, place), platform);
        let mut entries = trusted_workspaces(&settings);
        let count = entries.len();
        entries.retain(|entry| normalize_for_compare(entry, platform) != target);
        if entries.len() == count {
            return;
        }
        settings.insert(TRUSTED_WORKSPACES.to_owned(), entries.into());
        if let Err(error) = self.write(&path, settings) {
            tracing::error!(
                "[antigravity] Failed to drop workspace trust for a removed worktree: {error}"
            );
        }
    }

    fn write(&self, path: &str, settings: Map<String, Value>) -> std::io::Result<()> {
        self.disk.write(
            path,
            js::stringify_pretty(&Value::Object(settings)).as_bytes(),
        )
    }

    /// `migrateAntigravityProjectData(oldPath, newPath)`: only for an agy on this computer, as in the original.
    pub fn migrate_project(&self, old_path: &str, new_path: &str) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let data = self.data(None);
        let same = |left: &str, right: &str| {
            normalize_for_compare(left, self.platform)
                == normalize_for_compare(right, self.platform)
        };
        self.rewrite(&data.settings(), TRUSTED_WORKSPACES, |settings| {
            let mut entries = trusted_workspaces(settings);
            if !entries.iter().any(|entry| same(entry, old_path)) {
                return false;
            }
            entries.retain(|entry| !same(entry, old_path) && !same(entry, new_path));
            entries.push(new_path.to_owned());
            settings.insert(TRUSTED_WORKSPACES.to_owned(), entries.into());
            true
        });
        self.rewrite(
            &data.last_conversations(),
            "last_conversations",
            |folders| {
                let keys = js::in_property_order(folders)
                    .into_iter()
                    .map(|(key, _)| key.clone());
                let moved: Vec<String> = keys.filter(|key| same(key, old_path)).collect();
                for key in &moved {
                    if let Some(conversation) = folders.shift_remove(key) {
                        folders.insert(new_path.to_owned(), conversation);
                    }
                }
                !moved.is_empty()
            },
        );
    }

    fn rewrite(
        &self,
        path: &str,
        what: &str,
        change: impl FnOnce(&mut Map<String, Value>) -> bool,
    ) {
        let text = match self.disk.read_text(path) {
            Ok(text) => text,
            Err(error) if is_not_found(&error) => return,
            Err(error) => {
                return tracing::error!("[antigravity] Failed to migrate {what}: {error}");
            }
        };
        let Some(parsed) = js::parse_json(&text) else {
            return tracing::error!("[antigravity] Failed to migrate {what}: the file is not JSON");
        };
        let Value::Object(mut members) = parsed else {
            return;
        };
        if change(&mut members) {
            let options = RewriteOptions {
                log_tag: "[ANTIGRAVITY_RELOCATE]",
                ..RewriteOptions::default()
            };
            let contents = js::stringify_pretty(&Value::Object(members));
            atomic_write_file_with_backup(&*self.disk, path, &contents, options);
        }
    }
}

/// `readTrustedWorkspaces(settings)`
fn trusted_workspaces(settings: &Map<String, Value>) -> Vec<String> {
    let entries = settings.get(TRUSTED_WORKSPACES).and_then(Value::as_array);
    let texts = entries.into_iter().flatten().filter_map(Value::as_str);
    texts.map(str::to_owned).collect()
}

/// `normalizeForCompare(value, platform)`
#[must_use]
pub fn normalize_for_compare(path: &str, platform: Platform) -> String {
    let path = path.replace('\\', "/");
    let path = path.trim_end_matches('/');
    if platform.is_windows() {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}
