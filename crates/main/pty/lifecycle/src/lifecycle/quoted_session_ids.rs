//! Telling the id of the agent's own conversation from one that stood in a text Kangentic sent it.
//!
//! An agent echoes its prompt. When that text names another session, the echo looks like the agent's own
//! announcement, and the session would keep the other one's id. So every text that could be an id is noted when it is
//! sent, and passed over when it is read again.
//!
//! A terminal does not always show an id as it was sent: it can be cut at the edge of a line, or have other text
//! stuck to its end. The lengths below say how much of it has to be the same.
//!
//! The original is `src/main/pty/lifecycle/quoted-session-ids.ts` of the desktop app at `62d359c82`. 0.74.0 has none.

use std::sync::LazyLock;

use indexmap::IndexSet;
use regex::Regex;

/// A shorter text is no id of any agent.
const MIN_TOKEN_LENGTH: usize = 8;
/// How much of a sent id has to open a match that has other text stuck to its end.
const MIN_GLUED_TOKEN_LENGTH: usize = 16;
/// The same for a match exactly as long as the sent id. Two real ids can open with the same time.
const MIN_SAME_LENGTH_OPENING: usize = 20;

/// Stands where a sent id was. No agent takes it for one.
const REMOVED_ID: &str = "#";

#[expect(
    clippy::expect_used,
    reason = "the pattern is fixed, and a test compiles it"
)]
static ID_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[A-Za-z0-9_-]+").expect("a valid pattern"));

/// An id behind a line break that a shell wrote as two characters. The second one would else belong to the id.
#[expect(
    clippy::expect_used,
    reason = "the pattern is fixed, and a test compiles it"
)]
static ESCAPED_ID_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[`\\][nrt]([A-Za-z0-9_-]+)").expect("a valid pattern"));

const fn is_id_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// What of `text` could be an id at its start.
fn leading_id_run(text: &str) -> Option<&str> {
    let length = text.bytes().take_while(|byte| is_id_byte(*byte)).count();
    text.get(..length).filter(|run| !run.is_empty())
}

/// Everything in a sent text that could be read as a session id, in small letters. `own_session_id` is the id that the
/// agent was started with, which is its own even when the text names it.
#[must_use]
pub fn quoted_id_tokens(text: &str, own_session_id: Option<&str>) -> Vec<String> {
    let runs = ID_RUN.find_iter(text).map(|run| run.as_str());
    let escaped = ESCAPED_ID_RUN.captures_iter(text);
    let escaped = escaped.filter_map(|found| Some(found.get(1)?.as_str()));
    let mut tokens = IndexSet::new();
    for run in runs.chain(escaped) {
        let has_mark = run
            .bytes()
            .any(|byte| byte.is_ascii_digit() || byte == b'_');
        if run.len() >= MIN_TOKEN_LENGTH && has_mark {
            tokens.insert(run.to_ascii_lowercase());
        }
    }
    let own = own_session_id.filter(|own| !own.is_empty());
    tokens
        .into_iter()
        .filter(|token| {
            own.is_none_or(|own| !is_quoted_session_id(own, std::slice::from_ref(token)))
        })
        .collect()
}

/// The part of a match that was sent, or `None` for an id of the agent's own.
fn sent_part_of<'a>(matched_id: &'a str, tokens: &[String]) -> Option<&'a str> {
    let lower_cased = matched_id.to_ascii_lowercase();
    if tokens.iter().any(|token| token.contains(&lower_cased)) {
        return Some(matched_id);
    }
    tokens.iter().find_map(|token| {
        let pairs = lower_cased.bytes().zip(token.bytes());
        let shared = pairs.take_while(|(left, right)| left == right).count();
        let enough = if lower_cased.len() == token.len() {
            MIN_SAME_LENGTH_OPENING
        } else {
            MIN_GLUED_TOKEN_LENGTH
        };
        matched_id.get(..shared).filter(|_| shared >= enough)
    })
}

/// Whether an id that was found in the output is one of the sent ones.
#[must_use]
pub fn is_quoted_session_id(captured_id: &str, tokens: &[String]) -> bool {
    leading_id_run(captured_id).is_some_and(|matched| sent_part_of(matched, tokens).is_some())
}

/// The first id in `text` that was not sent. `from_output` is the agent's own search, which is asked again without
/// each sent id it finds.
pub fn match_unquoted_session_id(
    text: &str,
    from_output: impl Fn(&str) -> Option<String>,
    tokens: &[String],
) -> Option<String> {
    let mut captured_id = from_output(text).filter(|captured_id| !captured_id.is_empty())?;
    if tokens.is_empty() {
        return Some(captured_id);
    }
    let mut remaining = text.to_owned();
    loop {
        let sent = leading_id_run(&captured_id).and_then(|matched| sent_part_of(matched, tokens));
        let Some(sent) = sent else {
            return Some(captured_id);
        };
        if !remaining.contains(sent) {
            // The agent's search changed what it found, so there is nothing to take out.
            return None;
        }
        remaining = remaining.replace(sent, REMOVED_ID);
        captured_id = from_output(&remaining).filter(|captured_id| !captured_id.is_empty())?;
    }
}

#[cfg(test)]
mod tests;
