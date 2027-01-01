//! `store-evidence.ts`: whether agy saved a conversation for a session that never told its id.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, place_from_stored,
};
use kangentic_agent_common::files::{Files, is_not_found};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_types::{SessionIdStoreEvidence, StoredCliTarget};

use super::data_paths::AntigravityData;
use super::trust::normalize_for_compare;
use crate::js;
use crate::spawn::ReadBirthTime;

const SPAWN_SLACK_MS: f64 = 1_000.0;
const DISTRO_SPAWN_SLACK_MS: f64 = 30_000.0;

/// `SessionIdStoreEvidenceOptions`
#[derive(Debug, Clone)]
pub struct StoreQuestion<'a> {
    pub cwd: &'a str,
    pub cli_target: Option<&'a StoredCliTarget>,
    /// When the session started, in milliseconds.
    pub spawned_at_ms: Option<f64>,
    /// The conversations other sessions have.
    pub claimed_session_ids: HashSet<String>,
}

/// The disk agy's files are on, and what [`Files`] does not say about them.
pub(super) struct StoreReader<'a> {
    pub files: &'a dyn Files,
    pub birth_time: &'a ReadBirthTime,
    pub platform: Platform,
    pub home: &'a str,
}

impl StoreReader<'_> {
    /// `conversationsMadeSince(directory, names, sinceMs)`
    fn made_since(
        &self,
        directory: &str,
        names: &[String],
        since_ms: f64,
    ) -> io::Result<Vec<String>> {
        static CONVERSATION_FILE: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(
                r"^([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\.db$",
                "",
            )
        });
        let mut made = Vec::new();
        for name in names {
            let Some(id) = CONVERSATION_FILE.group(name, 1) else {
                continue;
            };
            let path = self.platform.join(&[directory, name]);
            let stat = match self.files.stat(&path) {
                Ok(stat) => stat,
                Err(error) if is_not_found(&error) => continue,
                Err(error) => return Err(error),
            };
            #[expect(
                clippy::cast_precision_loss,
                reason = "JavaScript keeps a time in the same type"
            )]
            let modified_ms = stat.modified_ns as f64 / 1e6;
            let made_before =
                (self.birth_time)(&path).is_some_and(|made| made > 0.0 && made < since_ms);
            if modified_ms >= since_ms && !made_before {
                made.push(id.to_owned());
            }
        }
        Ok(made)
    }

    /// `foldersOfSession(cwd, place, platform)`
    fn folders_of_session(
        &self,
        cwd: &str,
        place: Option<&CliPlace>,
        cli_platform: Platform,
    ) -> HashSet<String> {
        let named = cli_path_for_target(cwd, place, self.platform);
        let mut folders = HashSet::from([normalize_for_compare(&named, cli_platform)]);
        if place.is_none()
            && let Ok(real) = self.files.real_path(cwd)
        {
            folders.insert(normalize_for_compare(&real, cli_platform));
        }
        folders
    }

    /// `antigravityStoreEvidence(options)`
    pub(super) fn evidence(&self, question: &StoreQuestion<'_>) -> SessionIdStoreEvidence {
        use SessionIdStoreEvidence::{Absent, Present, Unknown};
        let place = question.cli_target.and_then(place_from_stored);
        let place = place.as_ref();
        let is_ssh = place.is_some_and(CliPlace::is_ssh);
        let Some(spawned_at) = question.spawned_at_ms.filter(|_| !is_ssh) else {
            return Unknown;
        };
        let data = AntigravityData::new(self.platform, self.home, place);
        let directory = data.conversations();
        let slack = if place.is_some() {
            DISTRO_SPAWN_SLACK_MS
        } else {
            SPAWN_SLACK_MS
        };
        let names = match self.files.names_in(&directory) {
            Ok(names) => names,
            Err(error) if is_not_found(&error) => return Absent,
            Err(_) => return Unknown,
        };
        let Ok(mut unclaimed) = self.made_since(&directory, &names, spawned_at - slack) else {
            return Unknown;
        };
        unclaimed.retain(|id| !question.claimed_session_ids.contains(id));
        if unclaimed.is_empty() {
            return Absent;
        }
        let cli_platform = if place.is_some() {
            Platform::Linux
        } else {
            self.platform
        };
        let folders = self.folders_of_session(question.cwd, place, cli_platform);
        let map = self.files.read_text(&data.last_conversations());
        let map = map
            .ok()
            .as_deref()
            .and_then(js::parse_object)
            .unwrap_or_default();
        let mut folder_of = HashMap::new();
        for (folder, id) in js::in_property_order(&map) {
            if let Some(id) = id.as_str() {
                folder_of.insert(id, normalize_for_compare(folder, cli_platform));
            }
        }
        let is_here =
            |id: &String| folders.contains(folder_of.get(id.as_str()).map_or("", String::as_str));
        if unclaimed.iter().any(is_here) {
            return Present;
        }
        if unclaimed
            .iter()
            .all(|id| folder_of.contains_key(id.as_str()))
        {
            Absent
        } else {
            Unknown
        }
    }
}
