//! `agent-reply.ts`: what an agent and its owner said, read from a conversation.

use std::collections::{HashSet, VecDeque};

use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, OrUnknown, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `AgentReply`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentReply {
    pub text: String,
    pub uuid: String,
    pub ts: Number,
}

/// A message sent while the agent worked, which the conversation does not hold yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub text: String,
    pub ts: Number,
}

/// `TurnUserMessages`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUserMessages {
    pub messages: Vec<String>,
    /// How many of them came before the last interrupt. Missing without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interrupted_after: Option<usize>,
}

/// `OwnerReply`. `shown` is what the agent had said since the reply before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OwnerReply {
    Message {
        text: String,
        shown: String,
    },
    /// To one question of a question box.
    Answer {
        text: String,
        question: String,
        shown: String,
    },
    Interrupt {
        shown: String,
    },
}

/// `isTaskNotificationText(text)`: a background job telling the agent that it ended, which nobody typed.
#[must_use]
pub fn is_task_notification_text(text: &str) -> bool {
    js::trim_start(text).starts_with("<task-notification>")
}

const fn is_interrupt(entry: &TranscriptEntry) -> bool {
    matches!(
        entry,
        TranscriptEntry::User {
            interrupt: Some(true),
            ..
        }
    )
}

const fn is_session_boundary(entry: &TranscriptEntry) -> bool {
    matches!(
        entry,
        TranscriptEntry::System {
            subtype: OrUnknown::Known(TranscriptSystemSubtype::SessionBoundary),
            ..
        }
    )
}

/// `isRealPrompt(entry)`: whether a turn starts here.
fn is_real_prompt(entry: &TranscriptEntry) -> bool {
    match entry {
        TranscriptEntry::User { text, .. } => !is_task_notification_text(text),
        TranscriptEntry::System { subtype, .. } => matches!(
            subtype,
            OrUnknown::Known(
                TranscriptSystemSubtype::Command | TranscriptSystemSubtype::SessionBoundary
            )
        ),
        _ => false,
    }
}

/// `textOf(entry)`: what the agent said in it, without its thinking and its tools.
fn text_of(entry: &TranscriptEntry) -> String {
    let TranscriptEntry::Assistant { blocks, .. } = entry else {
        return String::new();
    };
    let texts: Vec<&str> = blocks
        .iter()
        .filter_map(|block| match block {
            TranscriptBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    texts.join("\n\n")
}

/// `entry.ts`. Not a number for an entry that has none, which is before and after nothing.
fn time_of(entry: &TranscriptEntry) -> f64 {
    match entry {
        TranscriptEntry::User { ts, .. }
        | TranscriptEntry::Assistant { ts, .. }
        | TranscriptEntry::ToolResult { ts, .. }
        | TranscriptEntry::System { ts, .. } => ts.get(),
        TranscriptEntry::Unknown(entry) => {
            entry.get("ts").and_then(Value::as_f64).unwrap_or(f64::NAN)
        }
    }
}

/// `turnUserMessages(entries, queued, { skipsOpening })`: what the user typed, in the order of its time.
/// `skips_opening` leaves out the first prompt.
#[must_use]
pub fn turn_user_messages(
    entries: &[TranscriptEntry],
    queued: &[QueuedMessage],
    skips_opening: bool,
) -> TurnUserMessages {
    let mut messages: Vec<(&str, f64)> = Vec::new();
    let mut last_stop: Option<f64> = None;
    let mut opening_pending = skips_opening;
    for entry in entries {
        if is_interrupt(entry) {
            let time = time_of(entry);
            last_stop = Some(last_stop.map_or(time, |last| last.max(time)));
            continue;
        }
        if !is_real_prompt(entry) {
            continue;
        }
        if opening_pending && !is_session_boundary(entry) {
            opening_pending = false;
            continue;
        }
        if let TranscriptEntry::User { text, ts, .. } = entry {
            messages.push((text, ts.get()));
        }
    }
    let queued = queued
        .iter()
        .filter(|message| !is_task_notification_text(&message.text));
    messages.extend(queued.map(|message| (message.text.as_str(), message.ts.get())));
    // Two of the same time keep their order.
    messages.sort_by(|left, right| left.1.total_cmp(&right.1));
    TurnUserMessages {
        interrupted_after: last_stop
            .map(|stop| messages.iter().filter(|(_, time)| *time <= stop).count()),
        messages: messages
            .into_iter()
            .map(|(text, _)| text.to_owned())
            .collect(),
    }
}

/// `latestTurnMessages(entries, queued)`: what the user typed since the newest turn started. `None` when
/// none did.
#[must_use]
pub fn latest_turn_messages(
    entries: &[TranscriptEntry],
    queued: &[QueuedMessage],
) -> Option<Vec<String>> {
    let start = entries
        .iter()
        .rposition(|entry| is_real_prompt(entry) && !is_interrupt(entry))?;
    let started_at = time_of(&entries[start]);
    let queued: Vec<QueuedMessage> = queued
        .iter()
        .filter(|message| message.ts.get() >= started_at)
        .cloned()
        .collect();
    Some(turn_user_messages(&entries[start..], &queued, false).messages)
}

/// The replies found so far, and what the agent said since the last one.
#[derive(Default)]
struct OwnerReplies {
    replies: Vec<OwnerReply>,
    shown: Vec<String>,
}

impl OwnerReplies {
    fn shown(&self) -> String {
        self.shown.join("\n\n")
    }

    fn push(&mut self, reply: OwnerReply) {
        self.replies.push(reply);
        self.shown.clear();
    }

    fn push_message(&mut self, text: &str) {
        let (text, shown) = (text.to_owned(), self.shown());
        self.push(OwnerReply::Message { text, shown });
    }

    /// The queued messages from before `time`.
    fn push_queued(&mut self, pending: &mut VecDeque<&QueuedMessage>, time: f64) {
        while let Some(message) = pending.pop_front_if(|message| message.ts.get() < time) {
            self.push_message(&message.text);
        }
    }
}

/// `ownerRepliesAfter(entries, queued, marker)`: what the owner answered after the tool result that holds
/// `marker`. `None` when no result does.
#[must_use]
pub fn owner_replies_after(
    entries: &[TranscriptEntry],
    queued: &[QueuedMessage],
    marker: &str,
) -> Option<Vec<OwnerReply>> {
    let marked = entries.iter().position(
        |entry| matches!(entry, TranscriptEntry::ToolResult { content, .. } if content.contains(marker)),
    )?;
    let since = time_of(&entries[marked]);
    let mut pending: Vec<&QueuedMessage> = queued
        .iter()
        .filter(|message| message.ts.get() >= since && !is_task_notification_text(&message.text))
        .collect();
    pending.sort_by(|left, right| left.ts.get().total_cmp(&right.ts.get()));
    let mut pending = VecDeque::from(pending);
    let mut found = OwnerReplies::default();
    let mut question_calls = HashSet::new();
    for entry in &entries[marked + 1..] {
        found.push_queued(&mut pending, time_of(entry));
        match entry {
            TranscriptEntry::Assistant { blocks, .. } => {
                let text = text_of(entry);
                if !js::trim(&text).is_empty() {
                    found.shown.push(text);
                }
                question_calls.extend(blocks.iter().filter_map(|block| match block {
                    TranscriptBlock::ToolUse {
                        id,
                        asks_user: Some(true),
                        ..
                    } => Some(id),
                    _ => None,
                }));
            }
            TranscriptEntry::ToolResult {
                answers: Some(answers),
                tool_use_id,
                ..
            } if question_calls.contains(tool_use_id) => {
                let shown = if answers.len() == 1 {
                    found.shown()
                } else {
                    String::new()
                };
                for answer in answers {
                    found.push(OwnerReply::Answer {
                        text: answer.answer.clone(),
                        question: answer.question.clone(),
                        shown: shown.clone(),
                    });
                }
            }
            TranscriptEntry::User { .. } if is_interrupt(entry) => {
                let shown = found.shown();
                found.push(OwnerReply::Interrupt { shown });
            }
            TranscriptEntry::User { text, .. } if !is_task_notification_text(text) => {
                found.push_message(text);
            }
            _ => {}
        }
    }
    found.push_queued(&mut pending, f64::INFINITY);
    Some(found.replies)
}

/// `finalAgentReply(entries)`: the last message of the newest turn.
#[must_use]
pub fn final_agent_reply(entries: &[TranscriptEntry]) -> Option<AgentReply> {
    let last = entries
        .iter()
        .enumerate()
        .rev()
        .take_while(|(_, entry)| !is_real_prompt(entry))
        .find(|(_, entry)| !js::trim(&text_of(entry)).is_empty())
        .map(|(index, _)| index)?;
    let TranscriptEntry::Assistant { uuid, ts, .. } = &entries[last] else {
        return None;
    };
    // One message can be written as several entries in a row.
    let first = entries[..last]
        .iter()
        .rposition(|entry| !matches!(entry, TranscriptEntry::Assistant { .. }))
        .map_or(0, |before| before + 1);
    let parts: Vec<String> = entries[first..=last]
        .iter()
        .map(text_of)
        .filter(|part| !js::trim(part).is_empty())
        .collect();
    Some(AgentReply {
        text: js::trim(&parts.join("\n\n")).to_owned(),
        uuid: uuid.clone(),
        ts: *ts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::{Case, load};

    fn cases(name: &str) -> impl Iterator<Item = Case> {
        load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
    }

    #[test]
    fn reads_each_conversation_as_the_original() {
        for case in cases("reply-notification-text") {
            case.assert_returns(&is_task_notification_text(&case.argument::<String>(0)));
        }
        for case in cases("reply-turn-messages") {
            let (entries, queued): (Vec<_>, Vec<_>) = (case.argument(0), case.argument(1));
            case.assert_returns(
                &[false, true].map(|skips| turn_user_messages(&entries, &queued, skips)),
            );
        }
        for case in cases("reply-latest-turn") {
            let (entries, queued): (Vec<_>, Vec<_>) = (case.argument(0), case.argument(1));
            case.assert_returns(&latest_turn_messages(&entries, &queued));
        }
        for case in cases("reply-owner") {
            let (entries, queued): (Vec<_>, Vec<_>) = (case.argument(0), case.argument(1));
            case.assert_returns(&owner_replies_after(&entries, &queued, "MARK"));
        }
        for case in cases("reply-final") {
            case.assert_returns(&final_agent_reply(&case.argument::<Vec<_>>(0)));
        }
    }
}
