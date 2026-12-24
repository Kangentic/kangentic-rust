use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use crate::js;

/// What a person said after the agent got the question. `shown` is what the agent wrote before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum OwnerReply {
    Message {
        text: String,
        shown: String,
    },
    /// An answer picked or typed in a question box.
    Answer {
        text: String,
        question: String,
        shown: String,
    },
    /// The person stopped the agent.
    Interrupt {
        shown: String,
    },
}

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
    shown
        .match_indices(&name)
        .any(|(index, _)| !shown[index + name.len()..].starts_with(|next: char| next.is_ascii_digit()))
}

/// `/(?<!\d)12(?!\d)/`
fn mentions_task(said: &str, display_id: Number) -> bool {
    let number = display_id.to_string();
    said.split(|character: char| !character.is_ascii_digit())
        .any(|run| run == number)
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

/// Judges the newest reply that is about this question. `display_ids` are the tasks of this call, and
/// `asked_ids` every task the question named.
#[must_use]
pub fn judge_owner_replies(
    replies: &[OwnerReply],
    display_ids: &[Number],
    asked_ids: &[Number],
) -> ReplyVerdict {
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
        if !starts_with_word(said, "yes") {
            return ReplyVerdict::Unclear;
        }
        // "yes, but leave #215 running"
        return if asked_ids.iter().any(|asked_id| mentions_task(said, *asked_id)) {
            ReplyVerdict::Unclear
        } else {
            ReplyVerdict::Approved
        };
    }
    ReplyVerdict::None
}
