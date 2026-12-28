use kangentic_shared_domain::conversation::*;
use kangentic_shared_types::{OrUnknown, StringEnum, TranscriptEntry};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::{assert_constant, each_case};

fn uuids<'a>(entries: impl IntoIterator<Item = &'a TranscriptEntry>) -> Vec<Value> {
    let as_json = |entry| serde_json::to_value(entry).unwrap();
    entries
        .into_iter()
        .map(|entry| as_json(entry)["uuid"].clone())
        .collect()
}

#[test]
fn has_the_same_limits() {
    assert_constant(
        "conversation-constants",
        &(
            CONVERSATION_EVENT_SCHEMA_VERSION,
            HISTORY_PAGE_BYTES,
            HISTORY_WINDOW_MAX_PAGES,
            HISTORY_WINDOW_MAX_BYTES,
            TRANSCRIPT_DATA_NOTE,
            TRANSCRIPT_CHAR_BUDGET,
            TRANSCRIPT_CHAR_BUDGET_MAX,
            TRANSCRIPT_TAIL_MAX,
        ),
    );
    each_case("truncation-notice-text", |case| {
        case.assert_returns(&truncation_notice_text(case.argument(0), case.argument(1)));
    });
}

#[test]
fn finds_edits_and_plans() {
    each_case("tool-inputs", |case| {
        let input: Value = case.argument(0);
        case.assert_returns(&(parse_file_edit_tool(&input), parse_plan_tool(&input)));
    });
    each_case("line-diffs", |case| {
        let (old_text, new_text) = (case.argument::<String>(0), case.argument::<String>(1));
        let hunks = [
            FileEditHunk {
                old_text: old_text.clone(),
                new_text: new_text.clone(),
            },
            FileEditHunk {
                old_text: new_text.clone(),
                new_text: "x".to_owned(),
            },
        ];
        case.assert_returns(&(compute_line_diff(&old_text, &new_text), diff_stats(&hunks)));
    });
}

#[test]
fn lists_a_conversations_events() {
    each_case("normalize-transcript", |case| {
        case.assert_returns(&normalize_transcript(
            &case.argument::<Vec<TranscriptEntry>>(0),
        ));
    });
}

#[test]
fn says_who_approved_a_plan() {
    each_case("plan-approvals", |case| {
        let label = plan_approval_message(&case.argument::<OrUnknown<_>>(0)).english();
        case.assert_returns(&(&label, &label));
    });
}

#[test]
fn writes_a_transcript() {
    each_case("results-by-use-id", |case| {
        let entries: Vec<TranscriptEntry> = case.argument(0);
        case.assert_returns(&build_results_by_use_id(&entries));
    });
    each_case("transcript-to-markdown", |case| {
        case.assert_returns(&transcript_to_markdown(
            &case.argument::<Vec<TranscriptEntry>>(0),
        ));
    });
}

#[test]
fn shows_part_of_a_transcript() {
    each_case("filter-transcript-view", |case| {
        let entries: Vec<TranscriptEntry> = case.argument(0);
        let view = TranscriptView::from_text(&case.argument::<String>(1)).unwrap();
        case.assert_returns(&filter_transcript_view(&entries, view));
    });
    each_case("search-transcript", |case| {
        let entries: Vec<TranscriptEntry> = case.argument(0);
        let found = search_transcript(&entries, &case.argument::<String>(1));
        case.assert_returns(&uuids(found));
    });
    each_case("slice-transcript", |case| {
        let entries: Vec<TranscriptEntry> = case.argument(0);
        let around =
            slice_transcript_around_uuid(&entries, &case.argument::<String>(1), case.argument(2));
        case.assert_returns(&uuids(around));
    });
}

#[test]
fn cuts_a_transcript_to_a_length() {
    each_case("render-transcript-budgeted", |case| {
        let budget: Option<usize> = case.argument(2);
        case.assert_returns(&render_transcript_budgeted(
            &case.argument::<Vec<TranscriptEntry>>(0),
            case.argument(1),
            budget.unwrap_or(TRANSCRIPT_CHAR_BUDGET),
        ));
    });
}

/// The original leaves half an emoji at the cut, which no Rust text can hold.
#[test]
fn a_cut_leaves_no_half_emoji() {
    let text = "🚀".repeat(20);
    let entry =
        serde_json::from_value(json!({ "kind": "user", "uuid": "u", "ts": 1, "text": text }));
    let entries: [TranscriptEntry; 1] = [entry.unwrap()];
    let markdown = render_transcript_budgeted(&entries, None, 6).markdown;
    assert!(markdown.ends_with("\n\n🚀🚀\n"), "{markdown}");
    // The original's half stands before the space, so it is not at the start and stays.
    let entry =
        serde_json::from_value(json!({ "kind": "user", "uuid": "u", "ts": 1, "text": "x🚀 abc" }));
    let entries: [TranscriptEntry; 1] = [entry.unwrap()];
    let markdown = render_transcript_budgeted(&entries, None, 6).markdown;
    assert!(markdown.ends_with("\n\n abc\n"), "{markdown}");
}

/// A later version's entry must not stop this one.
#[test]
fn passes_over_an_entry_it_does_not_know() {
    let entries: Vec<TranscriptEntry> = serde_json::from_value(json!([
        { "kind": "later", "uuid": "x" },
        { "kind": "assistant", "uuid": "a", "ts": 1, "blocks": [{ "type": "later" }, { "type": "text", "text": "Hi" }] },
    ]))
    .unwrap();
    assert_eq!(transcript_to_markdown(&entries), "## Assistant\n\nHi\n");
    assert_eq!(normalize_transcript(&entries).len(), 1);
    assert_eq!(search_transcript(&entries, "hi").len(), 1);
    assert_eq!(slice_transcript_around_uuid(&entries, "x", 0).len(), 1);
}

proptest! {
    /// Each side of a diff is the text it was made from.
    #[test]
    fn a_diff_holds_both_texts(old_text in "([a-c]\n?){0,12}", new_text in "([a-c]\n?){0,12}") {
        let diff = compute_line_diff(&old_text, &new_text);
        let side = |other| {
            let lines: Vec<&str> = diff.iter().filter(|line| line.kind != other).map(|line| line.text).collect();
            lines.join("\n")
        };
        prop_assert_eq!(side(DiffLineType::Add), old_text.as_str());
        prop_assert_eq!(side(DiffLineType::Remove), new_text.as_str());
    }
}
