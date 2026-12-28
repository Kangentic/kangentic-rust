//! `slash-command-verifier.ts`: whether Claude took a command the app typed, by its conversation.
//!
//! An Enter can get lost while a picker is open. The next command then lands behind the first, and Claude reads both as
//! one. So a command counts only when the conversation has it alone, with just its own arguments.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_claude::Machine;
use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_pty_lifecycle::terminal_submit::InjectionVerifyMode;
use kangentic_shared_domain::js;
use serde_json::{Map, Value};

use crate::{blocking, held, pattern};

type Entry = Map<String, Value>;

/// `SlashVerifierOptions`: how long to go on looking, and how often.
#[derive(Debug, Clone, Copy)]
pub struct VerifyWait {
    pub timeout: Duration,
    pub poll_interval: Duration,
}

/// How far Claude's clock may be behind.
const WATERMARK_TOLERANCE_MS: i64 = 50;

const MISS_LOG_INTERVAL_MS: i64 = 500;
const MISS_LOG_SLOW_INTERVAL_MS: i64 = 5_000;
const MISS_LOG_TIGHT_LINES: u32 = 10;
const MISS_LOG_KEY_TTL_MS: i64 = 60_000;

fn text_in<'a>(entry: &'a Entry, key: &str) -> Option<&'a str> {
    entry.get(key)?.as_str()
}

/// A command and its arguments.
#[derive(Debug, PartialEq, Eq)]
struct SlashCommand {
    name: String,
    args: String,
}

impl SlashCommand {
    fn parse(command: &str) -> Option<Self> {
        if !command.starts_with('/') {
            return None;
        }
        let (name, args) = js::trim(command)
            .split_once(' ')
            .unwrap_or((js::trim(command), ""));
        Some(Self {
            name: name.to_owned(),
            args: js::trim(args).to_owned(),
        })
    }

    /// The command an entry names, in the entry itself or in its message.
    fn of(entry: &Entry) -> Option<Self> {
        pattern!(NAME, r"<command-name>([^<]*)<\/command-name>");
        pattern!(ARGS, r"<command-args>([\s\S]*?)<\/command-args>");
        let message = entry
            .get("message")
            .and_then(|message| message.get("content"));
        let texts = [text_in(entry, "content"), message.and_then(Value::as_str)];
        texts.into_iter().flatten().find_map(|text| {
            let name = js::trim(NAME.group(text, 1)?).to_owned();
            let args = js::trim(ARGS.group(text, 1).unwrap_or_default()).to_owned();
            Some(Self { name, args })
        })
    }

    fn written(&self) -> String {
        if self.args.is_empty() {
            self.name.clone()
        } else {
            format!("{} {}", self.name, self.args)
        }
    }
}

/// What Claude put into its queue of messages, because it was busy.
fn queued_text(entry: &Entry) -> Option<&str> {
    let is_queued = text_in(entry, "type") == Some("queue-operation")
        && text_in(entry, "operation") == Some("enqueue");
    text_in(entry, "content").filter(|_| is_queued)
}

/// The text of a turn of the user.
fn user_text(entry: &Entry) -> Option<String> {
    if text_in(entry, "type") != Some("user") {
        return None;
    }
    match entry.get("message")?.as_object()?.get("content")? {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => {
            let blocks = blocks.iter().filter_map(Value::as_object);
            let texts = blocks.filter(|block| text_in(block, "type") == Some("text"));
            let texts: Vec<_> = texts.filter_map(|block| text_in(block, "text")).collect();
            (!texts.is_empty()).then(|| texts.concat())
        }
        _ => None,
    }
}

fn is_submission_of(entry: &Entry, expected: &str) -> bool {
    if let Some(queued) = queued_text(entry) {
        return js::trim(queued) == expected;
    }
    // Other arguments than were sent make it another message.
    if let Some(command) = SlashCommand::of(entry) {
        return js::trim(&command.written()) == expected;
    }
    user_text(entry).is_some_and(|text| js::trim(&text) == expected)
}

/// Why a look found nothing, for the log.
struct Miss {
    stop: String,
    newest_ms: Option<i64>,
    scanned: usize,
}

struct LoggedMiss {
    logged_at_ms: i64,
    lines: u32,
}

fn iso(ms: Option<i64>) -> String {
    let time = ms.and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok());
    time.map_or_else(|| "none".to_owned(), js::to_iso_string)
}

/// `createSlashCommandVerifier`. The app has one for all sessions.
pub struct SlashCommandVerifier {
    machine: Machine,
    tails: Arc<TranscriptTailCache>,
    misses: Mutex<IndexMap<String, LoggedMiss>>,
}

impl std::fmt::Debug for SlashCommandVerifier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SlashCommandVerifier")
            .finish_non_exhaustive()
    }
}

impl SlashCommandVerifier {
    /// `tails` is the one all agents share.
    #[must_use]
    pub fn new(machine: Machine, tails: Arc<TranscriptTailCache>) -> Self {
        Self {
            machine,
            tails,
            misses: Mutex::default(),
        }
    }

    /// One look at the conversation. `sent_at_ms` is when the first Enter for the command was pressed. It blocks.
    #[must_use]
    pub fn verify(
        &self,
        path: &str,
        command: &str,
        sent_at_ms: i64,
        mode: InjectionVerifyMode,
    ) -> bool {
        match mode {
            InjectionVerifyMode::None => false,
            InjectionVerifyMode::Submitted => {
                let expected = js::trim(command);
                self.scan(path, command, sent_at_ms, |entry| {
                    is_submission_of(entry, expected)
                })
            }
            // The conversation never shows a text that is no command in that way.
            InjectionVerifyMode::CommandMatch => {
                SlashCommand::parse(command).is_none_or(|command| {
                    self.scan(path, &command.written(), sent_at_ms, |entry| {
                        SlashCommand::of(entry).is_some_and(|found| found == command)
                    })
                })
            }
        }
    }

    /// The same with `timeoutMs`: looks until the command is there or the time is over.
    pub async fn verify_within(
        self: &Arc<Self>,
        path: &str,
        command: &str,
        sent_at_ms: i64,
        mode: InjectionVerifyMode,
        wait: VerifyWait,
    ) -> bool {
        let look = || {
            let (verifier, path, command) = (Arc::clone(self), path.to_owned(), command.to_owned());
            blocking(move || verifier.verify(&path, &command, sent_at_ms, mode))
        };
        if mode != InjectionVerifyMode::CommandMatch {
            return look().await;
        }
        if SlashCommand::parse(command).is_none() {
            return true;
        }
        let deadline = tokio::time::Instant::now() + wait.timeout;
        while tokio::time::Instant::now() < deadline {
            if look().await {
                return true;
            }
            tokio::time::sleep(wait.poll_interval).await;
        }
        false
    }

    /// Looks through the end of the conversation, the last entry first, back to when the command was sent.
    fn scan(
        &self,
        path: &str,
        command: &str,
        sent_at_ms: i64,
        matches: impl Fn(&Entry) -> bool,
    ) -> bool {
        let watermark_ms = sent_at_ms - WATERMARK_TOLERANCE_MS;
        let (mut newest_ms, mut scanned) = (None, 0);
        let mut stop = "unreadable".to_owned();
        if let Some(lines) = self.tails.read_lines(&*self.machine.disk, path) {
            "exhausted".clone_into(&mut stop);
            for entry in lines
                .iter()
                .rev()
                .filter_map(|line| crate::json_object(line))
            {
                scanned += 1;
                let time = text_in(&entry, "timestamp");
                let time_ms = time.and_then(|time| js::parse_date(time, &self.machine.zone));
                newest_ms = newest_ms.or(time_ms);
                if time_ms.is_some_and(|time_ms| time_ms < watermark_ms) {
                    stop = format!("watermark ({} @ {})", describe_entry(&entry), iso(time_ms));
                    break;
                }
                if matches(&entry) {
                    return true;
                }
            }
        }
        let miss = Miss {
            stop,
            newest_ms,
            scanned,
        };
        self.log_miss(path, command, watermark_ms, &miss);
        false
    }

    /// Says why nothing was found, now and then: the app looks every 25 ms.
    fn log_miss(&self, path: &str, command: &str, watermark_ms: i64, miss: &Miss) {
        let now_ms = self.machine.clock.now_ms();
        let key = format!("{path}\n{command}");
        let mut misses = held(&self.misses);
        let previous = misses.get(&key);
        let lines = previous.map_or(0, |previous| previous.lines);
        let interval_ms = if lines >= MISS_LOG_TIGHT_LINES {
            MISS_LOG_SLOW_INTERVAL_MS
        } else {
            MISS_LOG_INTERVAL_MS
        };
        if previous.is_some_and(|previous| now_ms - previous.logged_at_ms < interval_ms) {
            return;
        }
        let logged = LoggedMiss {
            logged_at_ms: now_ms,
            lines: lines + 1,
        };
        misses.insert(key, logged);
        misses.retain(|_, miss| now_ms - miss.logged_at_ms <= MISS_LOG_KEY_TTL_MS);
        drop(misses);
        tracing::info!(
            "[slash-verifier] \"{command}\" not yet in {}: stop={}, watermark={}, newest={}, scanned={}",
            self.machine.platform.basename(path),
            miss.stop,
            iso(Some(watermark_ms)),
            iso(miss.newest_ms),
            miss.scanned,
        );
    }
}

fn describe_entry(entry: &Entry) -> String {
    let kind = text_in(entry, "type").unwrap_or("?");
    let more = text_in(entry, "subtype").or_else(|| text_in(entry, "operation"));
    match more.filter(|more| !more.is_empty()) {
        Some(more) => format!("{kind}/{more}"),
        None => kind.to_owned(),
    }
}
