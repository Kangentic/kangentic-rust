//! The log files of the open project.

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_diagnostics::logs::append_queue::ROTATED_FILE_SUFFIX;
use kangentic_shared_domain::js;
use serde_json::Value;

use super::ask::{Answer, Ask, member};
use crate::loose::{is_below, is_truthy, parse_json};
use crate::reply::{Reply, Unexpected};

/// Where the logs are. Reading them blocks.
pub(super) struct Logs<'app> {
    pub files: &'app dyn Files,
    pub platform: Platform,
    /// Of the open project.
    pub root: &'app str,
    /// Today, in UTC.
    pub today: &'app str,
}

/// Which lines of a file to answer with.
struct LineFilter {
    since: Option<String>,
    /// Members that have to hold this text.
    equal: Vec<(&'static str, String)>,
    limit: usize,
}

impl LineFilter {
    fn new(ask: &Ask, names: &[&'static str]) -> Self {
        let equal = names
            .iter()
            .filter_map(|name| Some((*name, ask.text(name)?)));
        Self {
            since: ask.text("since"),
            equal: equal.collect(),
            limit: ask.limit("limit", 200, 2000) as usize,
        }
    }

    /// As in the original, a line that is only `null` fails the whole request.
    fn keeps(&self, entry: &Value) -> Result<bool, Unexpected> {
        if let Some(since) = &self.since
            && let Some(Value::String(at)) = member(entry, "ts")?
            && js::compare_units(at, since).is_lt()
        {
            return Ok(false);
        }
        for (name, wanted) in &self.equal {
            if member(entry, name)?.and_then(Value::as_str) != Some(wanted) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The newest of the lines that count.
    fn of(&self, entries: Vec<Value>) -> Answer {
        let mut kept = Vec::new();
        for entry in entries {
            if self.keeps(&entry)? {
                kept.push(entry);
            }
        }
        Ok(Reply::ok(&newest(&kept, self.limit)))
    }
}

/// `items.slice(-limit)`
pub(super) fn newest<Item>(items: &[Item], limit: usize) -> &[Item] {
    &items[items.len().saturating_sub(limit)..]
}

impl Logs<'_> {
    fn path(&self, name: &str) -> String {
        self.platform.join(&[self.root, ".kangentic", "logs", name])
    }

    fn date(&self, ask: &Ask) -> String {
        ask.parameter("date")
            .unwrap_or_else(|| self.today.to_owned())
    }

    /// `readJsonLines(filePath)`: a line that does not read is left out, and so is a file.
    fn lines(&self, path: &str) -> Vec<Value> {
        let text = self.files.read_text(path).unwrap_or_default();
        let lines = text.split('\n').filter(|line| !js::trim(line).is_empty());
        lines.filter_map(|line| parse_json(line).ok()).collect()
    }

    /// `GET /logs`
    pub fn log(&self, ask: &Ask) -> Answer {
        let file = self.path(&format!("{}.log", self.date(ask)));
        LineFilter::new(ask, &["level", "source"]).of(self.lines(&file))
    }

    /// `GET /ipc-log`
    pub fn ipc_log(&self, ask: &Ask) -> Answer {
        let file = self.path(&format!("ipc-{}.jsonl", self.date(ask)));
        let mut entries = self.lines(&format!("{file}{ROTATED_FILE_SUFFIX}"));
        entries.extend(self.lines(&file));
        LineFilter::new(ask, &["channel"]).of(entries)
    }

    /// `GET /crashes`, the newest first.
    pub fn crashes(&self, ask: &Ask) -> Answer {
        let directory = self.path("crashes");
        let mut names = self.files.names_in(&directory).unwrap_or_default();
        names.retain(|name| name.ends_with(".json"));
        names.sort_by(|left, right| js::compare_units(right, left));
        let since = ask.text("since");
        let read = |name: &String| -> Option<Value> {
            let text = self
                .files
                .read_text(&self.platform.join(&[&directory, name]))
                .ok()?;
            let record: Value = parse_json(&text).ok()?;
            if let Some(since) = &since {
                let at = member(&record, "ts").ok()?;
                if at.is_some_and(|at| is_truthy(Some(at)) && is_below(at, since)) {
                    return None;
                }
            }
            Some(record)
        };
        let limit = ask.limit("limit", 10, 50) as usize;
        let records: Vec<Value> = names.iter().filter_map(read).take(limit).collect();
        Ok(Reply::ok(&records))
    }
}
