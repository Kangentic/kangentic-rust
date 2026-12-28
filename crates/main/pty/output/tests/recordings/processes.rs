//! Reads the process tables of the recordings, which hold the original's own field names.

use std::collections::{BTreeMap, HashMap, HashSet};

use kangentic_pty_output::process_tag::paths::{Files, Platform};
use kangentic_pty_output::process_tag::scan::{
    CommitRead, LocalConnectionRead, ProcessIdentity, ProcessScan, ReaderError, ScanStep,
    ScannedProcess,
};
use serde::Deserialize;
use serde_json::{Value, json};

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
                Some(bytes) => bytes
                    .as_u64()
                    .map_or(CommitRead::Unreadable, CommitRead::Bytes),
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

/// A scan as `shownScan` in the recorder writes it.
pub fn shown_scan(scan: &ProcessScan) -> Value {
    // The tag is all that a scan keeps of an environment. Each recorded one has another variable in it.
    let kept = format!("{scan:?}");
    for variable in ["PATH=", "HOME=", "TOKEN=", "P\\0A\\0T\\0H"] {
        assert!(!kept.contains(variable), "{variable} is kept: {kept}");
    }
    let shown = |scanned: &ScannedProcess| {
        let flags = [
            (scanned.environment_withheld, "withheld"),
            (scanned.environment_unreadable, "unreadable"),
            (scanned.exited, "exited"),
        ];
        let flags: Vec<&str> = flags
            .iter()
            .filter(|(is_set, _)| *is_set)
            .map(|(_, name)| *name)
            .collect();
        json!({
            "pid": scanned.pid,
            "parent": scanned.parent_pid,
            "startKey": scanned.start_key,
            "startedAtMs": scanned.started_at_ms,
            "tag": scanned.tag,
            "folder": scanned.working_directory,
            "flags": flags,
            "role": scanned.role,
            "commit": match scanned.commit {
                CommitRead::NotRead => json!("not read"),
                CommitRead::Unreadable => json!("unreadable"),
                CommitRead::Bytes(bytes) => json!(bytes),
            },
        })
    };
    json!({
        "processes": scan.processes.iter().map(shown).collect::<Vec<Value>>(),
        "unreadableCount": scan.unreadable_count,
    })
}

/// The name the original gives a step.
pub fn step_name(step: ScanStep) -> &'static str {
    match step {
        ScanStep::ProcessList => "process_list",
        ScanStep::WindowList => "window_list",
        ScanStep::ConnectionList => "connection_list",
    }
}

/// The connections, or the step that failed.
pub fn shown_connections(read: Result<LocalConnectionRead, ReaderError>) -> Value {
    match read {
        Ok(read) => json!(read),
        Err(error) => json!({ "failed": error.step.map(step_name) }),
    }
}

/// Labels as pairs, by pid.
pub fn shown_labels(labels: HashMap<u32, String>) -> Value {
    json!(
        labels
            .into_iter()
            .collect::<BTreeMap<_, _>>()
            .into_iter()
            .collect::<Vec<_>>()
    )
}
