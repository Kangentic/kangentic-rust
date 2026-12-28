use indexmap::IndexMap;
use kangentic_agent_launch::bounded::{BoundedLruOptions, held_bytes, touch_bounded};
use kangentic_agent_launch::conversation::*;
use kangentic_agent_launch::text::{slice_keeping_pairs, without_byte_order_mark};
use kangentic_shared_types::{Number, SessionStartReport, TranscriptEntry};
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::{assert_constant, each_case};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct History {
    conversation_id: String,
    cursor: String,
}

impl From<History> for TruncatedHistory {
    fn from(history: History) -> Self {
        Self {
            conversation_id: history.conversation_id,
            cursor: history.cursor,
        }
    }
}

#[test]
fn cuts_small_texts() {
    each_case("without-byte-order-mark", |case| {
        case.assert_returns(&without_byte_order_mark(&case.argument::<String>(0)));
    });
    each_case("slice-keeping-pairs", |case| {
        case.assert_returns(&slice_keeping_pairs(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    });
}

#[test]
fn drops_the_oldest_of_a_cache() {
    each_case("touch-bounded", |case| {
        let mut map: IndexMap<String, u64> =
            case.argument::<Vec<(String, u64)>>(0).into_iter().collect();
        let size_of = |size: &u64| *size;
        let options = BoundedLruOptions {
            limit: case.argument(2),
            byte_budget: case.argument(3),
            size_of,
            min_retained: case.argument(4),
        };
        for (key, size) in case.argument::<Vec<(String, u64)>>(1) {
            touch_bounded(&mut map, key, size, &options);
        }
        let left: Vec<_> = map.iter().collect();
        case.assert_returns(&json!({ "left": left, "held": held_bytes(&map, size_of) }));
    });
}

#[test]
fn keeps_the_last_turns() {
    each_case("format-conversation-tail", |case| {
        let entries: Vec<TranscriptEntry> = case.argument(0);
        case.assert_returns(&format_conversation_tail(&entries, case.argument(1)));
    });
}

#[test]
fn shows_a_message_on_one_line() {
    assert_constant("message-preview-limit", &MESSAGE_PREVIEW_MAX_CHARS);
    each_case("last-assistant-preview", |case| {
        case.assert_returns(&last_assistant_preview(
            &case.argument::<Vec<TranscriptEntry>>(0),
        ));
    });
    each_case("assistant-message-previews", |case| {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Options {
            count: usize,
            max_chars: usize,
        }
        let Options { count, max_chars } = case.argument(1);
        let entries: Vec<TranscriptEntry> = case.argument(0);
        case.assert_returns(&assistant_message_previews(&entries, count, max_chars));
    });
}

#[test]
fn reads_a_session_start() {
    each_case("session-start-of-line", |case| {
        let parse = |context: &str| {
            (context != "none").then(|| SessionStartReport {
                agent_session_id: context.to_owned(),
                moves_conversation: true,
                in_background_session: false,
                transcript_path: None,
            })
        };
        case.assert_returns(&session_start_of_line(&case.argument::<String>(0), parse));
    });
}

#[test]
fn marks_what_was_left_out() {
    assert_constant("max-parse-source-bytes", &MAX_PARSE_SOURCE_BYTES);
    each_case("build-truncation-marker", |case| {
        let history = case
            .argument::<Option<History>>(3)
            .map(TruncatedHistory::from);
        let ts: Option<Number> = case.argument(2);
        case.assert_returns(&build_truncation_marker(
            case.argument(0),
            case.argument(1),
            ts,
            history.as_ref(),
        ));
    });
    each_case("prepend-truncation-marker", |case| {
        let history = case
            .argument::<Option<History>>(3)
            .map(TruncatedHistory::from);
        case.assert_returns(&prepend_truncation_marker(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            history.as_ref(),
        ));
    });
    each_case("cap-to-newest-entries", |case| {
        case.assert_returns(&cap_to_newest_entries(case.argument(0), case.argument(1)));
    });
}

proptest! {
    #[test]
    fn a_tail_is_never_longer_than_its_room(texts in prop::collection::vec("[a-z🚀 ]{0,40}", 0..6), room in 0_usize..120) {
        let entries: Vec<TranscriptEntry> = texts
            .iter()
            .map(|text| serde_json::from_value(json!({ "kind": "user", "uuid": "u", "ts": 1, "text": text })).unwrap())
            .collect();
        let tail = format_conversation_tail(&entries, room).unwrap_or_default();
        prop_assert!(tail.encode_utf16().count() <= room);
    }
}
