//! Whether a text the app typed became a message of the user.
//!
//! The answer decides whether a session is started again, which ends the work in it. So the text has to be the
//! whole message: two texts that ran into one another are none of them. An agent may use this only when it
//! writes a message down as it is sent, not when its turn ends. A file that is not there yet means "not yet".

use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_shared_types::SubmissionContext;

use crate::bounded::{BoundedLruOptions, touch_bounded};
use crate::disk::{Disk, text_of};
use crate::js;

/// How much of a conversation's end is read.
pub const TAIL_BYTES: u64 = 256 * 1024;
/// How many conversations keep their end.
pub const TAIL_CACHE_LIMIT: usize = 32;

/// How far the agent's clock may be behind.
const SENT_AT_TOLERANCE_MS: f64 = 50.0;

#[derive(Debug)]
struct HeldTail {
    size: u64,
    modified_ns: i128,
    lines: Arc<[String]>,
}

/// The ends of the conversations that are being watched. The app holds one for all agents.
///
/// The app looks every 25 ms, far more often than an agent writes.
#[derive(Debug, Default)]
pub struct TranscriptTailCache {
    by_path: Mutex<IndexMap<String, HeldTail>>,
}

impl TranscriptTailCache {
    /// The last whole lines of a file, or `None` when it cannot be read.
    pub fn read_lines(&self, disk: &dyn Disk, path: &str) -> Option<Arc<[String]>> {
        let stat = disk.stat(path).ok()?;
        let held = {
            let mut by_path = self.by_path.lock().unwrap_or_else(PoisonError::into_inner);
            by_path.shift_remove(path)
        };
        let held = match held {
            Some(held) if held.size == stat.size && held.modified_ns == stat.modified_ns => held,
            _ => HeldTail {
                size: stat.size,
                modified_ns: stat.modified_ns,
                lines: tail_lines(disk, path, stat.size)?,
            },
        };
        let lines = Arc::clone(&held.lines);
        let options = BoundedLruOptions {
            limit: TAIL_CACHE_LIMIT,
            byte_budget: u64::MAX,
            size_of: |_: &HeldTail| 0,
            min_retained: 0,
        };
        let mut by_path = self.by_path.lock().unwrap_or_else(PoisonError::into_inner);
        touch_bounded(&mut by_path, path.to_owned(), held, &options);
        Some(lines)
    }
}

fn tail_lines(disk: &dyn Disk, path: &str, size: u64) -> Option<Arc<[String]>> {
    let content = if size <= TAIL_BYTES {
        disk.read_text(path).ok()?
    } else {
        let file = disk.open(path).ok()?;
        let length = usize::try_from(TAIL_BYTES).ok()?;
        let text = text_of(&file.read_at(size - TAIL_BYTES, length).ok()?);
        text.split_once('\n')
            .map_or_else(String::new, |(_, whole_lines)| whole_lines.to_owned())
    };
    // `/\r?\n/`, so a CR at the very end stays.
    let mut lines: Vec<String> = content.split('\n').map(str::to_owned).collect();
    if let Some((_, ended)) = lines.split_last_mut() {
        for line in ended {
            if line.ends_with('\r') {
                line.pop();
            }
        }
    }
    Some(lines.into())
}

/// A message of the user, as a line of a conversation has it.
#[derive(Debug, Clone, PartialEq)]
pub struct UserTurnRecord {
    /// In milliseconds. `None` when the line does not say, and then its text alone counts.
    pub timestamp_ms: Option<f64>,
    pub text: String,
}

/// Whether the user's message `text` was written since `sent_at_ms`. `extract_user_turn` reads one line of the
/// agent's file, and is `None` for one that is no message of the user.
pub fn scan_for_submitted_text(
    cache: &TranscriptTailCache,
    disk: &dyn Disk,
    path: &str,
    text: &str,
    sent_at_ms: f64,
    extract_user_turn: impl Fn(&str) -> Option<UserTurnRecord>,
) -> bool {
    let expected = js::trim(text);
    let Some(lines) = cache
        .read_lines(disk, path)
        .filter(|_| !expected.is_empty())
    else {
        return false;
    };
    let turns = lines.iter().rev().filter(|line| !line.is_empty());
    for turn in turns.filter_map(|line| extract_user_turn(line)) {
        let is_older = |timestamp_ms: f64| timestamp_ms < sent_at_ms - SENT_AT_TOLERANCE_MS;
        if turn.timestamp_ms.is_some_and(is_older) {
            return false;
        }
        if js::trim(&turn.text) == expected {
            return true;
        }
    }
    false
}

/// Finds the file of a conversation from its id, its working folder and the place its CLI runs in.
pub type ResolveTranscriptPath<'agent> =
    dyn Fn(&str, &str, Option<&CliPlace>) -> Option<String> + Sync + 'agent;

/// How an agent's messages are found.
pub struct SubmittedTextReader<'agent> {
    pub cache: &'agent TranscriptTailCache,
    pub disk: &'agent dyn Disk,
    /// It is asked at every look, so it must not search the disk each time.
    pub resolve_path: &'agent ResolveTranscriptPath<'agent>,
    pub extract_user_turn: fn(&str) -> Option<UserTurnRecord>,
}

impl SubmittedTextReader<'_> {
    /// Whether the text of the context became a message of the user. Only a text typed as a command is asked
    /// about.
    #[must_use]
    pub fn is_submitted(&self, context: &SubmissionContext, now_ms: i64) -> bool {
        let SubmissionContext::CommandInjection {
            text,
            agent_session_id: Some(agent_session_id),
            cwd: Some(cwd),
            cli_target,
            sent_at,
            ..
        } = context
        else {
            return false;
        };
        if agent_session_id.is_empty() || cwd.is_empty() {
            return false;
        }
        let place = cli_target
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(place_from_stored);
        let path = (self.resolve_path)(agent_session_id, cwd, place.as_ref())
            .filter(|path| !path.is_empty());
        path.is_some_and(|path| {
            let sent_at_ms = sent_at.map_or(now_ms as f64, |sent_at| sent_at.get());
            scan_for_submitted_text(
                self.cache,
                self.disk,
                &path,
                text,
                sent_at_ms,
                self.extract_user_turn,
            )
        })
    }
}
