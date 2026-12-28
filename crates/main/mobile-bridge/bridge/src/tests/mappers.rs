//! How the app's own values look to a phone, against `fixtures/record/mappers.ts`.

use std::sync::Arc;

use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityReason, SessionEvent, SessionUsage, SuspendedBy, TranscriptEntry,
};
use serde::Serialize;
use serde_json::Value;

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
