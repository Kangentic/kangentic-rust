use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_types::{ConversationExtent, TranscriptEntry, TranscriptHistoryPage};
use kangentic_ui_conversation::conversation::conversation_paging::*;
use kangentic_ui_conversation::conversation::entry::{Entry, EntryParts};
use kangentic_ui_stores_board::Shared;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{check, entries};

#[derive(Deserialize)]
struct Sample {
    position: f64,
    ts: f64,
}

/// `None` stands for infinity.
#[derive(Deserialize)]
struct Range {
    start: f64,
    end: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scene {
    tail: Vec<TranscriptEntry>,
    conversations: Vec<ConversationExtent>,
    blocks: Vec<TranscriptHistoryPage>,
    timelines: IndexMap<String, Vec<Sample>>,
    anchor_ts: Option<f64>,
    time_ranges: Option<Vec<Range>>,
    positions: Vec<f64>,
    moments: Vec<f64>,
}

/// A number as the recordings have it: an infinite one is its JavaScript text.
pub fn number(value: f64) -> Value {
    if value == f64::INFINITY {
        json!("Infinity")
    } else if value == f64::NEG_INFINITY {
        json!("-Infinity")
    } else {
        json!(value)
    }
}

fn hole(hole: Option<&ConversationHole>) -> Value {
    hole.map_or(Value::Null, |hole| {
        json!({
            "conversationId": hole.conversation_id,
            "startPosition": hole.start_position,
            "endPosition": hole.end_position,
            "startCursor": hole.start_cursor,
            "endCursor": hole.end_cursor,
            "tsBefore": number(hole.ts_before),
            "tsAfter": number(hole.ts_after),
            "tailStartPosition": hole.tail_start_position,
            "sourceToken": hole.source_token,
        })
    })
}

fn place_of(tail: &[Entry], blocks: &[Shared<HeldBlock>], entry: &Entry) -> String {
    if let Some(index) = tail.iter().position(|known| known == entry) {
        return format!("tail {index}");
    }
    let places = blocks.iter().enumerate();
    let mut found = places.filter_map(|(block, held)| {
        let index = held.entries.iter().position(|known| known == entry)?;
        Some(format!("block {block} {index}"))
    });
    found.next().unwrap_or("new".to_owned())
}

fn shared_blocks(blocks: Vec<TranscriptHistoryPage>) -> Vec<Shared<HeldBlock>> {
    blocks
        .into_iter()
        .map(|block| Shared::new(HeldBlock::from(block)))
        .collect()
}

#[test]
fn tells_whether_history_is_paged() {
    check("is-paging-mode", |case| {
        let conversations: Option<Vec<ConversationExtent>> = case.argument(0);
        case.assert_returns(&is_paging_mode(conversations.as_deref()));
    });
}

#[test]
fn builds_the_window_around_the_reader() {
    check("paging-window", |case| {
        let scene: Scene = case.argument(0);
        let tail: Vec<Entry> = scene.tail.into_iter().map(Shared::new).collect();
        let blocks = shared_blocks(scene.blocks);
        let timelines: Timelines = scene
            .timelines
            .into_iter()
            .map(|(id, samples)| {
                let samples = samples.into_iter().map(|sample| TimelineSample {
                    position: sample.position,
                    ts: sample.ts,
                });
                (id, samples.collect())
            })
            .collect();
        let time_ranges: Option<Vec<TimeRange>> = scene.time_ranges.map(|ranges| {
            let ranges = ranges.into_iter().map(|range| TimeRange {
                start: range.start,
                end: range.end.unwrap_or(f64::INFINITY),
            });
            ranges.collect()
        });
        let window = build_paging_window(&PagingInput {
            tail: &tail,
            conversations: &scene.conversations,
            blocks: &blocks,
            timelines: &timelines,
            anchor_ts: scene.anchor_ts.unwrap_or(f64::INFINITY),
            time_ranges: time_ranges.as_deref(),
        });
        let of_entries = |values: &HashMap<String, f64>| {
            let values = window.entries.iter().map(|entry| values.get(entry.uuid()));
            values
                .map(|value| value.map_or(Value::Null, |value| number(*value)))
                .collect::<Vec<_>>()
        };
        let targets = scene
            .positions
            .iter()
            .map(|position| window.target_at(*position));
        let targets = targets.map(|target| {
            target.map_or(
                Value::Null,
                |target| json!({ "conversationId": target.conversation_id, "position": target.position, "ts": number(target.ts) }),
            )
        });
        let around = |extent: &ConversationExtent| {
            let positions = scene.positions.iter();
            positions
                .map(|position| window.request_for_position(&extent.conversation_id, *position))
                .collect::<Vec<_>>()
        };
        case.assert_returns(&json!({
            "entries": window.entries.iter().map(|entry| place_of(&tail, &blocks, entry)).collect::<Vec<_>>(),
            "topHole": hole(window.top_hole.as_ref()),
            "bottomHole": hole(window.bottom_hole.as_ref()),
            "reachesTail": window.reaches_tail(),
            "anchorTs": number(window.anchor_ts),
            "logical": of_entries(&window.logical_by_uuid),
            "times": of_entries(&window.time_by_uuid),
            "logicalStart": window.logical_start,
            "logicalEnd": window.logical_end,
            "logicalTotal": window.logical_total(),
            "targets": targets.collect::<Vec<_>>(),
            "timesAt": scene.positions.iter().map(|position| window.time_at(*position)).collect::<Vec<_>>(),
            "top": window.request_for(WindowEdge::Top),
            "bottom": window.request_for(WindowEdge::Bottom),
            "forTimes": scene.moments.iter().map(|moment| window.request_for_time(*moment)).collect::<Vec<_>>(),
            "forPositions": scene.conversations.iter().map(around).collect::<Vec<_>>(),
        }));
    });
}

#[test]
fn takes_only_a_page_that_answers() {
    check("page-fits-request", |case| {
        let asked: Value = case.argument(0);
        let request = PageRequest {
            conversation_id: asked["conversationId"].as_str().unwrap().to_owned(),
            direction: serde_json::from_value(asked["direction"].clone()).unwrap(),
            cursor: None,
            position: None,
            until_position: 4000.0,
            source_token: None,
        };
        let page: TranscriptHistoryPage = case.argument(1);
        case.assert_returns(&page_fits_request(&request, &page.into()));
    });
}

#[test]
fn counts_what_is_held() {
    check("held-bytes", |case| {
        case.assert_returns(&held_bytes(&shared_blocks(case.argument(0))));
    });
}

#[test]
fn drops_the_page_furthest_from_the_reader() {
    check("insert-block", |case| {
        let page: TranscriptHistoryPage = case.argument(1);
        let usual = HeldLimits::default();
        let limits = HeldLimits {
            bytes: case.argument::<Option<f64>>(3).unwrap_or(usual.bytes),
            entries: case.argument::<Option<usize>>(4).unwrap_or(usual.entries),
        };
        let blocks = shared_blocks(case.argument(0));
        let held = insert_block(&blocks, Shared::new(page.into()), case.argument(2), limits);
        let spans = held.iter().map(|block| {
            json!([
                block.conversation_id,
                block.start_position,
                block.end_position
            ])
        });
        case.assert_returns(&spans.collect::<Vec<_>>());
    });
}

#[test]
fn keeps_what_a_new_tail_dropped() {
    check("retain-seam", |case| {
        let previous: Tail = Shared::new(entries(case, 0));
        let next: Option<Vec<TranscriptEntry>> = case.argument(1);
        let next = next.map_or_else(
            || previous.clone(),
            |next| Shared::new(next.into_iter().map(Shared::new).collect()),
        );
        let blocks: HeldBlocks = Shared::new(shared_blocks(case.argument(2)));
        let kept = retain_seam(&previous, &next, &blocks, case.argument(3));
        let shown = kept.iter().map(|block| {
            json!({
                "conversationId": block.conversation_id,
                "sourceToken": block.source_token,
                "startCursor": block.start_cursor,
                "endCursor": block.end_cursor,
                "startPosition": block.start_position,
                "endPosition": block.end_position,
                "reachedStart": block.reached_start,
                "entries": block.entries.iter().map(|entry| entry.uuid()).collect::<Vec<_>>(),
            })
        });
        case.assert_returns(
            &json!({ "same": kept == blocks, "blocks": shown.collect::<Vec<_>>() }),
        );
    });
}

#[test]
fn finds_the_turn_at_a_position() {
    check("entry-near-position", |case| {
        let entries = entries(case, 0);
        let found = entry_near_position(&entries, case.argument(1));
        case.assert_returns(&found.map(EntryParts::uuid));
    });
}
