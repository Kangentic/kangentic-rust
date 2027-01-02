//! How the app's own values look to a phone, against `fixtures/record/mappers.ts`.

use std::sync::Arc;

use kangentic_agent_core::transcripts::{PhoneTranscript, ResolvedTaskTranscript};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityReason, SessionEvent, SessionUsage, SuspendedBy, TranscriptEntry,
};
use serde::Serialize;
use serde_json::Value;

use crate::app::PhoneBoards as _;
use crate::handlers::project_color::project_accent_color;
use crate::handlers::transcript_sync::{Conversation, TranscriptSync, slice_transcript_window};
use crate::handlers::wire_mappers::{
    activity_reason_wire, paused_by_wire, session_event_wire, session_usage_wire,
    spawn_progress_label_wire, transcript_entry_wire,
};
use crate::testing::cases;

/// Changes every text in a value.
fn each_text(value: Value, change: &impl Fn(String) -> String) -> Value {
    match value {
        Value::String(text) => Value::String(change(text)),
        Value::Array(values) => values
            .into_iter()
            .map(|value| each_text(value, change))
            .collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter();
            fields
                .map(|(key, value)| (key, each_text(value, change)))
                .collect()
        }
        other => other,
    }
}

/// A script writes a long text as `<length>x<text>`.
fn long(text: String) -> String {
    let Some((count, repeated)) = text.split_once('x') else {
        return text;
    };
    match count.parse() {
        Ok(count) if !repeated.is_empty() => repeated.repeat(count),
        _ => text,
    }
}

/// And its length stands for it in what comes back.
fn short(value: &impl Serialize) -> Value {
    each_text(serde_json::to_value(value).unwrap(), &|text| {
        let length = js::length(&text);
        if length > 3000 {
            format!("{length} long")
        } else {
            text
        }
    })
}

fn entry(value: Value) -> Arc<TranscriptEntry> {
    Arc::new(serde_json::from_value(each_text(value, &long)).unwrap())
}

/// A phone keeps the ids of a conversation only when it knows where it was read from and whether it was pieced
/// together, so both have to come through with the entries.
#[tokio::test]
async fn a_conversation_as_it_was_read_keeps_its_source_and_whether_it_was_pieced_together() {
    let desk = super::desktop::boards::desk();
    let column = desk.boards.columns("one").unwrap()[0].id.clone();
    let task = desk.task("one", &column, "Ran");
    let repos = desk.boards.repos.of(Some("one")).unwrap();
    let ran = serde_json::json!({
        "id": "session-1", "task_id": task, "session_type": "agent",
        "agent_session_id": "conversation-1", "command": "", "cwd": "", "status": "exited",
        "started_at": "2026-01-01T00:00:00.000Z",
    });
    repos.sessions().insert(super::world::read(&ran)).unwrap();
    let record = repos.sessions().find_by_any_id("session-1").unwrap();
    let said = entry(serde_json::json!({
        "kind": "system", "uuid": "u1", "ts": 1, "subtype": "session_boundary", "text": "",
    }));

    let resolved = ResolvedTaskTranscript {
        record: record.unwrap(),
        task_title: "Ran".to_owned(),
        agent_name: "agent".to_owned(),
        source: serde_json::from_value("archive".into()).unwrap(),
        source_path: None,
        entries: Arc::new(vec![Arc::clone(&said)]),
        degraded: true,
        unavailable_reason: None,
        sessions: Vec::new(),
        revision: 7,
        archived_agent_name: None,
        conversations: Vec::new(),
    };
    let resolved = PhoneTranscript::from(resolved);
    let conversation = Conversation::from(&resolved);

    assert_eq!(conversation.revision, 7);
    assert_eq!(conversation.entries.len(), 1);
    assert!(Arc::ptr_eq(&conversation.entries[0], &said));
    assert!(conversation.source == resolved.source);
    assert!(conversation.degraded);
}

#[test]
fn project_colors() {
    for case in cases("project-color") {
        case.assert_returns(&project_accent_color(&case.argument::<String>(0)));
    }
}

#[test]
fn transcript_entries() {
    for case in cases("transcript-entries") {
        case.assert_returns(&short(&transcript_entry_wire(&entry(case.argument(0)))));
    }
}

#[test]
fn what_changed_in_a_conversation() {
    for case in cases("transcript-sync") {
        let pool: Vec<_> = case
            .argument::<Vec<Value>>(0)
            .into_iter()
            .map(entry)
            .collect();
        let mut phone = TranscriptSync::default();
        let steps = case.argument::<Vec<(String, Value)>>(1).into_iter();
        let told = steps.map(|(what, reading)| {
            let numbers = reading["entries"].as_array().unwrap().iter();
            let entries: Vec<_> = numbers
                .map(|number| Arc::clone(&pool[usize::try_from(number.as_u64().unwrap()).unwrap()]))
                .collect();
            let source = reading
                .get("source")
                .cloned()
                .unwrap_or_else(|| "live".into());
            let conversation = Conversation {
                revision: reading["revision"].as_u64().unwrap(),
                entries: &entries,
                source: serde_json::from_value(source).unwrap(),
                degraded: reading
                    .get("degraded")
                    .is_some_and(|degraded| degraded == true),
            };
            if what == "diff" {
                return short(&phone.diff(conversation));
            }
            phone.seed(conversation);
            Value::Null
        });
        case.assert_returns(&told.collect::<Vec<_>>());
    }
}

#[test]
fn pages_of_a_conversation() {
    for case in cases("transcript-window") {
        let long_ones: Vec<usize> = case.argument(1);
        let words = case.argument::<Option<String>>(5);
        let words = words.as_deref().unwrap_or("80000xy");
        let entries = (0..case.argument::<usize>(0)).map(|index| {
            let text = if long_ones.contains(&index) { words } else { "z" };
            entry(serde_json::json!({ "kind": "user", "uuid": index.to_string(), "ts": 1000, "text": text }))
        });
        let entries: Vec<_> = entries.collect();
        let conversation = Conversation {
            revision: case.argument(2),
            entries: &entries,
            source: serde_json::from_value("live".into()).unwrap(),
            degraded: false,
        };
        let page = slice_transcript_window(conversation, case.argument(3), case.argument(4));
        case.assert_returns(&serde_json::json!({
            "revision": page.revision,
            "totalEntries": page.total_entries,
            "startIndex": page.start_index,
            "entries": short(&page.entries),
        }));
    }
}

#[test]
fn small_values() {
    for case in cases("spawn-progress-label") {
        let label: Option<String> = case.argument(0);
        case.assert_returns(&label.as_deref().and_then(spawn_progress_label_wire));
    }
    for case in cases("activity-reason") {
        case.assert_returns(&activity_reason_wire(&case.argument::<ActivityReason>(0)));
    }
    for case in cases("session-usage") {
        case.assert_returns(&session_usage_wire(&case.argument::<SessionUsage>(0)));
    }
    for case in cases("session-event") {
        case.assert_returns(&session_event_wire(&case.argument::<SessionEvent>(0)));
    }
    for case in cases("paused-by") {
        case.assert_returns(&paused_by_wire(case.argument::<Option<SuspendedBy>>(0)).as_str());
    }
}

/// A later version of the app may have written something this one does not know. A phone counts the entries,
/// so the entry keeps its place.
#[test]
fn what_a_later_version_wrote_keeps_its_place_in_the_conversation() {
    let later = entry(serde_json::json!({ "kind": "from_later", "uuid": "u9", "ts": 7 }));
    assert_eq!(
        serde_json::to_value(transcript_entry_wire(&later)).unwrap(),
        serde_json::json!({
            "kind": "system", "uuid": "u9", "ts": 0.0, "subtype": "session_boundary", "text": "",
        })
    );
    let turn = entry(serde_json::json!({
        "kind": "assistant", "uuid": "u1", "ts": 7,
        "blocks": [{ "type": "from_later" }, { "type": "text", "text": "done" }],
    }));
    let wire = serde_json::to_value(transcript_entry_wire(&turn)).unwrap();
    assert_eq!(
        wire["blocks"],
        serde_json::json!([{ "type": "text", "text": "done" }])
    );
}

/// A phone takes an entry by its place. When the entry there is another one, it has to read all again.
#[test]
fn a_system_line_or_an_unknown_one_that_is_replaced_by_another_resets_the_phone() {
    use kangentic_protocol::events::payloads::TranscriptEventPayload;

    let system = |uuid: &str, ts: u64| {
        entry(serde_json::json!({
            "kind": "system", "uuid": uuid, "ts": ts, "subtype": "session_boundary", "text": "",
        }))
    };
    let unknown = |uuid: &str, ts: u64| {
        entry(serde_json::json!({ "kind": "from_later", "uuid": uuid, "ts": ts }))
    };
    for make in [
        &system as &dyn Fn(&str, u64) -> Arc<TranscriptEntry>,
        &unknown,
    ] {
        let mut phone = TranscriptSync::default();
        let mut told = |revision, one: Arc<TranscriptEntry>| {
            let entries = [one];
            phone.diff(Conversation {
                revision,
                entries: &entries,
                source: serde_json::from_value("live".into()).unwrap(),
                degraded: false,
            })
        };
        told(1, make("u1", 1));
        let same = told(2, make("u1", 2));
        assert!(
            !matches!(same[..], [TranscriptEventPayload::Reset { .. }]),
            "{same:?}"
        );
        let other = told(3, make("u2", 2));
        assert!(
            matches!(other[..], [TranscriptEventPayload::Reset { .. }]),
            "{other:?}"
        );
    }
}
