//! `session_index.jsonl`, where Kimi lists its sessions. A line adds to what was said before it.

use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, host_path_for_target, host_path_to_mirror,
};
use kangentic_agent_launch::conversation::parse_jsonl_records;
use serde::Serialize;

use super::home::{KimiHome, kimi_main_wire_path, kimi_work_dir_compare_key};
use crate::json::{filled_text, is_true};
use crate::text::has_drive;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KimiSessionIndexEntry {
    pub session_id: String,
    pub session_dir: Option<String>,
    pub work_dir: Option<String>,
    pub deleted: bool,
}

/// A session, with its folder as this computer reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KimiSession {
    pub session_id: String,
    pub session_dir: String,
}

/// `parseKimiSessionIndex(text)`
#[must_use]
pub fn parse_kimi_session_index(text: &str) -> Vec<KimiSessionIndexEntry> {
    let records = parse_jsonl_records(text, false);
    let entries = records.iter().filter_map(|record| {
        Some(KimiSessionIndexEntry {
            session_id: filled_text(record, "sessionId")?.to_owned(),
            session_dir: filled_text(record, "sessionDir").map(str::to_owned),
            work_dir: filled_text(record, "workDir").map(str::to_owned),
            deleted: is_true(record, "deleted"),
        })
    });
    entries.collect()
}

impl KimiHome {
    /// `findKimiSessionDir(sessionId, place)`: the folder the last lines of the session name.
    #[must_use]
    pub fn find_session_directory(
        &self,
        session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let index = self.session_index(place);
        let mut found = None;
        for entry in index.iter().filter(|entry| entry.session_id == session_id) {
            if entry.deleted {
                found = None;
            } else if entry.session_dir.is_some() {
                found = entry.session_dir.as_deref();
            }
        }
        found.map(|directory| self.host_session_directory(directory, place))
    }

    /// `kimiSessionDeleted(sessionId, place)`
    #[must_use]
    pub fn session_deleted(&self, session_id: &str, place: Option<&CliPlace>) -> bool {
        let index = self.session_index(place);
        index
            .iter()
            .any(|entry| entry.session_id == session_id && entry.deleted)
    }

    /// `kimiSessionsForWorkDir(cliWorkDirs, place)`: the sessions of a folder, the first one first.
    #[must_use]
    pub fn sessions_for_work_dir(
        &self,
        cli_work_dirs: &[String],
        place: Option<&CliPlace>,
    ) -> Vec<KimiSession> {
        let directories = cli_work_dirs.iter();
        let keys: HashSet<String> = directories
            .map(|directory| kimi_work_dir_compare_key(directory))
            .collect();
        let index = self.session_index(place);
        let mut sessions = IndexMap::new();
        for entry in index.iter() {
            if entry.deleted {
                sessions.shift_remove(&entry.session_id);
                continue;
            }
            if let (Some(session_dir), Some(work_dir)) = (&entry.session_dir, &entry.work_dir)
                && keys.contains(&kimi_work_dir_compare_key(work_dir))
            {
                sessions.insert(&entry.session_id, session_dir);
            }
        }
        let sessions = sessions
            .into_iter()
            .map(|(session_id, directory)| KimiSession {
                session_id: session_id.clone(),
                session_dir: self.host_session_directory(directory, place),
            });
        sessions.collect()
    }

    /// `locateKimiWireFile(agentSessionId, place)`
    #[must_use]
    pub fn locate_wire_file(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let directory = self.find_session_directory(agent_session_id, place)?;
        let path = kimi_main_wire_path(&directory, self.platform());
        self.machine.disk.exists(&path).then_some(path)
    }

    /// A folder of the list, as this computer reaches it.
    fn host_session_directory(&self, directory: &str, place: Option<&CliPlace>) -> String {
        let platform = self.platform();
        let is_absolute =
            directory.starts_with('/') || has_drive(directory) || directory.starts_with(r"\\");
        if !is_absolute {
            return platform.join(&[&self.directory(place), directory]);
        }
        match place {
            Some(CliPlace::Ssh(host)) => host_path_to_mirror(directory, host, platform)
                .unwrap_or_else(|| directory.to_owned()),
            Some(_) => host_path_for_target(directory, place, platform),
            None => platform.normalize(directory),
        }
    }
}

/// `kimiSessionIdsInFolder(text, folder)`: for the list of an SSH host.
#[must_use]
pub fn kimi_session_ids_in_folder(text: &str, folder: &str) -> Vec<String> {
    let key = kimi_work_dir_compare_key(folder);
    let is_there = |directory: &String| kimi_work_dir_compare_key(directory) == key;
    let mut ids = IndexSet::new();
    for entry in parse_kimi_session_index(text) {
        if entry.deleted {
            ids.shift_remove(&entry.session_id);
        } else if entry.work_dir.as_ref().is_some_and(is_there) {
            ids.insert(entry.session_id);
        }
    }
    ids.into_iter().collect()
}
