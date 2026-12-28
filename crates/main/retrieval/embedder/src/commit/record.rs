//! A commit as the index holds it (`commit-record.ts`): its subject and its body.
//!
//! It belongs to the task whose conversation said its subject first, no later than the commit was made. An agent
//! writes the subject before the commit exists, and a rebase keeps it.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::chunk::{passages, windows};

/// One more when the text or its passages change, so that every commit is read again.
pub const COMMIT_RECORD_VERSION: u32 = 1;

/// `git log --format`: the hash, when it was committed, the subject and the body.
pub const COMMIT_LOG_FORMAT: &str = "%H%x1f%ct%x1f%s%x1f%b%x1e";

/// How much of a commit's text is kept.
const TEXT_UNITS: usize = 1_600;

/// How many words of a subject its task is found by. A tool call is cut at 200 characters in the index, which a
/// long subject may not survive.
pub const LINK_PHRASE_WORDS: usize = 8;
/// Fewer words match too much to name one task.
const LINK_PHRASE_MIN_WORDS: usize = 3;
/// How long after the commit a conversation may have said its subject, for clocks that differ.
pub const LINK_GRACE_MS: f64 = 60_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitEntry {
    pub sha: String,
    /// In milliseconds since 1970.
    pub committed_ms: Number,
    pub subject: String,
    pub body: String,
}

/// The commits `git log` printed in [`COMMIT_LOG_FORMAT`], in its order.
#[must_use]
pub fn parse_commit_log(stdout: &str) -> Vec<CommitEntry> {
    stdout.split('\u{1e}').filter_map(parse_commit).collect()
}

fn parse_commit(record: &str) -> Option<CommitEntry> {
    let mut parts = js::trim_start(record).split('\u{1f}');
    let mut next = || js::trim(parts.next().unwrap_or_default());
    let sha = next();
    let is_hash = (40..=64).contains(&sha.len())
        && sha
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !is_hash {
        return None;
    }
    // Git prints whole seconds. Anything else counts as none.
    let seconds = next().parse::<i64>().unwrap_or(0);
    Some(CommitEntry {
        sha: sha.to_owned(),
        committed_ms: Number::from(seconds.saturating_mul(1_000)),
        subject: next().to_owned(),
        body: next().to_owned(),
    })
}

/// The body without the lines at its end such as `Co-Authored-By: ...`. They say who and where, and never what.
#[must_use]
pub fn without_trailers(body: &str) -> String {
    static TRAILER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^[A-Za-z][A-Za-z0-9-]*: \S", ""));
    let body = body.replace("\r\n", "\n");
    let lines: Vec<&str> = body.split('\n').collect();
    let is_blank = |line: &&str| js::trim(line).is_empty();
    let mut end = lines
        .iter()
        .rposition(|line| !is_blank(line))
        .map_or(0, |last| last + 1);
    let start = lines[..end]
        .iter()
        .rposition(|line| !TRAILER.is_match(js::trim(line)))
        .map_or(0, |last| last + 1);
    // Only after an empty line, or when the body is nothing else.
    if start < end && (start == 0 || is_blank(&lines[start - 1])) {
        end = start;
    }
    js::trim(&lines[..end].join("\n")).to_owned()
}

/// A commit as one passage. None for one that says nothing.
#[must_use]
pub fn commit_chunks(commit: &CommitEntry) -> Vec<ChunkInput> {
    let body = without_trailers(&commit.body);
    let text = if body.is_empty() {
        commit.subject.clone()
    } else {
        format!("{}\n\n{body}", commit.subject)
    };
    let text = windows(&text, TEXT_UNITS, 0)
        .into_iter()
        .next()
        .unwrap_or_default();
    if js::trim(&text).is_empty() {
        return Vec::new();
    }
    passages(vec![text.into_owned()], "commit", Some(commit.committed_ms))
}

/// The search for the task of a subject: its first words, quoted so that none of them is an operator. None for a
/// subject too short to name a task.
///
/// A word is letters and digits only, which is how the index splits the text it looks in.
#[must_use]
pub fn commit_link_phrase(subject: &str) -> Option<String> {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant, and the tests use it"
    )]
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("a valid pattern"));
    let words: Vec<&str> = WORD
        .find_iter(subject)
        .take(LINK_PHRASE_WORDS)
        .map(|word| word.as_str())
        .collect();
    (words.len() >= LINK_PHRASE_MIN_WORDS).then(|| format!("\"{}\"", words.join(" ")))
}

/// The subject of a commit's passage.
#[must_use]
pub fn commit_subject_of(text: &str) -> &str {
    js::trim(text.split('\n').next().unwrap_or_default())
}

/// A subject as an agent is shown it, with `(PR 812)` for `(#812)`. To an agent, `#812` is a task.
#[must_use]
pub fn subject_for_agents(subject: &str) -> String {
    static PULL_REQUEST: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\(#(\d+)\)", ""));
    PULL_REQUEST.replace_all_with(subject, |found| {
        format!("(PR {})", found.get(1).map_or("", |number| number.as_str()))
    })
}
