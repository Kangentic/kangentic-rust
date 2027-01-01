//! What the parts of a conversation draw first. `fixtures/record/conversation-markup.ts` has the cases.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_shared_types::{
    TaskReportColumn, TaskReportRouteColumn, TranscriptEntry, TranscriptGetResponse,
    TranscriptSource, TranscriptUnavailableReason,
};
use kangentic_ui_conversation::conversation::conversation_body::ConversationBody;
use kangentic_ui_conversation::conversation::conversation_paging::{
    PagingInput, PagingWindow, Timelines, WindowEdge, build_paging_window,
};
use kangentic_ui_conversation::conversation::conversation_search_bar::{
    build_snippet, find_matches,
};
use kangentic_ui_conversation::conversation::conversation_skeleton::{
    ConversationSkeleton, skeleton_row_heights,
};
use kangentic_ui_conversation::conversation::conversation_view::rows::{
    ConversationRow, basename, summarize_input,
};
use kangentic_ui_conversation::conversation::conversation_view::{
    ConversationView, ConversationViewPaging, EdgeRow, InitialPosition, copied_text, row_of_turn,
};
use kangentic_ui_conversation::conversation::display_rows::{DisplayRows, reconcile_display_rows};
use kangentic_ui_conversation::conversation::entry::Entry;
use kangentic_ui_conversation::conversation::use_conversation_paging::{EdgeStatus, Transcript};
use kangentic_ui_conversation::conversation::use_conversation_state::{
    Conversation, ConversationState, ConversationStateOptions,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_stores_board::{Shared, Store};
use serde::Deserialize;
use serde_json::{Value, json};

use super::pieces::pieces;
use super::play::FakeWindow;
use super::{check, entries};

/// What a test draws, with what the parts read from around them.
#[component]
fn Page(draw: Callback<(), Element>) -> Element {
    use_context_provider(|| Shortcuts {
        config: Store::default(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    draw.call(())
}

/// The recordings were made in UTC, and the port draws the time of this computer. One in UTC is a mistake elsewhere.
/// They were also made in 2026, so they write a time of that year without it, and the port only does that in 2026.
fn in_utc(piece: String) -> String {
    let here = LocalTime::now();
    let start = 1_792_518_660_000.0;
    let utc = LocalTime {
        now: start,
        zone: TimeZone::UTC,
        ..here.clone()
    };
    for ts in [start, start + 60_000.0] {
        if piece == here.format_time(ts) {
            return utc.format_time(ts);
        }
        if piece == here.format_month_day_time(ts) {
            return utc.format_month_day_time(ts);
        }
        assert_ne!(piece, utc.format_time(ts), "drawn in UTC");
        assert_ne!(piece, utc.format_month_day_time(ts), "drawn in UTC");
    }
    piece
}

/// The markup of a first drawing.
fn drawn(draw: impl Fn() -> Element + 'static) -> Vec<String> {
    #[expect(non_snake_case, reason = "a component")]
    fn Root(draw: Rc<dyn Fn() -> Element>) -> Element {
        let draw = use_callback(move |()| draw());
        rsx! {
            Page { draw }
        }
    }
    let draw: Rc<dyn Fn() -> Element> = Rc::new(draw);
    let mut page = VirtualDom::new_with_props(Root, draw);
    page.rebuild_in_place();
    let html = dioxus_ssr::render(&page);
    pieces(&html).into_iter().map(in_utc).collect()
}

fn rows_of(entries: Vec<Entry>) -> DisplayRows {
    reconcile_display_rows(&DisplayRows::default(), &Shared::new(entries))
}

#[test]
fn draws_a_turn_as_the_original() {
    check("conversation-row", |case| {
        let row = rows_of(entries(case, 0))[0].clone();
        let open: HashSet<String> = case.argument(1);
        let agent_name: String = case.argument(2);
        let divider_column: Option<TaskReportColumn> = case.argument(3);
        let divider_isolated: Option<bool> = case.argument(4);
        case.assert_returns(&drawn(move || {
            let open = open.clone();
            let expanded_keys = use_signal(|| open);
            rsx! {
                ConversationRow {
                    row: row.clone(),
                    agent_name: agent_name.clone(),
                    expanded_keys,
                    ontoggleexpanded: |_| {},
                    divider_column: divider_column.clone(),
                    divider_isolated: divider_isolated.unwrap_or(false),
                }
            }
        }));
    });
}

fn status(name: Option<&str>) -> Option<EdgeStatus> {
    name.map(|name| {
        if name == "error" {
            EdgeStatus::Error
        } else {
            assert_eq!(name, "loading");
            EdgeStatus::Loading
        }
    })
}

#[test]
fn draws_the_edges_as_the_original() {
    check("conversation-edge", |case| {
        let edge = if case.argument::<String>(0) == "top" {
            WindowEdge::Top
        } else {
            WindowEdge::Bottom
        };
        let status = status(Some(&case.argument::<String>(1))).unwrap();
        let (top, jumps): (f64, bool) = (case.argument(2), case.argument(3));
        case.assert_returns(&drawn(move || {
            let jump = use_callback(|()| {});
            rsx! {
                EdgeRow {
                    edge,
                    status,
                    top,
                    onretry: |_| {},
                    onjumptostart: jumps.then_some(jump),
                }
            }
        }));
    });
}

fn state() -> ConversationState {
    let conversation = Conversation::new(Rc::new(FakeWindow::default()), Rc::new(|| {}));
    conversation.draw(ConversationStateOptions::default())
}

fn empty_window() -> PagingWindow {
    build_paging_window(&PagingInput {
        tail: &[],
        conversations: &[],
        blocks: &[],
        timelines: &Timelines::default(),
        anchor_ts: 0.0,
        time_ranges: None,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    entries: Vec<TranscriptEntry>,
    #[serde(default)]
    degraded: bool,
    source: Option<TranscriptSource>,
    unavailable_reason: Option<TranscriptUnavailableReason>,
    archived_agent_name: Option<String>,
    search_placeholder: Option<String>,
    edges: Option<[Option<String>; 2]>,
}

#[test]
fn draws_the_view_as_the_original() {
    check("conversation-view", |case| {
        let view: View = case.argument(0);
        let entries: Shared<Vec<Entry>> =
            Shared::new(view.entries.iter().cloned().map(Shared::new).collect());
        let paging = view.edges.map(|[top, bottom]| ConversationViewPaging {
            top_edge: status(top.as_deref()),
            bottom_edge: status(bottom.as_deref()),
            window: Shared::new(empty_window()),
            pager: state().paging.pager,
        });
        case.assert_returns(&drawn(move || {
            rsx! {
                ConversationView {
                    entries: entries.clone(),
                    degraded: view.degraded,
                    source: view.source.unwrap_or(TranscriptSource::Live),
                    unavailable_reason: view.unavailable_reason,
                    archived_agent_name: view.archived_agent_name.clone(),
                    scroll_to_turn_uuid: None,
                    onconsumedscroll: |()| {},
                    auto_follow_new_messages: true,
                    initial_position: InitialPosition::Bottom,
                    is_focused: true,
                    search_placeholder: view.search_placeholder.clone(),
                    paging: paging.clone(),
                }
            }
        }));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BodyState {
    has_response: bool,
    ready: bool,
    route: Vec<TaskReportRouteColumn>,
    show_tabs: bool,
    active_tab: String,
    on_screen: Option<usize>,
    #[serde(default)]
    isolated: Vec<String>,
    #[serde(default)]
    jumping: bool,
    jump_label_ts: Option<f64>,
    archived_agent_name: Option<String>,
    #[serde(default)]
    degraded: bool,
    source: Option<TranscriptSource>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    state: BodyState,
    entries: Vec<TranscriptEntry>,
    tab_id_prefix: Option<String>,
}

#[test]
fn draws_the_body_as_the_original() {
    check("conversation-body", |case| {
        let body: Body = case.argument(0);
        let given = body.state;
        let mut state = state();
        state.response = given.has_response.then(|| {
            let about = json!({
                "sessionId": "s", "taskId": null, "taskTitle": "", "agentName": "Claude", "startedAt": "",
                "sessionStatus": null, "source": given.source.unwrap_or(TranscriptSource::Live), "sourcePath": null, "entries": [], "degraded": given.degraded,
                "sessions": [], "revision": 1, "archivedAgentName": given.archived_agent_name,
            });
            let about: TranscriptGetResponse = serde_json::from_value(about).unwrap();
            Shared::new(Transcript::from(about))
        });
        state.ready = given.ready;
        state.show_tabs = given.show_tabs;
        state.active_tab = given.active_tab;
        state.column_on_screen = given.on_screen.map(|index| given.route[index].clone());
        state.route = Shared::new(given.route);
        state.isolated_swimlane_ids = Shared::new(given.isolated.into_iter().collect());
        state.paging.jumping = given.jumping;
        state.paging.jump_label_ts = given.jump_label_ts;
        state.visible_entries = Shared::new(body.entries.into_iter().map(Shared::new).collect());
        state.view_initial_position = InitialPosition::Bottom;
        state.search_placeholder = Some("Search Executing".to_owned());
        case.assert_returns(&drawn(move || {
            rsx! {
                ConversationBody {
                    state: state.clone(),
                    is_focused: true,
                    auto_follow_new_messages: true,
                    tab_id_prefix: body.tab_id_prefix.clone().unwrap_or_else(|| "conversation-route".to_owned()),
                }
            }
        }));
    });
}

#[test]
fn draws_what_stands_in_for_turns() {
    check("skeleton-heights", |case| {
        case.assert_returns(&skeleton_row_heights(case.argument(0)));
    });
    check("skeleton", |case| {
        let label_ts: Option<f64> = case.argument(0);
        let class: Option<String> = case.argument(1);
        case.assert_returns(&drawn(move || {
            rsx! {
                ConversationSkeleton { label_ts, class: class.clone().unwrap_or_default() }
            }
        }));
    });
}

#[test]
fn cuts_texts_where_the_original_does() {
    check("search-snippet", |case| {
        let text: String = case.argument(0);
        case.assert_returns(&build_snippet(&text, case.argument(1), case.argument(2)));
    });
    check("search-matches", |case| {
        let query: String = case.argument(1);
        let found = find_matches(&rows_of(entries(case, 0)), &query);
        let lines = found.iter().enumerate().map(|(place, found)| {
            let shown = &found.snippet;
            json!([
                format!("{}-{place}", found.uuid),
                shown.snippet,
                shown.snippet_match_start,
                shown.snippet_match_end
            ])
        });
        case.assert_returns(&lines.collect::<Vec<_>>());
    });
    check("file-name", |case| {
        case.assert_returns(&basename(case.argument::<Option<String>>(0).as_deref()));
    });
    check("input-summary", |case| {
        case.assert_returns(&summarize_input(&case.argument::<Value>(0)));
    });
}

/// The case of `tests/ui/conversation-viewer.spec.ts` that copies, and the edges of the original's pattern.
#[test]
fn copies_turns_without_the_gaps_between_them() {
    for (marked, copied) in [
        ("one\n\n\n\ntwo\n\nthree\nfour", "one\n\ntwo\n\nthree\nfour"),
        ("\n\n\n  one\n\n\n", "one"),
        ("a\n \n\n\nb", "a\n \n\nb"),
        ("\n", ""),
    ] {
        assert_eq!(copied_text(marked), copied);
    }
}

/// The cases of `tests/ui/conversation-search.spec.ts` that open a turn a search found.
#[test]
fn finds_the_row_of_a_turn() {
    let entries: Vec<TranscriptEntry> = serde_json::from_value(json!([
        {"kind": "user", "uuid": "u1", "ts": 1, "text": "/model opus"},
        {"kind": "user", "uuid": "u2", "ts": 1, "text": "/commit"},
        {"kind": "user", "uuid": "u3", "ts": 1, "text": "hello"},
        {"kind": "assistant", "uuid": "a1", "ts": 2, "blocks": [
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {}},
        ]},
        {"kind": "tool_result", "uuid": "r1", "ts": 3, "toolUseId": "t1", "content": "a file"},
        {"kind": "user", "uuid": "u4", "ts": 4, "text": "/one"},
        {"kind": "user", "uuid": "u5", "ts": 4, "text": "/two"},
        {"kind": "user", "uuid": "u6", "ts": 4, "text": "/three"},
        {"kind": "user", "uuid": "u7", "ts": 4, "text": "/four"},
        {"kind": "user", "uuid": "u8", "ts": 4, "text": "/five"},
        {"kind": "assistant", "uuid": "a2", "ts": 5, "blocks": [
            {"type": "tool_use", "id": "", "name": "Bash", "input": {}},
        ]},
        {"kind": "tool_result", "uuid": "r2", "ts": 6, "toolUseId": "", "content": "no id"},
        {"kind": "user", "uuid": "u9", "ts": 7, "text": "/last"},
    ]))
    .unwrap();
    let entries: Shared<Vec<Entry>> = Shared::new(entries.into_iter().map(Shared::new).collect());
    let rows = rows_of(entries.to_vec());
    let row_of = |uuid: &str| row_of_turn(&rows, &entries, uuid);
    assert_eq!(row_of("u1"), Some((2, None)));
    assert_eq!(row_of("u3"), Some((2, None)));
    assert_eq!(row_of("r1"), Some((3, Some("t1".to_owned()))));
    // It passes over four commands and no more, and stays on the last row.
    assert_eq!(row_of("u4"), Some((8, None)));
    assert_eq!(row_of("u5"), Some((9, None)));
    // A result that names no call is a row of its own, or none.
    assert_eq!(rows[row_of("u9").unwrap().0].uuid, "u9");
    assert_eq!(row_of("gone"), None);
}
