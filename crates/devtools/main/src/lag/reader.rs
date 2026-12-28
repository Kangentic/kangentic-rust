//! Reads the journals back: which launches there are, and what one of them recorded.
//!
//! The lines are kept as the JSON they are. A newer build may have written them, and whoever asked gets what is
//! there. Everything here waits for the disk.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{Files, is_not_found};
use kangentic_diagnostics::append_queue::ROTATED_FILE_SUFFIX;
use kangentic_shared_domain::js;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};

use super::journal::{LAUNCH_FILE_SUFFIX, RUN_FILE_SUFFIX};
use crate::iso_string;
use crate::loose::parse_json;

/// How many launches stay on disk.
pub const KEEP_LAUNCHES: usize = 30;
const DEFAULT_MAX_RECORDS: usize = 500;

static LAUNCH_ID: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"^([0-9]{4}-[0-9]{2}-[0-9]{2})T([0-9]{2})-([0-9]{2})-([0-9]{2})-([0-9]{3})Z-[0-9]+$",
    )
    .ok()
});

/// One launch that left a journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LagJournalLaunch {
    pub id: String,
    pub started_at: String,
    pub last_write_at: String,
    pub bytes: u64,
    /// Whether it is the one that runs now.
    pub current: bool,
}

/// What a launch recorded. The lists hold the newest records and `counts` counts them all.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LagJournalReport {
    pub launch_id: String,
    pub launch: Option<Value>,
    pub startup: Option<Value>,
    pub exit: Option<Value>,
    pub first_record_at: Option<String>,
    pub last_record_at: Option<String>,
    pub counts: IndexMap<String, u64>,
    pub unreadable_lines: u64,
    pub truncated: bool,
    pub stalls: Vec<Value>,
    pub spikes: Vec<Value>,
    pub spans: Vec<Value>,
    pub windows: Vec<Value>,
    pub long_frames: Vec<Value>,
}

/// Which part of a launch to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadLaunch {
    /// The first and the last time, both included.
    pub since: Option<String>,
    pub until: Option<String>,
    /// How many of each kind, 500 without.
    pub max_records: Option<usize>,
}

/// The folder the journals are in.
#[derive(Clone)]
pub struct LagJournals {
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    pub directory: String,
}

fn launch_id_of_file(name: &str) -> Option<&str> {
    let rotated = format!("{RUN_FILE_SUFFIX}{ROTATED_FILE_SUFFIX}");
    let suffixes = [LAUNCH_FILE_SUFFIX, &rotated, RUN_FILE_SUFFIX];
    let id = suffixes
        .into_iter()
        .find_map(|suffix| name.strip_suffix(suffix))?;
    LAUNCH_ID.as_ref()?.is_match(id).then_some(id)
}

fn started_at_of(launch_id: &str) -> String {
    let parts = LAUNCH_ID
        .as_ref()
        .and_then(|pattern| pattern.captures(launch_id));
    parts.map_or_else(String::new, |parts| {
        format!(
            "{}T{}:{}:{}.{}Z",
            &parts[1], &parts[2], &parts[3], &parts[4], &parts[5]
        )
    })
}

/// A line with every member its type needs. A type nobody knows needs none.
fn journal_line(text: &str) -> Option<Map<String, Value>> {
    let Ok(Value::Object(line)) = parse_json(text) else {
        return None;
    };
    // An array counts as a record too.
    let is_record =
        |name: &str| (line.get(name)).is_some_and(|value| value.is_object() || value.is_array());
    let is_number = |name: &str| line.get(name).is_some_and(Value::is_number);
    let is_text = |name: &str| line.get(name).is_some_and(Value::is_string);
    let is_whole = is_text("at")
        && match line.get("type")?.as_str()? {
            "launch" => is_record("versions"),
            "startup" => line.get("marks").is_some_and(Value::is_array),
            "spike" => is_number("lagMs"),
            "span" => is_text("label") && is_number("ms"),
            "window" => is_number("maxMs"),
            "stall" => is_record("summary"),
            "long-frame" => is_record("frame"),
            "exit" => is_text("reason"),
            _ => true,
        };
    is_whole.then_some(line)
}

/// The named members, in this order, without the ones that are not there.
fn members(line: &Map<String, Value>, names: &[&str]) -> Value {
    let member = |name: &&str| Some(((*name).to_owned(), line.get(*name)?.clone()));
    Value::Object(names.iter().filter_map(member).collect())
}

impl LagJournalReport {
    fn read(&mut self, text: &str, options: &ReadLaunch) {
        let Some(mut line) = journal_line(text) else {
            self.unreadable_lines += 1;
            return;
        };
        let text_of = |name: &str| line.get(name).and_then(Value::as_str).unwrap_or_default();
        let (kind, at) = (text_of("type").to_owned(), text_of("at").to_owned());
        match kind.as_str() {
            "launch" => return self.launch = Some(Value::Object(line)),
            "startup" => return self.startup = line.remove("marks"),
            "exit" => return self.exit = Some(members(&line, &["at", "reason"])),
            _ => {}
        }
        let given = |time: &Option<String>| time.clone().filter(|time| !time.is_empty());
        if given(&options.since).is_some_and(|since| js::compare_units(&at, &since).is_lt())
            || given(&options.until).is_some_and(|until| js::compare_units(&at, &until).is_gt())
        {
            return;
        }
        if (self.first_record_at.as_ref()).is_none_or(|first| js::compare_units(&at, first).is_lt())
        {
            self.first_record_at = Some(at.clone());
        }
        if (self.last_record_at.as_ref()).is_none_or(|last| js::compare_units(&at, last).is_gt()) {
            self.last_record_at = Some(at);
        }
        let (list, record) = match kind.as_str() {
            "stall" => (&mut self.stalls, line.remove("summary")),
            "spike" => (
                &mut self.spikes,
                Some(members(&line, &["at", "process", "lagMs"])),
            ),
            "span" => (
                &mut self.spans,
                Some(members(&line, &["at", "process", "label", "ms"])),
            ),
            "long-frame" => (&mut self.long_frames, line.remove("frame")),
            "window" => {
                let has_note = match line.get("note") {
                    None | Some(Value::Null | Value::Bool(false)) => false,
                    Some(note) => note.as_str() != Some("") && note.as_f64() != Some(0.0),
                };
                let mut names = vec!["at", "process", "maxMs", "p99Ms", "meanMs"];
                names.extend(has_note.then_some("note"));
                (&mut self.windows, Some(members(&line, &names)))
            }
            _ => {
                *self.counts.entry(kind).or_default() += 1;
                return;
            }
        };
        *self.counts.entry(kind).or_default() += 1;
        list.extend(record);
        if list.len() > options.max_records.unwrap_or(DEFAULT_MAX_RECORDS) {
            list.remove(0);
            self.truncated = true;
        }
    }
}

impl LagJournals {
    fn names(&self) -> io::Result<Vec<String>> {
        match self.files.names_in(&self.directory) {
            Err(error) if is_not_found(&error) => Ok(Vec::new()),
            names => names,
        }
    }

    fn path(&self, name: &str) -> String {
        self.platform.join(&[&self.directory, name])
    }

    /// `listLaunches(directory, currentLaunchId)`: the newest first.
    pub fn list(&self, current: Option<&str>) -> io::Result<Vec<LagJournalLaunch>> {
        let mut launches = BTreeMap::<String, (u64, i128)>::new();
        for name in self.names()? {
            let Some(id) = launch_id_of_file(&name) else {
                continue;
            };
            // Gone since the folder was read.
            let Ok(stat) = self.files.stat(&self.path(&name)) else {
                continue;
            };
            let (bytes, last_write) = launches.entry(id.to_owned()).or_default();
            *bytes += stat.size;
            *last_write = stat.modified_ns.max(*last_write);
        }
        let launch = |(id, (bytes, last_write)): (String, (u64, i128))| LagJournalLaunch {
            started_at: started_at_of(&id),
            last_write_at: iso_string(i64::try_from(last_write / 1_000_000).unwrap_or_default()),
            bytes,
            current: current == Some(&id),
            id,
        };
        Ok(launches.into_iter().rev().map(launch).collect())
    }

    /// `resolveLaunchId(directory, selector, currentLaunchId)`: `current`, `previous` or an id.
    pub fn resolve(&self, selector: &str, current: Option<&str>) -> io::Result<Option<String>> {
        let launches = self.list(current)?;
        let launch = launches.into_iter().find(|launch| match selector {
            "current" => launch.current,
            "previous" => !launch.current,
            id => launch.id == id,
        });
        Ok(launch.map(|launch| launch.id))
    }

    /// `readLaunch(directory, launchId, options)`
    pub fn read(&self, launch_id: &str, options: &ReadLaunch) -> io::Result<LagJournalReport> {
        let mut report = LagJournalReport {
            launch_id: launch_id.to_owned(),
            ..LagJournalReport::default()
        };
        let rotated = format!("{RUN_FILE_SUFFIX}{ROTATED_FILE_SUFFIX}");
        for suffix in [LAUNCH_FILE_SUFFIX, &rotated, RUN_FILE_SUFFIX] {
            let text = match self
                .files
                .read_text(&self.path(&format!("{launch_id}{suffix}")))
            {
                Err(error) if is_not_found(&error) => continue,
                text => text?,
            };
            // Node ends a line at each of these.
            for line in text.split(['\n', '\r', '\u{2028}', '\u{2029}']) {
                if !line.is_empty() {
                    report.read(line, options);
                }
            }
        }
        Ok(report)
    }

    /// `pruneLaunches(directory, keep)`: removes the oldest launches, and answers with the ids that are gone.
    pub fn prune(&self, keep: usize) -> io::Result<Vec<String>> {
        let names = self.names()?;
        let ids: BTreeSet<&str> = names
            .iter()
            .filter_map(|name| launch_id_of_file(name))
            .collect();
        let old: BTreeSet<&str> = ids.into_iter().rev().skip(keep).collect();
        let mut gone = old.clone();
        for name in &names {
            let Some(id) = launch_id_of_file(name).filter(|id| old.contains(id)) else {
                continue;
            };
            let removed = self.files.remove_file(&self.path(name));
            // It is open somewhere, so the launch is still there. The next start tries again.
            if removed.is_err_and(|error| !is_not_found(&error)) {
                gone.remove(id);
            }
        }
        Ok(gone.into_iter().map(str::to_owned).collect())
    }
}
