//! `src/shared/automations/final-line-match.ts`: Text match, the Condition checked in code against the last
//! line an agent wrote or against what the user wrote.
//!
//! A pattern is a line with `*` for any text. A leading `!` rules a line out. Case, punctuation and
//! characters that draw nothing do not count.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{
    AutomationTrigger, BoardAutomationCondition, BoardTextMatch, BoardTextMatchCondition,
    BoardTextPatterns, OrUnknown, TextMatchSource,
};
use serde::Serialize;

use crate::js::{self, Pattern};
use kangentic_shared_types::text_enum;

pub const TEXT_MATCH_PLACEHOLDER: &str = "Ready for review";
pub const TEXT_MATCH_USER_PLACEHOLDER: &str = "Signed off";
pub const TEXT_MATCH_MAX_PATTERNS: usize = 20;
/// In UTF-16 units, as every length of the original.
pub const TEXT_MATCH_MAX_PATTERN_LENGTH: usize = 500;
pub const AGENT_CONDITION_MAX_LENGTH: usize = 2000;

/// An example in the field's tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMatchExample {
    pub patterns: &'static [&'static str],
    pub rule: Message,
    pub matches: &'static [&'static str],
    pub misses: &'static [&'static str],
}

pub const TEXT_MATCH_EXAMPLES: &[TextMatchExample] = &[
    TextMatchExample {
        patterns: &["Ready for *"],
        rule: msg!(r#"Starts with "Ready for""#),
        matches: &["Ready for testing", TEXT_MATCH_PLACEHOLDER],
        misses: &["Ready forever", "Done"],
    },
    TextMatchExample {
        patterns: &["!Ready for review"],
        rule: msg!("Any line but this one"),
        matches: &["Still testing", "Done"],
        misses: &[TEXT_MATCH_PLACEHOLDER],
    },
    TextMatchExample {
        patterns: &["Ready for *", "Done"],
        rule: msg!(r#"Starts with "Ready for", or is "Done""#),
        matches: &["Ready for testing", "Done"],
        misses: &["Still testing"],
    },
    TextMatchExample {
        patterns: &["Ready for *", "!Ready for review"],
        rule: msg!(r#"Starts with "Ready for", but is not "Ready for review""#),
        matches: &["Ready for testing"],
        misses: &[TEXT_MATCH_PLACEHOLDER, "Done"],
    },
];

pub const TEXT_MATCH_UNAVAILABLE_REASON: Message =
    msg!("Matching a message runs on agent turn end only.");

// The reasons a run stores. An agent reads them, so they are English.
pub const TEXT_MATCH_NO_REPLY_REASON: &str =
    "The turn ended without a message Kangentic could read.";
pub const USER_TEXT_MATCH_UNREADABLE_REASON: &str =
    "Kangentic couldn't read your messages for this turn, so the row did not run.";

/// A shown line of a reason has at most this many UTF-16 units.
const REASON_LINE_MAX: usize = 120;

static SEPARATORS: Pattern =
    Pattern::with_flags(r"[\s\p{P}\p{S}\p{C}\p{Me}\p{Variation_Selector}]+", "u");

/// Whether a condition is met, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FinalLineMatch {
    pub met: bool,
    pub reason: String,
}

/// Lower case, with each run of characters that do not count as one space.
fn spaced(text: &str) -> String {
    SEPARATORS.replace_all(&text.to_lowercase(), |_, _| " ".to_owned())
}

/// The words of a line, as a match compares them.
#[must_use]
pub fn normalize_for_match(text: &str) -> String {
    spaced(text).trim_matches(' ').to_owned()
}

/// The last line of a reply that has a word in it.
#[must_use]
pub fn final_match_line(reply: Option<&str>) -> Option<&str> {
    // The original splits at `\r\n` too. The trim takes that `\r` away.
    reply?
        .rsplit('\n')
        .find(|line| !normalize_for_match(line).is_empty())
        .map(js::trim)
}

/// Whether the whole line reads as the pattern.
#[must_use]
pub fn line_matches_pattern(pattern: &str, line: &str) -> bool {
    normalized_line_matches_pattern(pattern, &normalize_for_match(line))
}

/// Takes each part at its first place after the one before, so it never tries a place twice.
fn normalized_line_matches_pattern(pattern: &str, text: &str) -> bool {
    let parts: Vec<String> = pattern.split('*').map(spaced).collect();
    let [head, middles @ .., tail] = &parts[..] else {
        return text == parts.concat().trim_matches(' ');
    };
    let (head, tail) = (head.trim_start_matches(' '), tail.trim_end_matches(' '));
    let Some(rest) = text
        .strip_prefix(head)
        .and_then(|after_head| after_head.strip_suffix(tail))
    else {
        return false;
    };
    middles
        .iter()
        .try_fold(rest, |rest, middle| {
            rest.find(middle.as_str())
                .map(|found| &rest[found + middle.len()..])
        })
        .is_some()
}

/// The patterns of a value, apart by their `!`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct TextMatchPatterns<'value> {
    pub plain: Vec<&'value str>,
    pub negated: Vec<&'value str>,
}

/// `text.split(PATTERN_LINE_BREAK)`: at `\r\n`, `\r` and `\n`. More than one part means a break was there.
#[must_use]
pub fn split_pattern_lines(text: &str) -> Vec<&str> {
    static PATTERN_LINE_BREAK: Pattern = Pattern::new(r"\r\n|\r|\n");
    PATTERN_LINE_BREAK.split(text)
}

/// The patterns as written, one a line, without blank ones.
#[must_use]
pub fn text_match_lines(value: Option<&str>) -> Vec<&str> {
    value
        .unwrap_or_default()
        .split(['\r', '\n'])
        .map(js::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// The patterns as `kangentic.json` has them: one as a text, more as a list.
#[must_use]
pub fn text_match_file_value(value: Option<&str>) -> Option<BoardTextPatterns> {
    match text_match_lines(value)[..] {
        [] => None,
        [pattern] => Some(BoardTextPatterns::Text(pattern.to_owned())),
        ref patterns => Some(BoardTextPatterns::List(
            patterns.iter().map(|&pattern| pattern.to_owned()).collect(),
        )),
    }
}

/// A row's Condition as `kangentic.json` has it.
#[must_use]
pub fn board_condition_of(
    final_line: Option<&str>,
    source: Option<&OrUnknown<TextMatchSource>>,
    condition: Option<&str>,
) -> Option<BoardAutomationCondition> {
    let agent = js::filled(condition).map(str::to_owned);
    let Some(patterns) = text_match_file_value(final_line) else {
        return agent.map(|agent| BoardAutomationCondition::Agent { agent });
    };
    let text = match (text_match_source_of(source), patterns) {
        (TextMatchSource::User, patterns) => {
            BoardTextMatch::BoardTextMatchCondition(BoardTextMatchCondition {
                from: TextMatchSource::User.into(),
                patterns,
            })
        }
        (TextMatchSource::Agent, BoardTextPatterns::Text(pattern)) => BoardTextMatch::Text(pattern),
        (TextMatchSource::Agent, BoardTextPatterns::List(patterns)) => {
            BoardTextMatch::List(patterns)
        }
    };
    Some(BoardAutomationCondition::Text { text, agent })
}

/// The pattern behind a line's `!`, or the line itself.
fn without_not_mark(line: &str) -> &str {
    line.strip_prefix('!').map_or(line, js::trim_start)
}

#[must_use]
pub fn parse_text_match(value: Option<&str>) -> TextMatchPatterns<'_> {
    let (negated, plain): (Vec<&str>, Vec<&str>) = text_match_lines(value)
        .into_iter()
        .partition(|line| line.starts_with('!'));
    TextMatchPatterns {
        plain,
        negated: negated.into_iter().map(without_not_mark).collect(),
    }
}

/// Whether any line could read as this pattern: it has a word or a `*`.
#[must_use]
pub fn pattern_can_match(pattern: &str) -> bool {
    pattern.contains('*') || !normalize_for_match(pattern).is_empty()
}

#[must_use]
pub fn text_match_can_match(value: Option<&str>) -> bool {
    let TextMatchPatterns { plain, negated } = parse_text_match(value);
    let deciding = if plain.is_empty() { negated } else { plain };
    deciding.into_iter().any(pattern_can_match)
}

/// The first line no message can match, as written.
#[must_use]
pub fn unmatchable_pattern(value: Option<&str>) -> Option<&str> {
    text_match_lines(value)
        .into_iter()
        .find(|line| !pattern_can_match(without_not_mark(line)))
}

#[must_use]
pub fn text_match_matches(value: Option<&str>, line: &str) -> bool {
    text_match_verdict(value, line) == TextMatchVerdict::Matched
}

text_enum! {
    /// What the patterns say of one line.
    pub enum TextMatchVerdict {
        Matched = "matched",
        /// A `!` pattern reads as the line.
        RuledOut = "ruled-out",
        /// No pattern says anything.
        Silent = "silent",
    }
}

#[must_use]
pub fn text_match_verdict(value: Option<&str>, line: &str) -> TextMatchVerdict {
    let TextMatchPatterns { plain, negated } = parse_text_match(value);
    let text = normalize_for_match(line);
    let reads_as = |pattern: &&str| normalized_line_matches_pattern(pattern, &text);
    if negated.iter().any(reads_as) {
        return TextMatchVerdict::RuledOut;
    }
    let included = if plain.is_empty() {
        negated.into_iter().any(pattern_can_match)
    } else {
        plain.iter().any(reads_as)
    };
    if included {
        TextMatchVerdict::Matched
    } else {
        TextMatchVerdict::Silent
    }
}

/// A pattern an older build wrote, whose leading `!` meant nothing. One that is only that stays.
#[must_use]
pub fn legacy_text_match(value: &str) -> &str {
    let stripped =
        value.trim_start_matches(|character| character == '!' || js::is_space(character));
    if stripped.is_empty() { value } else { stripped }
}

/// The patterns as the database stores them: trimmed, one a line.
#[must_use]
pub fn normalize_text_match(value: Option<&str>) -> Option<String> {
    let lines = text_match_lines(value);
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The two kinds of a row's Condition, as the database stores them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredConditionKinds {
    pub condition: Option<String>,
    pub final_line: Option<String>,
    pub text_match_source: TextMatchSource,
}

/// A Text match runs at a turn end only, so with another trigger it is dropped, and its source with it.
#[must_use]
pub fn condition_kinds_as_stored(
    trigger: &OrUnknown<AutomationTrigger>,
    condition: Option<&str>,
    final_line: Option<&str>,
    source: Option<&OrUnknown<TextMatchSource>>,
) -> StoredConditionKinds {
    let final_line =
        normalize_text_match(final_line.filter(|_| *trigger == AutomationTrigger::TurnEnd));
    StoredConditionKinds {
        condition: js::filled(condition.map(js::trim)).map(str::to_owned),
        text_match_source: if final_line.is_some() {
            text_match_source_of(source)
        } else {
            TextMatchSource::Agent
        },
        final_line,
    }
}

/// Whose message a Text match reads. Anything but `user` is the agent's.
#[must_use]
pub fn text_match_source_of(source: Option<&OrUnknown<TextMatchSource>>) -> TextMatchSource {
    source
        .and_then(OrUnknown::known)
        .unwrap_or(TextMatchSource::Agent)
}

/// Checks the patterns against the last line of the agent's reply.
#[must_use]
pub fn match_final_line(value: &str, reply: Option<&str>) -> FinalLineMatch {
    final_match_line(reply).map_or_else(
        || FinalLineMatch {
            met: false,
            reason: TEXT_MATCH_NO_REPLY_REASON.to_owned(),
        },
        |line| FinalLineMatch {
            met: text_match_matches(Some(value), line),
            reason: format!("The final line reads \"{}\".", shown_final_line(line)),
        },
    )
}

/// The user's messages in a turn, as far as they could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserMessageRead {
    Readable {
        /// The oldest first.
        messages: Vec<String>,
        /// Whether some are from a turn a restart cut off.
        carried_across_restart: bool,
        /// How many came before the user stopped the turn, when they did.
        interrupted_after: Option<usize>,
    },
    Unreadable,
}

/// What a user's messages came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UserMatch {
    Met,
    RuledOut,
    Interrupted,
}

/// Checks the patterns against the user's messages. The newest one a pattern says something about decides.
#[must_use]
pub fn match_user_message(value: &str, read: &UserMessageRead) -> FinalLineMatch {
    let not_met = |reason: String| FinalLineMatch { met: false, reason };
    let UserMessageRead::Readable {
        messages,
        carried_across_restart: carried,
        interrupted_after,
    } = read
    else {
        return not_met(USER_TEXT_MATCH_UNREADABLE_REASON.to_owned());
    };
    let kept: Vec<(usize, &String)> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| !normalize_for_match(message).is_empty())
        .collect();
    let count = kept.len();
    let decided = kept
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, (sent, message))| {
            let was_stopped = interrupted_after.is_some_and(|stop| *sent < stop);
            let outcome = match text_match_verdict(Some(value), message) {
                TextMatchVerdict::Silent => return None,
                TextMatchVerdict::RuledOut => UserMatch::RuledOut,
                TextMatchVerdict::Matched if was_stopped => UserMatch::Interrupted,
                TextMatchVerdict::Matched => UserMatch::Met,
            };
            Some((index + 1, outcome))
        });
    match decided {
        Some((position, outcome)) => FinalLineMatch {
            met: outcome == UserMatch::Met,
            reason: user_match_reason(outcome, position, count, *carried),
        },
        None => not_met(user_no_match_reason(count, *carried)),
    }
}

fn user_match_reason(outcome: UserMatch, position: usize, count: usize, carried: bool) -> String {
    let subject = match (count, carried) {
        (1, false) => "Your message".to_owned(),
        (1, true) => "Your message in the turn a restart cut off".to_owned(),
        (_, false) => format!("Your message {position} of {count} in this turn"),
        (_, true) => format!("Your message {position} of {count} since the turn a restart cut off"),
    };
    let ending = match outcome {
        UserMatch::Met => " matched.",
        UserMatch::RuledOut => " matched a ! pattern.",
        UserMatch::Interrupted => " matched, but you stopped the turn after it.",
    };
    subject + ending
}

/// The reason when no message decided.
fn user_no_match_reason(count: usize, carried: bool) -> String {
    match (count, carried) {
        (0, false) => "No message from you in this turn.".to_owned(),
        (0, true) => "No message from you in this turn or the one a restart cut off.".to_owned(),
        (1, false) => "Your message matched no pattern.".to_owned(),
        (1, true) => "Your message in the turn a restart cut off matched no pattern.".to_owned(),
        (_, false) => format!("None of your {count} messages in this turn matched a pattern."),
        (_, true) => {
            format!(
                "None of your {count} messages since the turn a restart cut off matched a pattern."
            )
        }
    }
}

/// A line as a reason quotes it.
#[must_use]
pub fn shown_final_line(line: &str) -> String {
    if js::length(line) > REASON_LINE_MAX {
        js::cut_to_string(line, REASON_LINE_MAX) + "..."
    } else {
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_constants() {
        for case in load(CRATE, "text-match-constants") {
            let examples: Vec<_> = TEXT_MATCH_EXAMPLES
                .iter()
                .map(|example| {
                    json!({
                        "patterns": example.patterns,
                        "rule": example.rule.id(),
                        "matches": example.matches,
                        "misses": example.misses,
                    })
                })
                .collect();
            case.assert_returns(&(
                [TEXT_MATCH_PLACEHOLDER, TEXT_MATCH_USER_PLACEHOLDER],
                [
                    TEXT_MATCH_MAX_PATTERNS,
                    TEXT_MATCH_MAX_PATTERN_LENGTH,
                    AGENT_CONDITION_MAX_LENGTH,
                ],
                examples,
                TEXT_MATCH_UNAVAILABLE_REASON.id(),
            ));
        }
    }

    #[test]
    fn matches_a_pattern() {
        for case in load(CRATE, "line-matches-pattern") {
            let (pattern, line): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&(
                line_matches_pattern(&pattern, &line),
                normalize_for_match(&line),
                text_match_verdict(Some(&pattern), &line),
                text_match_matches(Some(&pattern), &line),
            ));
        }
    }

    #[test]
    fn counts_the_same_characters() {
        // Each case is a block of characters, and the answer has those that are left of it.
        for case in load(CRATE, "separator-characters") {
            let (first, last): (u32, u32) = (case.argument(0), case.argument(1));
            let kept: Vec<u32> = (first..=last)
                .filter(|code| {
                    char::from_u32(*code).is_some_and(|character| {
                        !normalize_for_match(&character.to_string()).is_empty()
                    })
                })
                .collect();
            let mut ranges: Vec<[u32; 2]> = Vec::new();
            for code in kept {
                match ranges.last_mut() {
                    Some([_, end]) if *end + 1 == code => *end = code,
                    _ => ranges.push([code, code]),
                }
            }
            case.assert_returns(&ranges);
        }
    }

    #[test]
    fn reads_the_patterns() {
        for case in load(CRATE, "text-match-value") {
            let value: Option<String> = case.argument(0);
            let value = value.as_deref();
            case.assert_returns(&json!({
                "lines": text_match_lines(value),
                "split": split_pattern_lines(value.unwrap_or_default()),
                "file": text_match_file_value(value),
                "parsed": parse_text_match(value),
                "canMatch": text_match_can_match(value),
                "unmatchable": unmatchable_pattern(value),
                "legacy": legacy_text_match(value.unwrap_or_default()),
                "normalized": normalize_text_match(value),
            }));
        }
    }

    #[test]
    fn stores_and_writes_a_condition() {
        for case in load(CRATE, "condition-kinds") {
            let trigger: OrUnknown<AutomationTrigger> = case.argument(0);
            let condition: Option<String> = case.argument(1);
            let final_line: Option<String> = case.argument(2);
            let source: Option<OrUnknown<TextMatchSource>> = case.argument(3);
            let (condition, final_line) = (condition.as_deref(), final_line.as_deref());
            case.assert_returns(&(
                condition_kinds_as_stored(&trigger, condition, final_line, source.as_ref()),
                board_condition_of(final_line, source.as_ref(), condition),
            ));
        }
    }

    #[test]
    fn reads_the_agents_last_line() {
        for case in load(CRATE, "match-final-line") {
            let value: String = case.argument(0);
            let reply: Option<String> = case.argument(1);
            case.assert_returns(&(
                final_match_line(reply.as_deref()),
                match_final_line(&value, reply.as_deref()),
            ));
        }
    }

    #[test]
    fn reads_the_users_messages() {
        for case in load(CRATE, "match-user-message") {
            let value: String = case.argument(0);
            let messages: Option<Vec<String>> = case.argument(1);
            let read = messages.map_or(UserMessageRead::Unreadable, |messages| {
                UserMessageRead::Readable {
                    messages,
                    carried_across_restart: case.argument(2),
                    interrupted_after: case.argument(3),
                }
            });
            case.assert_returns(&match_user_message(&value, &read));
        }
    }

    /// The original's own test, whose lines are too long to record.
    #[test]
    fn stays_linear() {
        let value = vec![format!("{}*c*b", "*a".repeat(16)); 20].join("\n");
        let start = "a ".repeat(4000);
        assert!(!text_match_matches(Some(&value), &format!("{start}b")));
        assert!(text_match_matches(Some(&value), &format!("{start}c b")));
        assert!(!line_matches_pattern(
            "a**********************b",
            &"a".repeat(300)
        ));
    }
}
