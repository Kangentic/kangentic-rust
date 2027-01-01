//! `qwen-home.ts`, and the paths of `session-history-parser.ts`, `transcript-parser.ts` and `subagent-usage.ts`:
//! where Qwen keeps what it saves.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, ReadEnvironment, cli_path_for_target, cli_platform_for_target, host_path_for_target,
};
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_launch::disk::Disk;
use serde_json::{Map, Value};

use crate::js;
use crate::spawn::full;

/// Finds Qwen's folders. The environment and the settings are read at every call, so a change counts at once.
#[derive(Clone)]
pub struct QwenHome {
    disk: Arc<dyn Disk>,
    platform: Platform,
    environment: ReadEnvironment,
    home: String,
    /// Held while a folder's shared files change. The original does each change in one go. Here two sessions of a
    /// folder can start and end at once, and another thread can read the settings while they are half written.
    folder_files: Arc<Mutex<()>>,
}

impl QwenHome {
    #[must_use]
    pub fn new(
        disk: Arc<dyn Disk>,
        platform: Platform,
        environment: ReadEnvironment,
        home: impl Into<String>,
    ) -> Self {
        Self {
            disk,
            platform,
            environment,
            home: home.into(),
            folder_files: Arc::default(),
        }
    }

    /// Keeps every other change and read of a folder's shared files waiting. Nothing here may be asked meanwhile.
    pub(super) fn hold_folder_files(&self) -> MutexGuard<'_, ()> {
        self.folder_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn settings_at(&self, path: &str) -> Option<Map<String, Value>> {
        let _folder_files = self.hold_folder_files();
        js::parse_object(&self.disk.read_text(path).ok()?)
    }

    /// `qwenHomeDir(place)`: the settings, the trusted folders and, unless they were moved, the conversations.
    ///
    /// A relative `QWEN_HOME` is skipped. Qwen reads it from its own working folder, which nobody here knows.
    #[must_use]
    pub fn home_dir(&self, place: Option<&CliPlace>) -> String {
        let user_home = match place {
            Some(CliPlace::Ssh(place)) => return self.platform.join(&[&place.local_home, ".qwen"]),
            Some(CliPlace::Wsl(place)) => &place.facts.home_unc,
            None => &self.home,
        };
        self.variable_folder("QWEN_HOME", place)
            .unwrap_or_else(|| self.platform.join(&[user_home, ".qwen"]))
    }

    /// `qwenRuntimeDir(cwd, place)`: the folder of the conversations. Qwen's own order is `QWEN_RUNTIME_DIR`, the
    /// setting of the working folder, the user's setting, and then its home.
    #[must_use]
    pub fn runtime_dir(&self, cwd: Option<&str>, place: Option<&CliPlace>) -> String {
        if place.is_some_and(CliPlace::is_ssh) {
            return self.home_dir(place);
        }
        if let Some(folder) = self.variable_folder("QWEN_RUNTIME_DIR", place) {
            return folder;
        }
        let cwd = full(cwd);
        let home = self.home_dir(place);
        let of_folder = cwd.map(|cwd| self.platform.join(&[cwd, ".qwen", "settings.json"]));
        let of_user = self.platform.join(&[&home, "settings.json"]);
        let settings = of_folder.into_iter().chain([of_user]);
        let mut folders = settings.filter_map(|path| {
            let value = self.runtime_output_dir(&path)?;
            self.resolve(&value, cwd, place)
        });
        folders.next().unwrap_or(home)
    }

    /// `readRuntimeOutputDir(settingsFile)`
    fn runtime_output_dir(&self, settings: &str) -> Option<String> {
        let settings = self.settings_at(settings)?;
        let folder = settings.get("advanced")?.get("runtimeOutputDir")?;
        folder.as_str().map(str::to_owned)
    }

    fn variable_folder(&self, name: &str, place: Option<&CliPlace>) -> Option<String> {
        let value = match place {
            Some(CliPlace::Wsl(place)) => place.facts.env.get(name).cloned(),
            Some(CliPlace::Ssh(_)) => None,
            None => variable(&(self.environment)(), name, self.platform).map(str::to_owned),
        };
        self.resolve(&value?, None, place)
    }

    /// `resolveRuntimeValue(raw, cwd, place)`: a folder as this computer names it.
    fn resolve(&self, raw: &str, cwd: Option<&str>, place: Option<&CliPlace>) -> Option<String> {
        let platform = self.platform;
        let value = js::trim(raw);
        if value.is_empty() {
            return None;
        }
        let from_cwd = |path: &str| cwd.map(|cwd| platform.resolve(&[cwd, path]));
        if let Some(CliPlace::Wsl(wsl)) = place {
            let in_home = value.strip_prefix('~');
            let in_home = in_home.filter(|rest| rest.is_empty() || rest.starts_with('/'));
            let path = in_home.map_or_else(
                || value.to_owned(),
                |rest| format!("{}{rest}", wsl.facts.home_linux),
            );
            if path.starts_with('/') {
                return Some(host_path_for_target(&path, place, platform))
                    .filter(|path| !path.is_empty());
            }
            return from_cwd(&path);
        }
        let in_home = value.strip_prefix('~');
        let in_home = in_home.filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));
        let path = in_home.map_or_else(
            || value.to_owned(),
            |rest| platform.join(&[&self.home, rest]),
        );
        if platform.is_absolute(&path) {
            return Some(path);
        }
        from_cwd(&path)
    }

    /// `qwenProjectDir(cwd, place)`
    #[must_use]
    pub fn project_dir(&self, cwd: &str, place: Option<&CliPlace>) -> String {
        let slug = if place.is_some() {
            let cwd = cli_path_for_target(cwd, place, self.platform);
            project_slug(&cwd, cli_platform_for_target(place, self.platform))
        } else {
            project_slug(cwd, self.platform)
        };
        let runtime = self.runtime_dir(Some(cwd), place);
        self.platform.join(&[&runtime, "projects", &slug])
    }

    /// `locateQwenTranscriptFile(agentSessionId, cwd, place)`: where a conversation is, there or not.
    #[must_use]
    pub fn transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> String {
        let project = self.project_dir(cwd, place);
        self.platform
            .join(&[&project, "chats", &format!("{agent_session_id}.jsonl")])
    }

    /// `qwenSubagentDir(agentSessionId, cwd, place)`
    #[must_use]
    pub fn subagent_dir(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> String {
        let project = self.project_dir(cwd, place);
        self.platform
            .join(&[&project, "subagents", agent_session_id])
    }

    /// `trustedFoldersPath(place)`
    pub(super) fn trusted_folders(&self, place: Option<&CliPlace>) -> String {
        self.platform
            .join(&[&self.home_dir(place), "trustedFolders.json"])
    }

    /// The user's own settings file.
    #[must_use]
    pub fn settings(&self, place: Option<&CliPlace>) -> String {
        self.platform
            .join(&[&self.home_dir(place), "settings.json"])
    }

    /// `isFolderTrustEnabled(place)`
    pub(super) fn is_folder_trust_enabled(&self, place: Option<&CliPlace>) -> bool {
        let settings = self.settings_at(&self.settings(place));
        let enabled = settings.as_ref().and_then(|settings| {
            let trust = settings.get("security")?.get("folderTrust")?;
            trust.get("enabled")
        });
        enabled == Some(&Value::Bool(true))
    }
}

/// `qwenProjectSlug(cwd, platform)`: the folder's name Qwen makes from a path. An emoji is two dashes.
#[must_use]
pub fn project_slug(cwd: &str, platform: Platform) -> String {
    let lowered = platform.is_windows().then(|| cwd.to_lowercase());
    let mut slug = String::with_capacity(cwd.len());
    for character in lowered.as_deref().unwrap_or(cwd).chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else {
            slug.push_str(&"-".repeat(character.len_utf16()));
        }
    }
    slug
}
