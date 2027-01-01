//! What the agent's own home held at the last refresh of an account folder, as hashes, so that the next one can tell
//! a change made on the account from one made in the home.

use std::collections::BTreeSet;
use std::fmt::Write;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::accounts::JsonRecord;
use kangentic_agent_launch::text::without_byte_order_mark;
use kangentic_shared_domain::js;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::homes::folder::WritePrivateJson;
use crate::json::parse;

/// The record's name in an account folder.
pub const HOME_RECORD_FILE: &str = ".kangentic-home-record.json";

const RECORD_VERSION: u32 = 1;
/// The one part of a file that is judged whole.
const WHOLE_FILE_PART: &str = "file";
const RECORD_WRITE_SOURCE: &str = "agent_account_home_record";

/// The hash of each part.
pub type PartHashes = IndexMap<String, String>;
/// What the home held for an entry. `None` says that it had no such file.
pub type EntryRecord = Option<PartHashes>;

/// JSON with the keys of every object sorted, so that the same content always has the same text.
fn sorted_json(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(sorted_json).collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(members) => {
            let mut members: Vec<(&String, &Value)> = members.iter().collect();
            members.sort_by(|(left, _), (right, _)| js::compare_units(left, right));
            let members: Vec<String> = members
                .into_iter()
                .map(|(key, member)| {
                    let key = js::stringify(&Value::String(key.clone()));
                    format!("{key}:{}", sorted_json(member))
                })
                .collect();
            format!("{{{}}}", members.join(","))
        }
        plain => js::stringify(plain),
    }
}

fn hash_of(value: &Value) -> String {
    let digest = Sha256::digest(sorted_json(value));
    digest.iter().fold(String::new(), |mut digits, byte| {
        // Writing to a text cannot fail.
        let _ = write!(digits, "{byte:02x}");
        digits
    })
}

#[must_use]
pub fn hash_parts(parts: &JsonRecord) -> PartHashes {
    js::in_property_order(parts)
        .into_iter()
        .map(|(part, value)| (part.clone(), hash_of(value)))
        .collect()
}

/// A file as one part: its JSON, or its text when it holds none. The ends of its lines do not count.
#[must_use]
pub fn file_parts(text: &str) -> JsonRecord {
    let content = without_byte_order_mark(text);
    let part = match parse::<Value>(content) {
        Some(value) => json!({ "json": value }),
        None => json!({ "text": content.replace("\r\n", "\n") }),
    };
    JsonRecord::from_iter([(WHOLE_FILE_PART.to_owned(), part)])
}

/// The hash of a record made of the whole file.
#[must_use]
pub fn whole_file_hash(recorded: &EntryRecord) -> Option<&str> {
    let recorded = recorded.as_ref().filter(|recorded| recorded.len() == 1)?;
    recorded.get(WHOLE_FILE_PART).map(String::as_str)
}

/// What [`whole_file_hash`] is for a file that holds this JSON.
#[must_use]
pub fn whole_file_json_hash(value: &JsonRecord) -> String {
    hash_of(&json!({ "json": value }))
}

fn held_by(recorded: &EntryRecord) -> PartHashes {
    recorded.clone().unwrap_or_default()
}

/// How many parts the account changed that the refresh writes over. Nothing is judged without a record.
#[must_use]
pub fn count_replaced(
    recorded: Option<&EntryRecord>,
    current: &JsonRecord,
    next: &JsonRecord,
) -> usize {
    let Some(recorded) = recorded else {
        return 0;
    };
    let home_held = held_by(recorded);
    let (account_holds, refresh_writes) = (hash_parts(current), hash_parts(next));
    let parts: BTreeSet<&String> = home_held
        .keys()
        .chain(account_holds.keys())
        .chain(refresh_writes.keys())
        .collect();
    parts
        .into_iter()
        .filter(|part| {
            let held = account_holds.get(*part);
            held != home_held.get(*part) && held != refresh_writes.get(*part)
        })
        .count()
}

/// The parts that only the account changed since the record.
#[must_use]
pub fn account_own_parts(
    recorded: &EntryRecord,
    current: &JsonRecord,
    home: &JsonRecord,
) -> IndexSet<String> {
    let home_held = held_by(recorded);
    let (account_holds, home_holds) = (hash_parts(current), hash_parts(home));
    home_held
        .keys()
        .chain(account_holds.keys())
        .filter(|part| {
            let held = home_held.get(*part);
            account_holds.get(*part) != held && home_holds.get(*part) == held
        })
        .cloned()
        .collect()
}

/// The record of one account folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRecord {
    file_path: String,
    entries: IndexMap<String, EntryRecord>,
    linked_home: Option<String>,
    /// What the file held, to write it only after a change.
    loaded: String,
}

impl HomeRecord {
    /// Reads the record of the folder. One that is missing or cannot be read is an empty one.
    pub fn load(files: &(impl Files + ?Sized), platform: Platform, account_folder: &str) -> Self {
        let mut record = Self {
            file_path: platform.join(&[account_folder, HOME_RECORD_FILE]),
            entries: IndexMap::new(),
            linked_home: None,
            loaded: String::new(),
        };
        let parsed = files
            .read_text(&record.file_path)
            .ok()
            .and_then(|text| parse::<Value>(&text))
            .filter(|parsed| parsed["version"].as_f64() == Some(f64::from(RECORD_VERSION)));
        if let Some(parsed) = parsed {
            record.linked_home = parsed["linkedHome"]
                .as_str()
                .filter(|home| platform.is_absolute(home))
                .map(str::to_owned);
            record.entries = parsed["entries"]
                .as_object()
                .map(entries_of)
                .unwrap_or_default();
        }
        record.loaded = record.signature();
        record
    }

    fn signature(&self) -> String {
        sorted_json(&json!({ "entries": self.entries, "linkedHome": self.linked_home }))
    }

    /// What the home held for the entry, or `None` when nothing was ever recorded.
    #[must_use]
    pub fn get(&self, entry: &str) -> Option<&EntryRecord> {
        self.entries.get(entry)
    }

    pub fn set(&mut self, entry: &str, held: EntryRecord) {
        self.entries.insert(entry.to_owned(), held);
    }

    /// The home the folder's links were made to.
    #[must_use]
    pub fn linked_home(&self) -> Option<&str> {
        self.linked_home.as_deref()
    }

    pub fn set_linked_home(&mut self, home: String) {
        self.linked_home = Some(home);
    }

    /// Writes the record when something changed.
    pub fn save(&self, writer: &(impl WritePrivateJson + ?Sized)) {
        let is_empty = self.entries.is_empty() && self.linked_home.is_none();
        if is_empty || self.signature() == self.loaded {
            return;
        }
        let mut record = json!({ "version": RECORD_VERSION, "entries": self.entries });
        if let Some(home) = self.linked_home.as_ref().filter(|home| !home.is_empty()) {
            record["linkedHome"] = json!(home);
        }
        // The writer reports a failure. The next refresh then judges by the older record.
        let _written = writer.write_private_json(&self.file_path, &record, RECORD_WRITE_SOURCE);
    }
}

/// The entries of a record file. One that is neither hashes nor null is left out.
fn entries_of(entries: &JsonRecord) -> IndexMap<String, EntryRecord> {
    js::in_property_order(entries)
        .into_iter()
        .filter_map(|(entry, held)| {
            let held = match held {
                Value::Null => None,
                Value::Object(hashes) => Some(hashes_of(hashes)?),
                _ => return None,
            };
            Some((entry.clone(), held))
        })
        .collect()
}

fn hashes_of(hashes: &JsonRecord) -> Option<PartHashes> {
    js::in_property_order(hashes)
        .into_iter()
        .map(|(part, hash)| Some((part.clone(), hash.as_str()?.to_owned())))
        .collect()
}
