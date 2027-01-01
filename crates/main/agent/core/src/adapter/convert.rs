//! Between the types of the agents' crates and the ones here. The crates name the fields alike, and share no type,
//! so most of these are macros.

use kangentic_agent_common::agent::prompt::answer_session;
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::conversation::RunTranscriptInput;
use kangentic_shared_types::{
    AgentCallUsage, AgentPermissionEntry, PermissionMode, SessionUsageModel,
};

use super::types::{ConfiguredModel, OnAnswerEvent, OnUsage, RunTranscript};

/// `AgentAdapter`'s `facts`, `detect` and `invalidate_detection_cache`, over an adapter with a detector.
macro_rules! detected_by {
    ($($invalidate:tt)+) => {
        fn facts(&self) -> &$crate::adapter::AgentFacts {
            &self.facts
        }

        fn detect(
            &self,
            override_path: Option<&str>,
            options: kangentic_agent_common::agent::cli::agent_detector::DetectOptions,
        ) -> $crate::adapter::Asked<
            std::sync::Arc<kangentic_agent_common::agent::cli::agent_detector::AgentInfo>,
        > {
            let (adapter, path) = (self.adapter.clone(), override_path.map(str::to_owned));
            $crate::adapter::run::waits(async move { adapter.detect(path.as_deref(), options).await })
        }

        fn invalidate_detection_cache(&self) {
            self.adapter.$($invalidate)+;
        }
    };
}

/// A `ParsedTranscript` of a crate.
macro_rules! transcript {
    ($parsed:expr) => {{
        let parsed = $parsed;
        $crate::adapter::ParsedTranscript {
            entries: std::sync::Arc::new(parsed.entries),
            source_path: parsed.source_path,
            total_position: None,
        }
    }};
}

/// A `ParsedTranscriptWindow` of a crate whose agent counts usage by no message id.
macro_rules! transcript_window {
    ($parsed:expr, $request:expr) => {{
        let parsed = $parsed;
        $crate::adapter::ParsedTranscriptWindow {
            entries: parsed.entries,
            source_path: parsed.source_path,
            next_byte_offset: parsed.next_byte_offset,
            total_bytes: parsed.total_bytes,
            first_byte_offset: parsed.first_byte_offset,
            end_byte: parsed.end_byte,
            attributed_message_ids: $request.attributed_message_ids,
        }
    }};
}

macro_rules! subagent_signature {
    ($signature:expr) => {
        $signature.map(|signature| $crate::adapter::SubagentTranscriptSignature {
            file_count: signature.file_count.into(),
            total_size: signature.total_size.into(),
            max_mtime_ms: signature.max_mtime_ms,
        })
    };
}

macro_rules! subagent_usage {
    ($parsed:expr) => {{
        let parsed = $parsed;
        $crate::adapter::ParsedSubagentUsage {
            directory_present: parsed.directory_present,
            complete: parsed.complete,
            source_path: parsed.source_path,
            turns: parsed
                .turns
                .into_iter()
                .map(|turn| $crate::adapter::SubagentUsageTurn {
                    turn_uuid: turn.turn_uuid,
                    subagent_id: turn.subagent_id,
                    agent_type: turn.agent_type,
                    spawn_depth: turn.spawn_depth.map(Into::into),
                    parent_tool_use_id: turn.parent_tool_use_id,
                    ts: turn.ts,
                    model: turn.model,
                    usage: turn.usage,
                })
                .collect(),
            spawn_links: parsed
                .spawn_links
                .into_iter()
                .map(|link| $crate::adapter::SubagentSpawnLink {
                    tool_use_id: link.tool_use_id,
                    turn_uuid: link.turn_uuid,
                })
                .collect(),
        }
    }};
}

/// A `ConfiguredModel` of a crate.
macro_rules! configured_model {
    ($model:expr) => {
        $model.map(|model| $crate::adapter::ConfiguredModel {
            id: model.id,
            display_name: model.display_name,
        })
    };
}

/// A `SettingsChangeSpec` that owns its text, of a crate.
macro_rules! settings_change {
    ($type:path, $change:expr) => {{
        let change = $change;
        $type {
            model: change.model.clone(),
            model_changed: change.model_changed,
            effort: change.effort.clone(),
            effort_changed: change.effort_changed,
        }
    }};
}

/// The model of a crate that answers with the one of a session's usage.
pub(super) fn usage_model(model: SessionUsageModel) -> ConfiguredModel {
    ConfiguredModel {
        id: model.id,
        display_name: model.display_name,
    }
}

/// For an agent that names a model by its id alone.
pub(super) fn model_by_id(id: String) -> ConfiguredModel {
    ConfiguredModel {
        display_name: id.clone(),
        id,
    }
}

pub(super) fn permission_entries(entries: &[(PermissionMode, &str)]) -> Vec<AgentPermissionEntry> {
    let entry = |&(mode, label): &(PermissionMode, &str)| AgentPermissionEntry {
        mode: mode.into(),
        label: label.to_owned(),
    };
    entries.iter().map(entry).collect()
}

/// A listener as the crates take it that call it themselves.
pub(super) fn event_listener(
    on_event: Option<OnAnswerEvent>,
) -> Option<Box<dyn FnMut(AnswerStreamEvent) + Send>> {
    on_event.map(|on_event| -> Box<dyn FnMut(AnswerStreamEvent) + Send> {
        Box::new(move |event| on_event(event))
    })
}

/// The same for a crate that uses the events of an open session.
pub(super) fn session_event_listener(
    on_event: Option<OnAnswerEvent>,
) -> Option<answer_session::OnAnswerEvent> {
    on_event.map(|on_event| -> answer_session::OnAnswerEvent {
        Box::new(move |event| {
            on_event(match event {
                answer_session::AnswerStreamEvent::Text { text } => {
                    AnswerStreamEvent::Text { text }
                }
                answer_session::AnswerStreamEvent::Tool { name } => {
                    AnswerStreamEvent::Tool { name }
                }
            });
        })
    })
}

pub(super) fn usage_listener(
    on_usage: Option<OnUsage>,
) -> Option<Box<dyn FnOnce(AgentCallUsage) + Send>> {
    on_usage.map(|on_usage| -> Box<dyn FnOnce(AgentCallUsage) + Send> {
        Box::new(move |usage| on_usage(usage))
    })
}

impl RunTranscript {
    pub(super) fn as_input(&self) -> RunTranscriptInput<'_> {
        RunTranscriptInput {
            transcript_path: self.transcript_path.as_deref(),
            agent_session_id: self.agent_session_id.as_deref(),
            cwd: self.cwd.as_deref(),
            place: self.place.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn an_open_sessions_words_stay_words_and_its_tools_stay_tools() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&heard);
        let listener: OnAnswerEvent = Arc::new(move |event| kept.lock().unwrap().push(event));
        let mut listener = session_event_listener(Some(listener)).unwrap();
        let text = "Read the file".to_owned();
        listener(answer_session::AnswerStreamEvent::Text { text: text.clone() });
        let name = "Read".to_owned();
        listener(answer_session::AnswerStreamEvent::Tool { name: name.clone() });
        let expected = [
            AnswerStreamEvent::Text { text },
            AnswerStreamEvent::Tool { name },
        ];
        assert_eq!(*heard.lock().unwrap(), expected);
    }

    #[test]
    fn the_usage_of_an_answer_reaches_whoever_counts_it() {
        let usage: AgentCallUsage = serde_json::from_value(serde_json::json!({
            "model": "haiku", "inputTokens": 1, "cacheCreationInputTokens": 2,
            "cacheReadInputTokens": 3, "outputTokens": 4, "costUsd": null,
        }))
        .unwrap();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&heard);
        let listener: OnUsage = Arc::new(move |usage| kept.lock().unwrap().push(usage));
        usage_listener(Some(listener)).unwrap()(usage.clone());
        assert_eq!(*heard.lock().unwrap(), [usage]);
    }
}
