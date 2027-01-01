//! Kimi's own folder, and what the app reads in it.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_shared_domain::js;

use super::cached_file::CachedFiles;
use super::config_toml::{KimiCodeConfig, KimiModelEntry, parse_kimi_code_config};
use super::session_index::{KimiSessionIndexEntry, parse_kimi_session_index};
use crate::Machine;
use crate::text::has_drive;

/// Kimi's folder on this computer and in every place its CLI runs in. It keeps the config and the list of
/// sessions it has read.
pub struct KimiHome {
    pub(super) machine: Machine,
    configs: CachedFiles<KimiCodeConfig>,
    indexes: CachedFiles<Vec<KimiSessionIndexEntry>>,
}

impl KimiHome {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            configs: CachedFiles::new(parse_kimi_code_config),
            indexes: CachedFiles::new(parse_kimi_session_index),
        }
    }

    pub(super) const fn platform(&self) -> Platform {
        self.machine.platform
    }

    /// `kimiCodeHome(place)`
    #[must_use]
    pub fn directory(&self, place: Option<&CliPlace>) -> String {
        const FOLDER: &str = ".kimi-code";
        let platform = self.platform();
        match place {
            Some(CliPlace::Ssh(host)) => platform.join(&[&host.local_home, FOLDER]),
            Some(CliPlace::Wsl(distro)) => {
                let set = distro.facts.env.get("KIMI_CODE_HOME");
                let set = set.map_or("", |folder| js::trim(folder));
                let linux_path = if set == "~" || set.starts_with("~/") {
                    format!("{}{}", distro.facts.home_linux, &set[1..])
                } else {
                    set.to_owned()
                };
                if linux_path.starts_with('/') {
                    host_path_for_target(&linux_path, place, platform)
                } else {
                    platform.join(&[&distro.facts.home_unc, FOLDER])
                }
            }
            None => {
                let home = &self.machine.home;
                let set = self.machine.variable("KIMI_CODE_HOME").map(|folder| {
                    if folder == "~" || folder.starts_with("~/") || folder.starts_with(r"~\") {
                        platform.join(&[home, &folder[1..]])
                    } else {
                        folder
                    }
                });
                set.filter(|folder| platform.is_absolute(folder))
                    .unwrap_or_else(|| platform.join(&[home, FOLDER]))
            }
        }
    }

    #[must_use]
    pub fn session_index_path(&self, place: Option<&CliPlace>) -> String {
        self.platform()
            .join(&[&self.directory(place), "session_index.jsonl"])
    }

    #[must_use]
    pub fn config_path(&self, place: Option<&CliPlace>) -> String {
        self.platform()
            .join(&[&self.directory(place), "config.toml"])
    }

    #[must_use]
    pub fn credentials_directory(&self, place: Option<&CliPlace>) -> String {
        self.platform()
            .join(&[&self.directory(place), "credentials"])
    }

    /// `readKimiCodeConfig(place)`
    #[must_use]
    pub fn config(&self, place: Option<&CliPlace>) -> Arc<KimiCodeConfig> {
        self.configs
            .read(&*self.machine.disk, &self.config_path(place))
    }

    /// `kimiModelByAlias(alias)`, which reads the config of this computer only.
    #[must_use]
    pub fn model_by_alias(&self, alias: &str) -> Option<KimiModelEntry> {
        let config = self.config(None);
        config
            .models
            .iter()
            .find(|model| model.alias == alias)
            .cloned()
    }

    /// `readKimiSessionIndex(place)`
    #[must_use]
    pub fn session_index(&self, place: Option<&CliPlace>) -> Arc<Vec<KimiSessionIndexEntry>> {
        self.indexes
            .read(&*self.machine.disk, &self.session_index_path(place))
    }
}

/// The conversation of a session's main agent.
#[must_use]
pub fn kimi_main_wire_path(session_directory: &str, platform: Platform) -> String {
    platform.join(&[session_directory, "agents", "main", "wire.jsonl"])
}

/// What two ways to write one folder have in common.
#[must_use]
pub fn kimi_work_dir_compare_key(root: &str) -> String {
    let slashed = root.replace('\\', "/");
    let trimmed = slashed.trim_end_matches('/');
    if has_drive(&slashed) || slashed.starts_with("//") {
        trimmed.to_lowercase()
    } else {
        trimmed.to_owned()
    }
}
