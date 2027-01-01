use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
use kangentic_shared_types::Number;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplyVerdict {
    Approved,
    Declined,
    /// The person said something else.
    Unclear,
    /// Nobody answered the question yet.
    None,
}

/// `/#12(?!\d)/`
fn names_task(shown: &str, display_id: Number) -> bool {
    let name = format!("#{display_id}");
    shown.match_indices(&name).any(|(index, _)| {
        !shown[index + name.len()..].starts_with(|next: char| next.is_ascii_digit())
    })
}

const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// `/\breset/i`
fn says_reset(asked: &str) -> bool {
    let asked = asked.to_ascii_lowercase();
    asked
        .match_indices("reset")
        .any(|(index, _)| index == 0 || !is_word_byte(asked.as_bytes()[index - 1]))
}

/// `/^word\b/i`
fn starts_with_word(said: &str, word: &str) -> bool {
    let start = said.get(..word.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(word))
        && !said
            .as_bytes()
            .get(word.len())
            .is_some_and(|next| is_word_byte(*next))
}

/// A text without what a client adds to it: bold, code marks and curly quotes.
fn plain_shown(shown: &str) -> String {
    let mut plain = String::with_capacity(shown.len());
    let mut is_after_space = false;
    for character in shown.chars() {
        let is_space = js::is_space(character);
        match character {
            '*' | '`' => continue,
            '\u{201c}' | '\u{201d}' => plain.push('"'),
            _ if !is_space => plain.push(character),
            _ if !is_after_space => plain.push(' '),
            _ => {}
        }
        is_after_space = is_space;
    }
    plain
}

/// What may follow a yes, beside the deed itself.
const WORDS_OF_A_YES: &str = "please|sure|ok|okay|go ahead|do (?:it|that|this|so)|proceed|confirm(?:ed)?|recommended|thanks|thank you";

/// Resetting tasks in the owner's own words. Never with a number: "yes, reset #214" may mean only that one.
const RESET_IN_WORDS: &str =
    "reset (?:it|this|that|them|these|those|both|(?:the|both|all) tasks?|all(?: of them)?)";

/// Whether a reply is a yes and nothing else. Only listed words may follow it, because no list holds every way to add a
/// condition, a question or a change of mind. `deed_pattern` is what was asked about in the owner's own words, in lower
/// case. One that is no pattern approves nothing.
fn is_plain_yes(said: &str, deed_pattern: &str) -> bool {
    let words = format!("{WORDS_OF_A_YES}|{deed_pattern}");
    Regex::new(&format!(r"^yes(?:[ .,!()]+(?:{words}))*[ .,!()]*$"))
        .is_ok_and(|plain_yes| plain_yes.is_match(&plain_shown(said).to_lowercase()))
}

/// Judges the newest reply that is about this question. `display_ids` are the tasks of this call.
///
/// Anything but a plain yes or a no is unclear, and the agent asks again: nothing here can carry out
/// "yes, but leave #214 running".
#[must_use]
pub fn judge_owner_replies(replies: &[OwnerReply], display_ids: &[Number]) -> ReplyVerdict {
    for reply in replies.iter().rev() {
        let (text, asked, is_box) = match reply {
            OwnerReply::Interrupt { .. } => return ReplyVerdict::Unclear,
            OwnerReply::Message { text, shown } => (text, shown.clone(), false),
            OwnerReply::Answer {
                text,
                question,
                shown,
            } => (text, format!("{question}\n{shown}"), true),
        };
        let says_reset = says_reset(&asked);
        let names = |display_id: &Number| names_task(&asked, *display_id);
        if is_box && !(says_reset && display_ids.iter().any(names)) {
            // An answer in a box about something else.
            continue;
        }
        if !says_reset || !display_ids.iter().all(names) {
            return ReplyVerdict::Unclear;
        }
        let said = js::trim(text);
        if starts_with_word(said, "no") {
            return ReplyVerdict::Declined;
        }
        return if is_plain_yes(said, RESET_IN_WORDS) {
            ReplyVerdict::Approved
        } else {
            ReplyVerdict::Unclear
        };
    }
    ReplyVerdict::None
}
