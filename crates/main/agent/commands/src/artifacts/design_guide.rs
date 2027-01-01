//! The design guide, which an agent reads and changes for the owner: `design-guide-commands.ts`.

use std::cell::RefCell;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_artifacts::artifacts::design_guide_source::DesignGuideSource;
use kangentic_artifacts::artifacts::design_note_id::note_id_of;
use kangentic_artifacts::artifacts::design_roles::{DESIGN_GUIDE_TOOL, DesignRole};
use kangentic_shared_content::artifacts::design_guide::{
    DEFAULT_DESIGN_GUIDE_RULES, DesignGuideRule,
};
use kangentic_shared_content::artifacts::design_guide_changes::{
    apply_guide_changes, guide_rules_in_effect, shared_wording, with_guide_rule,
};
use kangentic_shared_content::artifacts::design_guide_version::design_guide_version;
use kangentic_shared_domain::js::{join_spaces, length, trim};
use kangentic_shared_types::{ArtifactNoteSender, DesignGuideChange, LocalArtifact, OrUnknown};
use serde_json::{Map, Value};

use crate::artifacts::{short_session, store_of, task_of};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::cut;
use crate::params::Params;
use crate::response::CommandResponse;

const MAX_GUIDE_RULE_CHARS: usize = 1_200;
/// For all changes together.
const MAX_GUIDE_CHANGES_CHARS: usize = 12_000;
const MAX_GUIDE_SUMMARY_CHARS: usize = 60;
const OPENING_WORDS: usize = 8;
/// A rule that shares this much of the note's wording, 0 to 1, is the note copied.
const COPIED_NOTE_WORDING: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuideAction {
    Add,
    Replace,
    Drop,
}

impl GuideAction {
    fn from_text(text: &str) -> Option<Self> {
        Some(match text {
            "add" => Self::Add,
            "replace" => Self::Replace,
            "drop" => Self::Drop,
            _ => return None,
        })
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Replace => "replace",
            Self::Drop => "drop",
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::Add => "The design guide has the new rule.",
            Self::Replace => "The design guide has the rule as you wrote it.",
            Self::Drop => "The rule is out of the design guide.",
        }
    }
}

fn one_line(text: &str) -> String {
    trim(&join_spaces(text)).to_owned()
}

/// A text as it is compared with another.
fn compared(text: &str) -> String {
    one_line(text).to_lowercase()
}

fn opening_words(text: &str) -> String {
    let line = one_line(text);
    let words: Vec<&str> = line.split(' ').collect();
    match words.get(..OPENING_WORDS) {
        Some(opening) if words.len() > OPENING_WORDS => format!("{}...", opening.join(" ")),
        _ => line,
    }
}

/// `checkedRule`: the text of a rule on one line.
fn checked_rule(given: Option<&str>) -> Result<String> {
    static BLANK_LINE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n[ \t]*\n", ""));
    static GUIDE_TAG: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"<\/?design_guide\b", "i"));
    let given = given
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let given = trim(&given);
    if given.is_empty() {
        return decline(
            "Pass rule. It is the whole rule, written so an agent that never saw the note can follow it.",
        );
    }
    if BLANK_LINE.is_match(given) {
        return decline(
            "A rule is one paragraph. Take the blank line out, or add each paragraph in a call of its own.",
        );
    }
    if GUIDE_TAG.is_match(given) {
        return decline(
            "A rule cannot hold a <design_guide> tag, because the guide is sent to agents inside one. Write the rule without it.",
        );
    }
    let rule = one_line(given);
    if length(&rule) > MAX_GUIDE_RULE_CHARS {
        return decline(format!(
            "That rule is {} characters, and one holds at most {MAX_GUIDE_RULE_CHARS}. Write it shorter, or keep it to its one topic and save the rest as a rule of its own.",
            length(&rule)
        ));
    }
    Ok(rule)
}

/// A list with one line for each rule.
fn rule_list<'a>(
    rules: impl IntoIterator<Item = &'a DesignGuideRule>,
    line: impl Fn(&str) -> String,
) -> String {
    let lines = rules
        .into_iter()
        .map(|rule| format!("- {}", line(&rule.text)));
    lines.collect::<Vec<_>>().join("\n")
}

/// `targetRule`: the one rule that starts with these words.
fn target_rule<'a>(
    rules: &'a [DesignGuideRule],
    target: Option<&str>,
) -> Result<&'a DesignGuideRule> {
    let target = compared(target.unwrap_or_default());
    if target.is_empty() {
        return decline(format!(
            "Pass target, the opening words of the rule to change. {DESIGN_GUIDE_TOOL} with action \"read\" prints the rules."
        ));
    }
    let matches = rules
        .iter()
        .filter(|rule| compared(&rule.text).starts_with(&target));
    match matches.collect::<Vec<_>>().as_slice() {
        [rule] => Ok(rule),
        [] => decline(format!(
            "No rule in the guide starts with those words. The rules start:\n{}",
            rule_list(rules, opening_words)
        )),
        several => {
            let units = length(&target) + 60;
            decline(format!(
                "{} rules start with those words. Pass more of the one you mean:\n{}",
                several.len(),
                rule_list(several.iter().copied(), |text| cut(&one_line(text), units))
            ))
        }
    }
}

fn changes_length(changes: &[DesignGuideChange]) -> usize {
    let texts = changes.iter().filter_map(|change| change.text.as_deref());
    texts.map(length).sum()
}

/// `changedGuide`: the owner's changes with this one among them.
fn changed_guide(
    current: &[DesignGuideChange],
    action: GuideAction,
    params: Params<'_>,
    at: &str,
) -> Result<Vec<DesignGuideChange>> {
    let defaults = &DEFAULT_DESIGN_GUIDE_RULES;
    let rules = guide_rules_in_effect(defaults, current);
    let target = match action {
        GuideAction::Add => None,
        _ => Some(target_rule(&rules, params.text("target"))?.key.as_ref()),
    };
    let text = match action {
        GuideAction::Drop => None,
        _ => Some(checked_rule(params.text("rule"))?),
    };
    if let Some(text) = &text {
        let is_same = |rule: &DesignGuideRule| {
            if Some(rule.key.as_ref()) == target {
                rule.text == *text
            } else {
                compared(&rule.text) == compared(text)
            }
        };
        if rules.iter().any(is_same) {
            return decline(
                "The guide already says exactly that, so there is nothing to change. Follow the rule.",
            );
        }
    }
    let next = with_guide_rule(defaults, current, target, text.as_deref(), at);
    let length = changes_length(&next);
    if length > MAX_GUIDE_CHANGES_CHARS && length > changes_length(current) {
        return decline(format!(
            "The owner's changes to the guide would hold {length} characters, and they hold at most {MAX_GUIDE_CHANGES_CHARS}. First merge two rules with action \"replace\" and drop the other, or drop one the guide no longer needs."
        ));
    }
    Ok(next)
}

/// Who sent a note, as the artifacts of the task have it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NoteSource {
    /// With their words.
    Owner(String),
    Relayed,
    Unknown,
    Missing,
}

/// `noteSource`
fn note_source(artifacts: &[LocalArtifact], note_id: &str) -> NoteSource {
    type Senders = Option<Vec<OrUnknown<ArtifactNoteSender>>>;
    let mut found = NoteSource::Missing;
    for artifact in artifacts {
        let pending: (&Option<Vec<String>>, &Senders, Option<bool>) = (
            &artifact.pending_prompt,
            &artifact.pending_prompt_from,
            artifact.pending_prompt_from_unknown,
        );
        let versions = artifact.versions.iter().map(|version| {
            (
                &version.prompt,
                &version.prompt_from,
                version.prompt_from_unknown,
            )
        });
        for (notes, from, unknown) in std::iter::once(pending).chain(versions) {
            for (index, text) in notes.iter().flatten().enumerate() {
                if note_id_of(&artifact.id, text) != note_id {
                    continue;
                }
                let sender = from.as_ref().and_then(|from| from.get(index));
                if unknown == Some(true) {
                    found = NoteSource::Unknown;
                } else if sender.is_some_and(|sender| *sender == ArtifactNoteSender::TaskAgent) {
                    found = NoteSource::Relayed;
                } else {
                    return NoteSource::Owner(text.clone());
                }
            }
        }
    }
    found
}

/// `ownersNote`: the words of the owner that a rule comes from. It needs a note that they sent.
async fn owners_note(params: Params<'_>, context: &CommandContext) -> Result<String> {
    const SEND_IT_THERE: &str =
        "Ask the owner to send it as a note on the design in the task's Artifacts view.";
    if context.caller.design_role == Some(DesignRole::TaskAgent) {
        return decline(format!(
            "Only this task's Design agent makes rules from the owner's notes, and a note you relay makes none. {SEND_IT_THERE}"
        ));
    }
    if context.caller.task_id.as_ref().is_none_or(String::is_empty) {
        return decline(
            "A rule comes from the owner, in a note they sent on a design or a message they typed in a Kangentic Command Terminal. This session has neither. Ask the owner to add it from one of those.",
        );
    }
    let note_id = one_line(params.text("noteId").unwrap_or_default());
    if note_id.is_empty() {
        return decline(format!(
            "Pass noteId, the id of the owner's note this rule comes from. The message that brought the notes names each one. If no note says it, there is no rule to add yet. {SEND_IT_THERE}"
        ));
    }
    let task = task_of(Params(&Map::new()), context)?;
    let artifacts = store_of(context)?.list(&task.id).await?;
    match note_source(&artifacts, &note_id) {
        NoteSource::Owner(text) => Ok(text),
        NoteSource::Relayed => decline(format!(
            "The task's agent relayed that note, and only a note the owner sent makes a rule. {SEND_IT_THERE}"
        )),
        NoteSource::Unknown => decline(format!(
            "The record of who sent that note is damaged, so it cannot make a rule. {SEND_IT_THERE}"
        )),
        NoteSource::Missing => decline(format!(
            "No note {note_id} on task #{}. Pass the id as the message that brought the notes gives it.",
            task.display_id
        )),
    }
}

/// Refuses a rule that is the note as the owner wrote it. A name or an option code left in is the agent's to catch.
fn refuse_copied_note(note: &str, rule: Option<&str>) -> Result<()> {
    if rule.is_none_or(|rule| shared_wording(note, rule) < COPIED_NOTE_WORDING) {
        return Ok(());
    }
    decline(
        "That rule is the owner's note copied, and a rule is a rewrite. Write the lasting preference in it as a rule for any design, without this design's option codes, names, paths or code, and call again. If nothing general is left, save no rule and go on with the drawing.",
    )
}

fn guide_text(changes: &[DesignGuideChange]) -> String {
    apply_guide_changes(&DEFAULT_DESIGN_GUIDE_RULES, changes)
}

/// Refuses a change made from another copy than the guide in effect, and gives the agent that one to work from.
fn refuse_outdated_copy(current: &[DesignGuideChange], given: Option<&str>) -> Result<()> {
    let guide = guide_text(current);
    let version = design_guide_version(&guide);
    let from = one_line(given.unwrap_or_default());
    if from == version {
        return Ok(());
    }
    let why = if from.is_empty() {
        "Pass guideVersion, the version of the guide you compared this change with."
    } else {
        "The design guide changed since your copy, so this change was not made."
    };
    decline(format!(
        "{why} The guide in effect is version {version}, below. Compare your change with it, then call again in this turn with guideVersion \"{version}\". If the guide already says it, there is nothing to change.\n\n{guide}"
    ))
}

pub(crate) async fn design_guide(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let guide = &context.app.design_guide;
    let action = params
        .given("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if action == "read" {
        let guide = guide_text(&guide.changes());
        return Ok(CommandResponse::message(format!(
            "The design guide in effect, version {}, one rule per paragraph:\n\n{guide}",
            design_guide_version(&guide)
        )));
    }
    let Some(action) = GuideAction::from_text(action) else {
        return decline("Pass action: \"read\", \"add\", \"replace\" or \"drop\".");
    };
    let summary = one_line(params.text("summary").unwrap_or_default());
    let summary_length = length(&summary);
    if summary.is_empty() || summary_length > MAX_GUIDE_SUMMARY_CHARS {
        let yours = if summary.is_empty() {
            String::new()
        } else {
            format!(" (yours is {summary_length})")
        };
        return decline(format!(
            "Pass summary, what the change says in one line of at most {MAX_GUIDE_SUMMARY_CHARS} characters{yours}. The owner reads it in a notification."
        ));
    }
    let session_id = context
        .caller
        .session_id
        .as_deref()
        .filter(|id| !id.is_empty());
    let source = match session_id {
        Some(session_id) => guide.source_of(session_id).await,
        None => DesignGuideSource::NotTerminal,
    };
    // The window of a task shows the change too. A Command Terminal has no task, so its change is in the main one.
    let shown_task = match source {
        DesignGuideSource::Owner => None,
        DesignGuideSource::NotOwner => {
            return decline(
                "The owner typed nothing in this turn, and a rule comes only from what they say. Ask them, and add the rule once they answer.",
            );
        }
        DesignGuideSource::Unreadable => {
            return decline(
                "Kangentic cannot read this conversation, so it cannot tell that the owner asked for this. Ask them to add the rule in Settings, Artifacts, Design guide.",
            );
        }
        DesignGuideSource::NotTerminal => {
            let note = owners_note(params, context).await?;
            if action != GuideAction::Drop {
                refuse_copied_note(&note, params.text("rule"))?;
            }
            context.caller.task_id.as_deref()
        }
    };
    let at = context.app.stamps.now();
    let version = RefCell::default();
    // The version is compared with the guide that the change is saved over. Else two agents could both pass.
    let edit = |current: &[DesignGuideChange]| {
        refuse_outdated_copy(current, params.text("guideVersion"))?;
        let next = changed_guide(current, action, params, &at)?;
        version.replace(design_guide_version(&guide_text(&next)));
        Ok(next)
    };
    let persisted = guide.save(&summary, &edit, shown_task)?;
    let version = version.into_inner();
    tracing::info!(
        "[DESIGN-GUIDE] {} by session {}",
        action.name(),
        short_session(context)
    );
    let kept = if persisted {
        ""
    } else {
        " Kangentic could not write its settings file, so the change is lost when it restarts. Tell the owner."
    };
    Ok(CommandResponse::message(format!(
        "{}{kept} The owner has been shown it and can undo it. New conversations get the changed guide. Yours keeps the one it has, so follow this change yourself from here. Now check the other rules against this change. Rewrite one that says otherwise, even in part, and when two cover the same topic, make them one rule and drop the other. The guide is now version {version}: pass that as guideVersion with your next change.",
        action.done()
    )))
}
