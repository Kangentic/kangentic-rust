//! Reads the process tables of the recordings, which hold the original's own field names.
#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails the test"
)]

use std::collections::{BTreeMap, HashSet};

use kangentic_pty_output::process_tag::paths::{Files, Platform};
use kangentic_pty_output::process_tag::scan::{CommitRead, ProcessIdentity, ScannedProcess};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(from = "Value")]
pub struct RecordedProcess(pub ScannedProcess);

impl From<Value> for RecordedProcess {
    fn from(recorded: Value) -> Self {
        let text = |name: &str| recorded[name].as_str().map(str::to_owned);
        let is_set = |name: &str| recorded[name] == true;
        let pid = |name: &str| u32::try_from(recorded[name].as_u64().unwrap()).unwrap();
        Self(ScannedProcess {
            pid: pid("pid"),
            parent_pid: pid("ppid"),
            start_key: text("startKey").unwrap(),
            started_at_ms: recorded["startedAtMs"].as_i64(),
            tag: text("tagValue"),
            environment_withheld: is_set("environmentWithheld"),
            environment_unreadable: is_set("environmentUnreadable"),
            working_directory: text("workingDirectory"),
            exited: is_set("exited"),
            role: serde_json::from_value(recorded["role"].clone()).unwrap(),
            commit: match recorded.get("commitBytes") {
                None => CommitRead::NotRead,
                Some(bytes) => bytes.as_u64().map_or(CommitRead::Unreadable, CommitRead::Bytes),
            },
        })
    }
}

pub fn processes(recorded: Vec<RecordedProcess>) -> Vec<ScannedProcess> {
    recorded.into_iter().map(|recorded| recorded.0).collect()
}

pub fn pids_of<'a>(processes: impl IntoIterator<Item = &'a ScannedProcess>) -> Vec<u32> {
    processes.into_iter().map(|scanned| scanned.pid).collect()
}

pub fn ascending(pids: &HashSet<u32>) -> Vec<u32> {
    let mut pids: Vec<u32> = pids.iter().copied().collect();
    pids.sort_unstable();
    pids
}

/// The original writes an identity as `pid:start key`.
pub fn identity_text(identity: &ProcessIdentity) -> String {
    format!("{}:{}", identity.pid, identity.start_key)
}

pub fn identity(text: &str) -> ProcessIdentity {
    let (pid, start_key) = text.split_once(':').unwrap();
    ProcessIdentity {
        pid: pid.parse().unwrap(),
        start_key: start_key.to_owned(),
    }
}

pub const PLATFORMS: [(&str, Platform); 3] = [
    ("win32", Platform::Windows),
    ("darwin", Platform::MacOs),
    ("linux", Platform::Linux),
];

/// The recorder's disk: files in memory, a backslash counting as a slash, and no links.
pub struct RecordedFiles<'a>(pub &'a BTreeMap<String, String>);

impl Files for RecordedFiles<'_> {
    fn real_path(&self, path: &str) -> Option<String> {
        let folder = path.replace('\\', "/");
        let folder = folder.trim_end_matches('/');
        let is_there = |file: &String| file == folder || file.starts_with(&format!("{folder}/"));
        self.0.keys().any(is_there).then(|| path.to_owned())
    }

    fn is_file(&self, path: &str) -> bool {
        self.0.contains_key(&path.replace('\\', "/"))
    }
}
