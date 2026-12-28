//! `src/shared/automations/automation-describe.ts`: an automation in words, as its row and the run log show
//! it.

use kangentic_i18n::{ListForm, Locale, join_list, msg, text};
use kangentic_shared_types::{
    AutoCommandMode, AutomationConfig, AutomationTaskFilter, AutomationTrigger, AutomationType,
    Number, TextMatchSource,
};
use serde::Serialize;
use url::Url;

use crate::automations::filter::{PriorityLevelName, level_label, normalize_task_filter};
use crate::automations::final_line_match::{
    TextMatchPatterns, parse_text_match, pattern_can_match, text_match_can_match, text_match_lines,
};
use crate::automations::first_message::FirstMessageGuard;
use crate::automations::manifest::{
    automation_field_unavailable_reason, automation_manifest, automation_move_target_name,
};
use crate::js::{self, collapse_spaces};
use crate::text_enum::text_enum;

/// The most UTF-16 units of a value a sentence shows.
pub const AUTOMATION_VALUE_MAX: usize = 300;

/// What a row does, as one sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutomationSentence {
    pub text: String,
    /// The same with the whole value.
    pub tooltip: String,
    /// Whether it shows a command.
    pub code: bool,
}

impl AutomationSentence {
    fn prose(text: String) -> Self {
        Self {
            tooltip: text.clone(),
            text,
            code: false,
        }
    }

    /// `written` puts a value in the sentence: its first line, and the whole of it for the tooltip.
    fn of_value(value: &str, written: impl Fn(String) -> String) -> Self {
        Self {
            text: written(whole_first_line(value)),
            tooltip: written(whole_value(value)),
            code: false,
        }
    }
}

#[must_use]
pub fn describe_automation(
    automation_type: AutomationType,
    config: &AutomationConfig,
    locale: Locale,
) -> String {
    describe_automation_sentence(automation_type, config, locale).text
}

#[must_use]
pub fn describe_automation_sentence(
    automation_type: AutomationType,
    config: &AutomationConfig,
    locale: Locale,
) -> AutomationSentence {
    let plain =
        |message: kangentic_i18n::Message| AutomationSentence::prose(message.in_language(locale));
    match automation_type {
        AutomationType::SendMessage => {
            let message = config.message.as_ref().or(config.command.as_ref());
            written_value(message).map_or_else(
                || plain(msg!("No message yet.")),
                |message| {
                    AutomationSentence::of_value(message, |message| {
                        text!(r#"Sends "{message}""#, message = message).in_language(locale)
                    })
                },
            )
        }
        AutomationType::RunScript => written_value(config.script.as_ref()).map_or_else(
            || plain(msg!("No script yet.")),
            |script| AutomationSentence {
                code: true,
                ..AutomationSentence::of_value(script, |script| {
                    text!("Runs {script}", script = script).in_language(locale)
                })
            },
        ),
        AutomationType::Webhook => written_value(config.url.as_ref()).map_or_else(
            || plain(msg!("No URL yet.")),
            |url| {
                let method = config
                    .method
                    .as_ref()
                    .map_or("POST", |method| method.as_str());
                let sentence = text!("{method} to {host}", method = method, host = host_of(url));
                AutomationSentence::prose(sentence.in_language(locale))
            },
        ),
        AutomationType::Notify => written_value(config.title.as_ref()).map_or_else(
            || plain(msg!("Notifies you on the desktop and your phone.")),
            |title| {
                AutomationSentence::of_value(title, |title| {
                    text!(r#"Notifies "{title}""#, title = title).in_language(locale)
                })
            },
        ),
        AutomationType::MoveToColumn => automation_move_target_name(automation_type, config)
            .map_or_else(
                || plain(msg!("Moves the task to the next column")),
                |column| {
                    let sentence = text!(
                        "Moves the task to {column}",
                        column = whole_first_line(column)
                    );
                    AutomationSentence::prose(sentence.in_language(locale))
                },
            ),
        AutomationType::SpawnAgent => written_value(config.prompt_template.as_ref()).map_or_else(
            || plain(msg!("Starts the agent.")),
            |prompt| {
                AutomationSentence::of_value(prompt, |prompt| {
                    text!(r#"Starts the agent with "{prompt}""#, prompt = prompt)
                        .in_language(locale)
                })
            },
        ),
    }
}

/// The trimmed value, unless it is missing or blank.
fn written_value(value: Option<&String>) -> Option<&str> {
    js::filled(value.map(|value| js::trim(value)))
}

text_enum! {
    /// Which option of a row a mark stands for.
    pub enum AutomationRowMarkKind {
        Condition = "condition",
        Frequency = "frequency",
        Delivery = "delivery",
        Message = "message",
    }
}

/// An option that is on, shown beside the row's name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutomationRowMark {
    pub kind: AutomationRowMarkKind,
    /// The mark's tip, a sentence.
    pub label: String,
    /// The same on one line, to go in a sentence.
    pub phrase: String,
    /// The most runs, on a Frequency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<Number>,
}

/// The parts of a row its marks read.
#[derive(Debug, Clone, Copy)]
pub struct AutomationMarksRow<'row> {
    pub automation_type: AutomationType,
    pub trigger: AutomationTrigger,
    pub config: &'row AutomationConfig,
    pub condition: Option<&'row str>,
    pub final_line: Option<&'row str>,
    pub text_match_source: TextMatchSource,
    pub filter: Option<&'row AutomationTaskFilter>,
    pub max_runs: Option<Number>,
}

/// The row's marks: its Condition and Frequency, then its own options.
///
/// The original takes the default priority levels when a caller has none: pass
/// [`DEFAULT_PRIORITY_CONFIG`](kangentic_shared_types::DEFAULT_PRIORITY_CONFIG).
#[must_use]
pub fn describe_automation_marks<Level: PriorityLevelName>(
    row: &AutomationMarksRow<'_>,
    locale: Locale,
    priority_levels: &[Level],
) -> Vec<AutomationRowMark> {
    let mut marks = Vec::new();
    marks.extend(condition_mark(row, locale, priority_levels));
    if let Some(max_runs) = row.max_runs {
        marks.push(AutomationRowMark {
            kind: AutomationRowMarkKind::Frequency,
            label: text!(
                "{maxRuns, plural, =1 {Frequency: at most once until you move the task.} other {Frequency: at most # times until you move the task.}}",
                maxRuns = max_runs.get()
            )
            .in_language(locale),
            phrase: text!(
                "{maxRuns, plural, =1 {at most once until you move the task} other {at most # times until you move the task}}",
                maxRuns = max_runs.get()
            )
            .in_language(locale),
            count: Some(max_runs),
        });
    }
    marks.extend(action_mark(row, locale));
    marks
}

/// Every line of a row's Condition, as one mark.
fn condition_mark<Level: PriorityLevelName>(
    row: &AutomationMarksRow<'_>,
    locale: Locale,
    priority_levels: &[Level],
) -> Option<AutomationRowMark> {
    let mut clauses = task_line_clauses(row.filter, locale, priority_levels);
    let rule = text_match_rule(row.final_line, locale)
        .filter(|_| row.trigger == AutomationTrigger::TurnEnd);
    clauses.extend(rule.map(|rule| {
        match row.text_match_source {
            TextMatchSource::User => text!("only if your message {rule}", rule = rule),
            TextMatchSource::Agent => text!("only if the last line {rule}", rule = rule),
        }
        .in_language(locale)
    }));
    let mut one_line_clauses = clauses.clone();
    let only_if =
        |condition: String| text!("only if {condition}", condition = condition).in_language(locale);
    clauses.extend(condition_text(row.condition, ConditionLines::Kept).map(only_if));
    one_line_clauses.extend(condition_text(row.condition, ConditionLines::Joined).map(only_if));
    (!clauses.is_empty()).then(|| AutomationRowMark {
        kind: AutomationRowMarkKind::Condition,
        label: text!("Condition: {clauses}.", clauses = clauses.join("; ")).in_language(locale),
        phrase: one_line_clauses.join("; "),
        count: None,
    })
}

fn task_line_clauses<Level: PriorityLevelName>(
    filter: Option<&AutomationTaskFilter>,
    locale: Locale,
    priority_levels: &[Level],
) -> Vec<String> {
    let Some(AutomationTaskFilter { priorities, labels }) = normalize_task_filter(filter) else {
        return Vec::new();
    };
    let level_names = |levels: &[Number]| {
        let names = levels.iter().map(|level| {
            level_label(priority_levels, *level).map_or_else(|| format!("P{level}"), str::to_owned)
        });
        join_patterns(&names.collect::<Vec<_>>(), ListForm::Or, locale)
    };
    let label_names = |labels: &[String]| join_patterns(labels, ListForm::Or, locale);
    let mut clauses = Vec::new();
    if !priorities.with.is_empty() {
        clauses.push(text!(
            "for priority {levels}",
            levels = level_names(&priorities.with)
        ));
    }
    if !priorities.without.is_empty() {
        clauses.push(text!(
            "for priority without {levels}",
            levels = level_names(&priorities.without)
        ));
    }
    if !labels.with.is_empty() {
        clauses.push(text!(
            "for label {labels}",
            labels = label_names(&labels.with)
        ));
    }
    if !labels.without.is_empty() {
        clauses.push(text!(
            "for label without {labels}",
            labels = label_names(&labels.without)
        ));
    }
    clauses
        .into_iter()
        .map(|clause| clause.in_language(locale))
        .collect()
}

/// The mark for the Condition of a column's first message.
#[must_use]
pub fn describe_first_message_condition_mark<Level: PriorityLevelName>(
    guard: &FirstMessageGuard,
    locale: Locale,
    priority_levels: &[Level],
) -> Option<AutomationRowMark> {
    let row = AutomationMarksRow {
        automation_type: AutomationType::SendMessage,
        trigger: AutomationTrigger::Enter,
        config: &AutomationConfig::default(),
        condition: guard.condition.as_deref(),
        final_line: None,
        text_match_source: TextMatchSource::Agent,
        filter: guard.filter.as_ref(),
        max_runs: None,
    };
    condition_mark(&row, locale, priority_levels)
}

/// The row's marks on one line, its own options first, or `None` when it has none.
#[must_use]
pub fn describe_automation_marks_in_words<Level: PriorityLevelName>(
    row: &AutomationMarksRow<'_>,
    locale: Locale,
    priority_levels: &[Level],
) -> Option<String> {
    let (guards, options): (Vec<_>, Vec<_>) =
        describe_automation_marks(row, locale, priority_levels)
            .into_iter()
            .partition(|mark| {
                matches!(
                    mark.kind,
                    AutomationRowMarkKind::Condition | AutomationRowMarkKind::Frequency
                )
            });
    let phrases: Vec<String> = options
        .into_iter()
        .chain(guards)
        .map(|mark| mark.phrase)
        .collect();
    (!phrases.is_empty()).then(|| phrases.join("; "))
}

/// The mark for the one option a type has of its own.
fn action_mark(row: &AutomationMarksRow<'_>, locale: Locale) -> Option<AutomationRowMark> {
    match row.automation_type {
        AutomationType::SendMessage => {
            let fields = automation_manifest(row.automation_type).fields;
            let delivery = fields.iter().find(|field| field.key == "mode")?;
            let waits = row
                .config
                .mode
                .as_ref()
                .is_some_and(|mode| *mode == AutoCommandMode::Deferred);
            let applies = automation_field_unavailable_reason(delivery, row.trigger).is_none();
            (applies && waits).then(|| AutomationRowMark {
                kind: AutomationRowMarkKind::Delivery,
                label: msg!("Delivery: waits for the current turn to end.").in_language(locale),
                phrase: msg!("waits for the current turn to end").in_language(locale),
                count: None,
            })
        }
        AutomationType::MoveToColumn => {
            written_value(row.config.message.as_ref()).map(|message| AutomationRowMark {
                kind: AutomationRowMarkKind::Message,
                label: text!("Message: {message}", message = whole_value(message))
                    .in_language(locale),
                phrase: msg!("with a message").in_language(locale),
                count: None,
            })
        }
        AutomationType::RunScript
        | AutomationType::Webhook
        | AutomationType::Notify
        | AutomationType::SpawnAgent => None,
    }
}

/// A value as it was written, with `\n` line ends and no space around it.
#[must_use]
pub fn whole_value(text: &str) -> String {
    js::trim(&js::unix_lines(text)).to_owned()
}

/// The first line of a value, up to [`AUTOMATION_VALUE_MAX`].
#[must_use]
pub fn whole_first_line(text: &str) -> String {
    // The original splits at `\r\n` too. `first_line` drops that `\r`.
    let first = js::trim(text).split('\n').next().unwrap_or_default();
    first_line(first, AUTOMATION_VALUE_MAX)
}

/// `Only if the review is clean.`
#[must_use]
pub fn describe_automation_condition(condition: Option<&str>, locale: Locale) -> Option<String> {
    condition_text(condition, ConditionLines::Joined)
        .map(|condition| text!("Only if {condition}.", condition = condition).in_language(locale))
}

/// What becomes of the line breaks in a condition.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ConditionLines {
    Kept,
    Joined,
}

/// The condition as the rest of a sentence: no capital, and no stop at its end.
///
/// A condition of only stops comes out empty and not as `None`, as in the original.
fn condition_text(condition: Option<&str>, lines: ConditionLines) -> Option<String> {
    let one_line = |text: &str| js::trim(&collapse_spaces(text)).to_owned();
    let condition = condition.unwrap_or_default();
    let mut sentence = if lines == ConditionLines::Joined {
        one_line(condition)
    } else {
        let lines: Vec<String> = js::unix_lines(condition)
            .split('\n')
            .map(one_line)
            .filter(|line| !line.is_empty())
            .collect();
        lines.join("\n")
    };
    if sentence.is_empty() {
        return None;
    }
    // A word such as `CI` keeps its capitals.
    if let [b'A'..=b'Z', b'a'..=b'z', ..] = sentence.as_bytes() {
        sentence[..1].make_ascii_lowercase();
    }
    sentence.truncate(sentence.trim_end_matches(['.', '!', '?']).len());
    Some(sentence)
}

fn quote_pattern(pattern: &str) -> String {
    format!("\"{}\"", collapse_spaces(pattern))
}

/// The patterns in quotes, as a list in this language.
fn join_patterns<Pattern: AsRef<str>>(
    patterns: &[Pattern],
    form: ListForm,
    locale: Locale,
) -> String {
    let quoted: Vec<String> = patterns
        .iter()
        .map(|pattern| quote_pattern(pattern.as_ref()))
        .collect();
    join_list(locale, form, &quoted)
}

/// What a Text match asks of a line, such as `reads "Done"`.
#[must_use]
pub fn text_match_rule(final_line: Option<&str>, locale: Locale) -> Option<String> {
    let TextMatchPatterns {
        plain,
        negated: written,
    } = parse_text_match(final_line);
    if plain.is_empty() && written.is_empty() {
        return None;
    }
    let any_of = |patterns: &[&str]| join_patterns(patterns, ListForm::Or, locale);
    let negated: Vec<&str> = written
        .into_iter()
        .filter(|pattern| pattern_can_match(pattern))
        .collect();
    let rule = if !text_match_can_match(final_line) {
        text!(
            "reads {patterns}",
            patterns = any_of(&text_match_lines(final_line))
        )
    } else if negated.is_empty() {
        text!("reads {patterns}", patterns = any_of(&plain))
    } else if !plain.is_empty() {
        text!(
            "reads {patterns}, but not {excluded}",
            patterns = any_of(&plain),
            excluded = any_of(&negated)
        )
    } else {
        match negated[..] {
            [only] => text!("does not read {pattern}", pattern = any_of(&[only])),
            [first, second] => text!(
                "reads neither {first} nor {second}",
                first = quote_pattern(first),
                second = quote_pattern(second)
            ),
            _ => text!(
                "reads none of {patterns}",
                patterns = join_patterns(&negated, ListForm::And, locale)
            ),
        }
    };
    Some(rule.in_language(locale))
}

/// `Only if the last line reads "Done".`
#[must_use]
pub fn describe_automation_text_match(
    final_line: Option<&str>,
    locale: Locale,
    source: TextMatchSource,
) -> Option<String> {
    let rule = text_match_rule(final_line, locale)?;
    let sentence = match source {
        TextMatchSource::User => text!("Only if your message {rule}.", rule = rule),
        TextMatchSource::Agent => text!("Only if the last line {rule}.", rule = rule),
    };
    Some(sentence.in_language(locale))
}

#[must_use]
pub fn describe_automation_frequency(max_runs: Option<Number>, locale: Locale) -> Option<String> {
    max_runs.map(|max_runs| {
        text!(
            "{maxRuns, plural, =1 {At most once until you move the task.} other {At most # times until you move the task.}}",
            maxRuns = max_runs.get()
        )
        .in_language(locale)
    })
}

/// The row's Condition and Frequency as sentences. A Text match stands in for a condition in prose.
#[must_use]
pub fn describe_automation_guards(row: &AutomationMarksRow<'_>, locale: Locale) -> Option<String> {
    let text_match = describe_automation_text_match(row.final_line, locale, row.text_match_source)
        .filter(|_| row.trigger == AutomationTrigger::TurnEnd);
    let condition = text_match.or_else(|| describe_automation_condition(row.condition, locale));
    let parts: Vec<String> = condition
        .into_iter()
        .chain(describe_automation_frequency(row.max_runs, locale))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The text on one line, cut to about `max` UTF-16 units. The original's default is 60.
#[must_use]
pub fn first_line(text: &str, max: usize) -> String {
    let collapsed = collapse_spaces(text);
    let collapsed = js::trim(&collapsed);
    if js::length(collapsed) <= max {
        return collapsed.to_owned();
    }
    js::trim_end(&js::first_units(collapsed, max.saturating_sub(1))).to_owned() + "..."
}

/// The host and port of an address, which never shows the secret the rest of it may hold.
#[must_use]
pub fn host_of(url: &str) -> String {
    let Ok(address) = Url::parse(url) else {
        return first_line(url, 40);
    };
    let host = address.host_str().unwrap_or_default();
    address
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::DEFAULT_PRIORITY_CONFIG;
    use serde::Deserialize;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[derive(Deserialize)]
    struct Row {
        r#type: AutomationType,
        trigger: AutomationTrigger,
        config: AutomationConfig,
        condition: Option<String>,
        final_line: Option<String>,
        text_match_source: Option<TextMatchSource>,
        filter: Option<AutomationTaskFilter>,
        max_runs: Option<Number>,
    }

    #[test]
    fn describes_what_a_row_does() {
        for case in load(CRATE, "describe-automation") {
            let (automation_type, config) = (case.argument(0), case.argument(1));
            let sentence = describe_automation_sentence(automation_type, &config, Locale::En);
            assert_eq!(
                describe_automation(automation_type, &config, Locale::En),
                sentence.text
            );
            case.assert_returns(&sentence);
        }
    }

    #[test]
    fn describes_when_a_row_runs() {
        for case in load(CRATE, "describe-automation-marks") {
            let row: Row = case.argument(0);
            let marks_row = AutomationMarksRow {
                automation_type: row.r#type,
                trigger: row.trigger,
                config: &row.config,
                condition: row.condition.as_deref(),
                final_line: row.final_line.as_deref(),
                text_match_source: row.text_match_source.unwrap_or(TextMatchSource::Agent),
                filter: row.filter.as_ref(),
                max_runs: row.max_runs,
            };
            let guard = FirstMessageGuard {
                filter: row.filter.clone(),
                condition: row.condition.clone(),
            };
            let labels: Option<Vec<String>> = case.argument(1);
            let levels: Vec<&str> = match &labels {
                Some(labels) => labels.iter().map(String::as_str).collect(),
                None => DEFAULT_PRIORITY_CONFIG
                    .iter()
                    .map(|level| level.label)
                    .collect(),
            };
            case.assert_returns(&(
                describe_automation_marks(&marks_row, Locale::En, &levels),
                describe_automation_marks_in_words(&marks_row, Locale::En, &levels),
                describe_automation_guards(&marks_row, Locale::En),
                describe_first_message_condition_mark(&guard, Locale::En, &levels),
            ));
        }
    }

    #[test]
    fn joins_patterns_in_the_language() {
        for case in load(CRATE, "text-match-rule") {
            let final_line: String = case.argument(0);
            case.assert_returns(&text_match_rule(Some(&final_line), Locale::En));
        }
        // The original's own test, whose German has no catalog. Here the words are German as well.
        let german = text_match_rule(Some("A\nB"), Locale::De).unwrap();
        assert!(german.contains(r#""A" oder "B""#), "{german}");
    }

    #[test]
    fn cuts_a_value() {
        for case in load(CRATE, "automation-values") {
            // A text and how often it stands there, so a long one stays small in the recording.
            let (part, times): (String, usize) = (case.argument(0), case.argument(1));
            let value = part.repeat(times);
            case.assert_returns(&(
                whole_first_line(&value),
                js::length(&whole_value(&value)),
                first_line(&value, 60),
                host_of(&value),
                describe_automation_condition(Some(&value), Locale::En),
            ));
        }
        for case in load(CRATE, "automation-value-max") {
            case.assert_returns(&AUTOMATION_VALUE_MAX);
        }
    }
}
