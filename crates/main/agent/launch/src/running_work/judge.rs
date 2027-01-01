use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
use kangentic_shared_types::Number;
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{ApprovalDeed, DeedVerb, NamedInQuestion};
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
    let plain_yes = format!(r"^yes(?:[ .,!()]+(?:{words}))*[ .,!()]*$");
    finds(&plain_yes, &compared(said))
}

/// A text as it is compared: without what a client adds, and in lower case.
fn compared(text: &str) -> String {
    plain_shown(text).to_lowercase()
}

impl DeedVerb {
    const fn word(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Move => "move",
        }
    }

    const fn forms(self) -> &'static str {
        match self {
            Self::Delete => "delet(?:e|es|ing)",
            Self::Move => "mov(?:e|es|ing)",
        }
    }
}

/// Whether a path stands in the text by itself, and not inside of a longer one.
fn shows_folder(shown: &str, path: &str) -> bool {
    let is_part = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, '_' | '\\' | '/' | '-')
    };
    shown.match_indices(path).any(|(index, _)| {
        let before = shown[..index].chars().next_back();
        let after = &shown[index + path.len()..];
        !before.is_some_and(|before| before == '.' || is_part(before))
            && !after
                .strip_prefix('.')
                .unwrap_or(after)
                .starts_with(is_part)
    })
}

impl NamedInQuestion {
    /// What it is called in a question, in lower case: `board "bug"`.
    fn shown(&self) -> String {
        match self {
            Self::Task { display_id } => format!("task #{display_id}"),
            Self::Folder { path } => compared(path),
            Self::Board { name } | Self::Group { name } | Self::Project { name } => {
                compared(&format!("{} \"{name}\"", self.kind()))
            }
        }
    }

    const fn kind(&self) -> &'static str {
        match self {
            Self::Board { .. } => "board",
            Self::Group { .. } => "group",
            Self::Project { .. } => "project",
            Self::Task { .. } => "task",
            Self::Folder { .. } => "folder",
        }
    }

    /// Whether the text names it: "Bug" is not read in "Bugfix", and a board never stands for a project of its name.
    fn is_named_in(&self, compared_text: &str) -> bool {
        let shown = self.shown();
        match self {
            Self::Folder { .. } => shows_folder(compared_text, &shown),
            Self::Task { .. } => compared_text.match_indices(&shown).any(|(index, _)| {
                !compared_text[index + shown.len()..]
                    .starts_with(|next: char| next.is_ascii_digit())
            }),
            Self::Board { .. } | Self::Group { .. } | Self::Project { .. } => {
                compared_text.contains(&shown)
            }
        }
    }
}

/// One that does not compile finds nothing, so it approves nothing.
fn finds(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).is_ok_and(|pattern| pattern.is_match(text))
}

/// Whether the text says it does this to this. The verb has to stand right before the thing, because a question about
/// deleting a board also names its project.
fn states_deed(shown: &str, deed: &ApprovalDeed) -> bool {
    let shown = compared(shown);
    // "task #12" is not read in "task #121". A quoted name ends by itself.
    let end = match deed.done_to {
        NamedInQuestion::Task { .. } => "(?:[^0-9]|$)",
        _ => "",
    };
    let stated = format!(
        r"(?-u:\b){} (?:the )?{}{end}",
        deed.verb.forms(),
        regex::escape(&deed.done_to.shown()),
    );
    let mut names = std::iter::once(&deed.done_to).chain(&deed.also_named);
    finds(&stated, &shown) && names.all(|name| name.is_named_in(&shown))
}

/// "delete it", "delete the board" or "delete the board "Bug"", in a yes or at the end of a question.
fn deed_in_words(deed: &ApprovalDeed) -> String {
    let subject = &deed.done_to;
    format!(
        "{} (?:it|this|that|(?:the )?(?:{}|{}))",
        deed.verb.word(),
        regex::escape(&subject.shown()),
        subject.kind(),
    )
}

/// Whether the last thing a message asks is this deed: it states the deed again, or ends on "delete it". "Push the branch
/// too?" does not, and neither does "Delete the merged branch too?", whose verb is the same.
fn last_asks_for(shown: &str, deed: &ApprovalDeed) -> bool {
    let Some((up_to_last, _)) = shown.rsplit_once('?') else {
        return false;
    };
    let last_question = up_to_last
        .rsplit(['.', '!', '?', '\n'])
        .next()
        .unwrap_or_default();
    let ends_on_it = format!(r#"(?-u:\b){}(?: now)?[ ")]*$"#, deed_in_words(deed));
    states_deed(last_question, deed) || finds(&ends_on_it, &compared(up_to_last))
}

/// [`judge_owner_replies`] for one deed that cannot be undone. The question answered must state the deed itself, and
/// nothing else may be asked after it. For a question box that is the box's own text, never the message above it.
/// Anything but a plain yes or a no is unclear, and the agent asks again.
#[must_use]
pub fn judge_deed_replies(replies: &[OwnerReply], deed: &ApprovalDeed) -> ReplyVerdict {
    for reply in replies.iter().rev() {
        let (text, is_asked) = match reply {
            OwnerReply::Interrupt { .. } => return ReplyVerdict::Unclear,
            OwnerReply::Answer { question, .. } if !states_deed(question, deed) => continue,
            // A box is a question with or without its mark.
            OwnerReply::Answer { text, question, .. } => (
                text,
                !question.contains('?') || last_asks_for(question, deed),
            ),
            OwnerReply::Message { text, shown } => {
                (text, states_deed(shown, deed) && last_asks_for(shown, deed))
            }
        };
        return if is_asked {
            verdict_of(text, &deed_in_words(deed))
        } else {
            ReplyVerdict::Unclear
        };
    }
    ReplyVerdict::None
}

/// What the owner's words say to what was asked.
fn verdict_of(text: &str, deed_pattern: &str) -> ReplyVerdict {
    let said = js::trim(text);
    if starts_with_word(said, "no") {
        ReplyVerdict::Declined
    } else if is_plain_yes(said, deed_pattern) {
        ReplyVerdict::Approved
    } else {
        ReplyVerdict::Unclear
    }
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
        return verdict_of(text, RESET_IN_WORDS);
    }
    ReplyVerdict::None
}
