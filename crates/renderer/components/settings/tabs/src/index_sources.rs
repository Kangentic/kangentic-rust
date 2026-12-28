//! What each line of the Index card says: `index-sources.ts`. The Knowledge Graph's own Index panel uses it too, so
//! nothing here asks for the settings.

use kangentic_i18n::{Locale, Message, format_number, msg, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AnswerSetupGap, KnowledgeGraphCodeStatus, KnowledgeGraphCodeStatusState,
    KnowledgeGraphSourceStatus, KnowledgeGraphSummaryCountsState, KnowledgeGraphSummaryStatus,
    Number, SummaryChoice, SummaryChoiceCount,
};
use kangentic_ui_hooks::knowledge_graph_support::knowledge_graph_unavailable_tag;
use kangentic_ui_settings_panel::settings::settings_card::{CardSource, CardSourceTone};

/// The part of a [`CardSource`] that says how far a source is. The caller adds its name and its switch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SourceLineState {
    pub value: Option<String>,
    pub tone: CardSourceTone,
    pub problem: Option<String>,
    /// Of 100.
    pub percent: Option<f64>,
    pub progress_label: Option<String>,
    pub requirement: Option<String>,
}

impl From<SourceLineState> for CardSource {
    fn from(state: SourceLineState) -> Self {
        Self {
            value: state.value,
            tone: state.tone,
            problem: state.problem,
            percent: state.percent,
            progress_label: state.progress_label,
            requirement: state.requirement,
            ..Self::default()
        }
    }
}

/// `SUMMARIES_INFO`
#[must_use]
pub const fn summaries_info() -> Message {
    msg!(
        "A sentence or two per Done task, written in the background from its title, description, files and commits."
    )
}

/// `CODE_INFO`
#[must_use]
pub const fn code_info() -> Message {
    msg!(
        "The default branch's source and docs, kept current; tests, data files and files over 256 KB are skipped."
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRequirementInput {
    /// The local model runs on this computer.
    pub knowledge_graph_supported: bool,
    pub semantic_enabled: bool,
    pub answer_capable_agents: usize,
    pub agent_setup: Option<AnswerSetupGap>,
    pub agent_chosen: bool,
}

/// What the lines with a switch still need.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceRequirements {
    pub summaries: Option<String>,
    pub code: Option<String>,
}

#[must_use]
pub fn source_requirements(input: SourceRequirementInput) -> SourceRequirements {
    let both = |text: String| SourceRequirements {
        summaries: Some(text.clone()),
        code: Some(text),
    };
    if !input.knowledge_graph_supported {
        both(knowledge_graph_unavailable_tag())
    } else if !input.semantic_enabled {
        both(t!("Needs the Knowledge Graph"))
    } else if input.answer_capable_agents == 0 {
        both(t!("Needs a supported agent"))
    } else {
        SourceRequirements {
            summaries: input.agent_setup.map(|gap| match gap {
                AnswerSetupGap::Agent => t!("Needs an agent"),
                AnswerSetupGap::Model => t!("Needs a model"),
            }),
            code: (!input.agent_chosen).then(|| t!("Needs an agent")),
        }
    }
}

#[must_use]
pub fn time_left(minutes: Number) -> String {
    let minutes = minutes.get();
    if minutes < 90.0 {
        let minutes = if minutes < 1.5 {
            1.0
        } else {
            js::round(minutes)
        };
        t!(
            "{minutes, plural, one {# min left} other {# min left}}",
            minutes = minutes
        )
    } else {
        let hours = js::round(minutes / 30.0) / 2.0;
        t!(
            "{hours, plural, one {# hr left} other {# hr left}}",
            hours = hours
        )
    }
}

/// How many percent `part` is of `whole`, rounded down, so it never says 100 too early.
fn share(part: Number, whole: Number) -> Number {
    if whole > 0.0 {
        Number::from((part.get() / whole.get() * 100.0).floor())
    } else {
        Number::ZERO
    }
}

fn running_line(
    percent: Number,
    minutes_left: Option<Number>,
    progress_label: String,
) -> SourceLineState {
    let value = match minutes_left {
        None => format!("{percent}%"),
        Some(minutes) => t!(
            "{percent}%, {timeLeft}",
            percent = percent.to_string(),
            timeLeft = time_left(minutes)
        ),
    };
    SourceLineState {
        value: Some(value),
        percent: Some(percent.get()),
        progress_label: Some(progress_label),
        ..SourceLineState::default()
    }
}

fn line(value: String, tone: CardSourceTone) -> SourceLineState {
    SourceLineState {
        value: Some(value),
        tone,
        ..SourceLineState::default()
    }
}

fn required(requirement: &str) -> SourceLineState {
    SourceLineState {
        requirement: Some(requirement.to_owned()),
        ..SourceLineState::default()
    }
}

/// `count.toLocaleString()`
fn count_text(count: Number) -> String {
    format_number(Locale::En, count.get())
}

#[must_use]
pub fn not_yet_indexed() -> SourceLineState {
    line(t!("Not yet indexed"), CardSourceTone::Muted)
}

/// The line of a source that has no switch.
#[must_use]
pub fn always_on_line(
    source: Option<&KnowledgeGraphSourceStatus>,
    progress_label: String,
) -> SourceLineState {
    let Some(source) = source else {
        return SourceLineState::default();
    };
    if let Some(percent) = source.percent {
        running_line(percent, source.minutes_left, progress_label)
    } else if source.count == 0.0 {
        not_yet_indexed()
    } else {
        line(count_text(source.count), CardSourceTone::Ready)
    }
}

fn is_same_choice(written: &SummaryChoiceCount, choice: &SummaryChoice) -> bool {
    (&written.agent, &written.model, &written.effort)
        == (&choice.agent, &choice.model, &choice.effort)
}

#[must_use]
pub fn summaries_line(
    on: bool,
    summaries: Option<&KnowledgeGraphSummaryStatus>,
    requirement: Option<&str>,
) -> SourceLineState {
    if let Some(requirement) = requirement.filter(|text| !text.is_empty()) {
        return required(requirement);
    }
    let Some(summaries) = summaries else {
        return SourceLineState::default();
    };
    let (written, finished) = (summaries.written, summaries.finished_tasks);
    let to_write = (finished.get() - written.get()).max(0.0);
    let count = count_text(written);
    if !on {
        return if to_write > 0.0 {
            let tasks = t!(
                "{toWrite, plural, one {# task} other {# tasks}}",
                toWrite = to_write
            );
            line(tasks, CardSourceTone::Muted)
        } else if finished > 0.0 {
            line(count, CardSourceTone::Ready)
        } else {
            line(t!("No Done tasks yet"), CardSourceTone::Muted)
        };
    }
    let is_writing = summaries.state == KnowledgeGraphSummaryCountsState::Writing;
    if is_writing && summaries.awaiting_rewrite > 0.0 && summaries.choice.is_some() {
        let total: Number = summaries.written_with.iter().map(|entry| entry.count).sum();
        let done = (total.get() - summaries.awaiting_rewrite.get()).max(0.0);
        let percent = share(Number::from(done), total);
        return running_line(percent, summaries.minutes_left, t!("Summaries rewritten"));
    }
    if summaries.state == KnowledgeGraphSummaryCountsState::Retrying {
        let wait = summaries.retry_in_ms.unwrap_or(Number::ZERO).get();
        let minutes = js::round(wait / 60_000.0).max(1.0);
        let retry = t!(
            "{minutes, plural, one {retrying in # min} other {retrying in # min}}",
            minutes = minutes
        );
        return SourceLineState {
            problem: Some(t!("A call failed")),
            ..line(retry, CardSourceTone::Caution)
        };
    }
    if finished == 0.0 {
        return line(t!("No Done tasks yet"), CardSourceTone::Neutral);
    }
    if to_write == 0.0 {
        let matches = summaries.choice.as_ref().is_none_or(|choice| {
            let mut written = summaries.written_with.iter();
            written.all(|entry| is_same_choice(entry, choice))
        });
        let tone = if matches {
            CardSourceTone::Ready
        } else {
            CardSourceTone::Neutral
        };
        return line(count, tone);
    }
    if is_writing {
        let percent = share(written, finished);
        return running_line(percent, summaries.minutes_left, t!("Summaries written"));
    }
    let finished = count_text(finished);
    let value = if summaries.skipped > 0.0 {
        t!(
            "{count} of {finished}, {skipped} skipped",
            count = count,
            finished = finished,
            skipped = count_text(summaries.skipped)
        )
    } else {
        t!("{count} of {finished}", count = count, finished = finished)
    };
    line(value, CardSourceTone::Neutral)
}

#[must_use]
pub fn code_line(
    code: Option<&KnowledgeGraphCodeStatus>,
    requirement: Option<&str>,
) -> SourceLineState {
    if let Some(requirement) = requirement.filter(|text| !text.is_empty()) {
        return required(requirement);
    }
    let Some(code) = code else {
        return SourceLineState::default();
    };
    let files = || {
        t!(
            "{count, plural, one {# file} other {# files}}",
            count = code.files.get()
        )
    };
    match code.state {
        KnowledgeGraphCodeStatusState::Estimate => line(files(), CardSourceTone::Muted),
        KnowledgeGraphCodeStatusState::Reading => {
            running_line(Number::ZERO, None, t!("Source code embedded"))
        }
        KnowledgeGraphCodeStatusState::Indexing => {
            let percent = share(code.embedded, code.passages);
            running_line(percent, code.minutes_left, t!("Source code embedded"))
        }
        KnowledgeGraphCodeStatusState::Ready => line(files(), CardSourceTone::Ready),
        KnowledgeGraphCodeStatusState::NothingCommitted => {
            line(t!("Nothing committed yet"), CardSourceTone::Muted)
        }
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::{Case, load};
    use serde_json::{Map, Value, json};

    use super::*;

    fn written(state: SourceLineState) -> Value {
        let tone = match state.tone {
            CardSourceTone::Neutral => None,
            CardSourceTone::Ready => Some("ready"),
            CardSourceTone::Muted => Some("muted"),
            CardSourceTone::Caution => Some("caution"),
        };
        let fields = [
            ("value", state.value.map(Value::from)),
            ("tone", tone.map(Value::from)),
            ("problem", state.problem.map(Value::from)),
            (
                "percent",
                state.percent.map(|percent| json!(Number::from(percent))),
            ),
            ("progressLabel", state.progress_label.map(Value::from)),
            ("requirement", state.requirement.map(Value::from)),
        ];
        let said = fields
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_owned(), value?)));
        Value::Object(said.collect::<Map<_, _>>())
    }

    fn requirements(case: &Case) -> Value {
        let input: Value = case.argument(1);
        let is = |name: &str| input[name] == true;
        let requirements = source_requirements(SourceRequirementInput {
            knowledge_graph_supported: is("knowledgeGraphSupported"),
            semantic_enabled: is("semanticEnabled"),
            answer_capable_agents: input["answerCapableAgents"]
                .as_u64()
                .map_or(0, |count| count as usize),
            agent_setup: serde_json::from_value(input["agentSetup"].clone()).expect("a gap"),
            agent_chosen: is("agentChosen"),
        });
        json!([requirements.summaries, requirements.code])
    }

    #[test]
    fn the_lines_are_those_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "index-sources") {
            let name: String = case.argument(0);
            let requirement = || case.argument::<Option<String>>(3);
            let said = match name.as_str() {
                "timeLeft" => json!(time_left(case.argument(1))),
                "sourceRequirements" => requirements(&case),
                "notYetIndexed" => written(not_yet_indexed()),
                "alwaysOnLine" => {
                    let source: Option<KnowledgeGraphSourceStatus> = case.argument(1);
                    written(always_on_line(source.as_ref(), case.argument(2)))
                }
                "summariesLine" => {
                    let summaries: Option<KnowledgeGraphSummaryStatus> = case.argument(2);
                    written(summaries_line(
                        case.argument(1),
                        summaries.as_ref(),
                        requirement().as_deref(),
                    ))
                }
                "codeLine" => {
                    let code: Option<KnowledgeGraphCodeStatus> = case.argument(1);
                    let requirement: Option<String> = case.argument(2);
                    written(code_line(code.as_ref(), requirement.as_deref()))
                }
                _ => json!([summaries_info().show(), code_info().show()]),
            };
            case.assert_returns(&said);
        }
    }
}
