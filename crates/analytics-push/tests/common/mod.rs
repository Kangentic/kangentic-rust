//! Fakes for what the crate reaches outside for.
#![allow(dead_code, reason = "each test file uses some of them")]

use std::collections::BTreeMap;
use std::fmt::{Debug, Write as _};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kangentic_analytics_push::analytics::redact::ReplaceFolder;
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_analytics_push::analytics::run_uptime::{AtomicWriteJson, QuitBy, RunUptime};
use kangentic_analytics_push::mobile_bridge::report::{BridgeReport, BridgeReports};
use kangentic_analytics_push::outside::{Clock, Files};
use kangentic_port_fixtures::Case;
use regex::Regex;
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span;
use tracing::subscriber::DefaultGuard;
use tracing::{Dispatch, Event, Metadata, Subscriber};

pub const CRATE: &str = env!("CARGO_MANIFEST_DIR");

pub fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(CRATE, fixture)
}

/// 2026-01-01T23:30:00.000Z, the start of every recorded state machine.
pub const START: i64 = 1_767_310_200_000;

/// The original's value, which a recording checks.
pub const SQLITE_BUSY_REPORT_DELAY_MS: i64 = 10_000;

pub fn tags<const COUNT: usize>(tags: [(&str, &str); COUNT]) -> Tags {
    tags.into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Every way to write one character of a folder's name: as it is, encoded, or a space as a plus sign.
fn spellings(character: char) -> String {
    let plain = regex::escape(&character.to_string());
    if character.is_ascii_alphanumeric() || "_.-".contains(character) {
        return plain;
    }
    let mut bytes = [0; 4];
    let encoded: String = character
        .encode_utf8(&mut bytes)
        .bytes()
        .map(|byte| format!("%(?i:{byte:02X})"))
        .collect();
    let plus = if character == ' ' { r"|\+" } else { "" };
    format!("(?:{plain}|{encoded}{plus})")
}

/// Stands in for `pathPattern` of `stderr-tail.ts`, which another crate ports.
pub fn path_patterns(folder: &str, case_insensitive: bool) -> Option<ReplaceFolder> {
    let folder = folder.trim_end_matches(['\\', '/']);
    if folder.is_empty() {
        return None;
    }
    let separator = r"(?:[\\/]|%2[Ff]|%5[Cc])+";
    let one_separator = Regex::new(r"[\\/]+").unwrap();
    let segments: Vec<String> = one_separator
        .split(folder)
        .map(|segment| segment.chars().map(spellings).collect())
        .collect();
    let flags = if case_insensitive { "(?i)" } else { "" };
    let pattern = Regex::new(&format!("{flags}{}", segments.join(separator))).unwrap();
    Some(Box::new(move |text, replacement| {
        let (mut redacted, mut done, mut from) = (String::new(), 0, 0);
        while let Some(found) = pattern.find_at(text, from) {
            let next = text[found.end()..].chars().next();
            // `(?![\w-])`: a longer name is another folder.
            if next.is_some_and(|next| next.is_ascii_alphanumeric() || "_-".contains(next)) {
                from = found.start() + text[found.start()..].chars().next().unwrap().len_utf8();
                continue;
            }
            redacted.push_str(&text[done..found.start()]);
            redacted.push_str(replacement);
            (done, from) = (found.end(), found.end());
        }
        redacted + &text[done..]
    }))
}

/// A clock a test moves.
pub struct FakeClock(AtomicI64);

impl FakeClock {
    pub fn at(now: i64) -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(now)))
    }

    pub fn wait(&self, milliseconds: i64) {
        self.0.fetch_add(milliseconds, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The recorder's clock: [`START`], and then tokio's paused time.
pub struct PausedClock(tokio::time::Instant);

impl PausedClock {
    pub fn start() -> Arc<Self> {
        Arc::new(Self(tokio::time::Instant::now()))
    }

    pub fn elapsed(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }
}

impl Clock for PausedClock {
    fn now(&self) -> i64 {
        START + self.elapsed()
    }
}

/// Lets every task that can go on do so.
pub async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

/// Moves paused time in steps, as the recorder does. A timer reads the time its step ends at.
pub async fn wait(milliseconds: i64, step: i64) {
    let mut left = milliseconds;
    while left > 0 {
        let now = u64::try_from(left.min(step)).unwrap();
        tokio::time::advance(Duration::from_millis(now)).await;
        settle().await;
        left -= step;
    }
}

/// Keeps reports as the recorder writes them.
#[derive(Default)]
pub struct KeptReports(Mutex<Vec<Value>>);

impl KeptReports {
    pub fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }
}

impl BridgeReports for KeptReports {
    fn report(&self, report: BridgeReport) {
        let tags: Value = report
            .tags
            .iter()
            .map(|(key, tag)| (*key, tag.as_str()))
            .collect();
        self.0.lock().unwrap().push(json!({
            "name": report.failure.name,
            "cause": report.failure.cause.map(|cause| cause.name),
            "tags": tags,
            "fingerprint": report.fingerprint,
        }));
    }
}

/// Keeps the lines of the log, as the recorder writes them.
#[derive(Clone, Default)]
pub struct KeptLog(pub Arc<Mutex<Vec<String>>>);

impl KeptLog {
    /// Keeps what this thread logs until the guard is dropped.
    pub fn keep_here(&self) -> DefaultGuard {
        // With one subscriber alone, tracing asks the thread that reaches a line first whether anyone wants it,
        // and keeps that answer for every thread. With a second one it asks them all.
        static SECOND: OnceLock<Dispatch> = OnceLock::new();
        SECOND.get_or_init(|| Dispatch::new(Self::default()));
        tracing::subscriber::set_default(self.clone())
    }
}

struct MessageOf(String);

impl Visit for MessageOf {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        match field.name() {
            "message" => write!(self.0, "{value:?}").unwrap(),
            name => write!(self.0, " {name}={value:?}").unwrap(),
        }
    }
}

impl Subscriber for KeptLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event()
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}

    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        let level = match *event.metadata().level() {
            tracing::Level::INFO => "log ",
            tracing::Level::WARN => "warn ",
            _ => return,
        };
        let mut message = MessageOf(level.to_owned());
        event.record(&mut message);
        self.0.lock().unwrap().push(message.0);
    }

    fn enter(&self, _span: &span::Id) {}

    fn exit(&self, _span: &span::Id) {}
}

/// Files in memory, as the recorder keeps them. A folder is there while a file is in it.
#[derive(Default)]
pub struct MemoryFiles(Mutex<BTreeMap<String, String>>);

impl MemoryFiles {
    pub fn with(files: &BTreeMap<String, String>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(files.clone())))
    }

    pub fn all(&self) -> BTreeMap<String, String> {
        self.0.lock().unwrap().clone()
    }

    fn key(path: &Path) -> String {
        path.to_str().unwrap().replace('\\', "/")
    }
}

impl Files for MemoryFiles {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let files = self.0.lock().unwrap();
        let text = files.get(&Self::key(path));
        text.map(|text| text.clone().into_bytes())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        let key = Self::key(path);
        let folder = &key[..=key.rfind('/').unwrap()];
        let mut files = self.0.lock().unwrap();
        if !files.keys().any(|file| file.starts_with(folder)) {
            return Err(io::ErrorKind::NotFound.into());
        }
        files.insert(key, text.to_owned());
        Ok(())
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        let keep = format!("{}/.folder", Self::key(path));
        self.0.lock().unwrap().insert(keep, String::new());
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut files = self.0.lock().unwrap();
        let text = files.remove(&Self::key(from));
        let text = text.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        files.insert(Self::key(to), text);
        Ok(())
    }
}

/// Stands in for app-config's `atomicWriteJson`: the same text, in one step.
pub fn atomic_write(files: &Arc<MemoryFiles>) -> AtomicWriteJson {
    let files = Arc::clone(files);
    Box::new(move |path, value: &Value| {
        let text = serde_json::to_string_pretty(value).unwrap();
        files.write(path, &format!("{text}\n"))
    })
}

pub fn run_uptime(files: &Arc<MemoryFiles>, quit_by: Arc<Mutex<QuitBy>>) -> Arc<RunUptime> {
    let noted = Box::new(move || *quit_by.lock().unwrap());
    Arc::new(RunUptime::new(
        Arc::clone(files) as Arc<dyn Files>,
        atomic_write(files),
        noted,
    ))
}

/// One step of a recorded state machine: `[name, first, second]`.
pub struct Step(Vec<Value>);

impl Step {
    pub fn new(step: Value) -> Self {
        Self(serde_json::from_value(step).unwrap())
    }

    pub fn name(&self) -> &str {
        self.0[0].as_str().unwrap()
    }

    pub fn value(&self, index: usize) -> &Value {
        self.0.get(index).unwrap_or(&Value::Null)
    }

    pub fn text(&self, index: usize) -> &str {
        self.value(index).as_str().unwrap()
    }

    pub fn number(&self, index: usize) -> i64 {
        #[expect(clippy::cast_possible_truncation, reason = "recorded times are whole")]
        self.value(index).as_f64().map(|number| number as i64).unwrap()
    }
}

pub fn steps(case: &Case, index: usize) -> Vec<Step> {
    case.argument::<Vec<Vec<Value>>>(index)
        .into_iter()
        .map(Step)
        .collect()
}
