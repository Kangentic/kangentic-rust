//! A conversation as its window holds it, step by step.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_types::{
    ConversationTabRequest, TaskReportRouteColumn, TranscriptDeltaResponse, TranscriptGetResponse,
};
use kangentic_ui_conversation::conversation::entry::EntryParts;
use kangentic_ui_conversation::conversation::use_conversation_paging::Transcript;
use kangentic_ui_conversation::conversation::use_conversation_state::{
    Conversation, ConversationState, ConversationStateOptions, response_after_delta,
    route_signature, transcript_signature,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;
use crate::pager::{edge, position, status, tidy};
use crate::play::{FakeWindow, play, read};

fn show(state: &ConversationState) -> Value {
    let uuids = state.visible_entries.iter().map(|entry| entry.uuid());
    let pages = state.view_paging.as_ref().map(|paging| {
        json!({
            "top": status(paging.top_edge),
            "bottom": status(paging.bottom_edge),
            "reachesTail": paging.window.reaches_tail(),
            "start": paging.window.logical_start,
            "end": paging.window.logical_end,
            "total": paging.window.logical_total(),
        })
    });
    let route = state.route.iter().map(|column| &column.name);
    let dividers = state.slice.as_ref().map(|slice| {
        let dividers = slice.divider_columns.keys();
        dividers.collect::<Vec<_>>()
    });
    tidy(json!({
        "revision": state.response.as_ref().map(|response| response.about.revision),
        "ready": state.ready,
        "taskId": state.task_id,
        "route": route.collect::<Vec<_>>(),
        "showTabs": state.show_tabs,
        "activeTab": state.active_tab,
        "column": state.column_on_screen.as_ref().map(|column| &column.name),
        "isolated": state.isolated_swimlane_ids.iter().collect::<Vec<_>>(),
        "entries": uuids.collect::<Vec<_>>(),
        "dividers": dividers,
        "scroll": state.view_scroll_target,
        "opens": position(&state.view_initial_position),
        "search": state.search_placeholder,
        "copied": state.copied,
        "generation": state.paging.generation,
        "jumping": state.paging.jumping,
        "pages": pages,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Shows {
    project_id: Option<String>,
    session: String,
    tab: Option<String>,
    scroll: Option<String>,
    anchor: Option<String>,
    live: Option<Vec<String>>,
}

impl Default for Shows {
    fn default() -> Self {
        Self {
            project_id: Some("p1".to_owned()),
            session: "s1".to_owned(),
            tab: None,
            scroll: None,
            anchor: None,
            live: None,
        }
    }
}

/// The component that holds the conversation.
struct Host {
    conversation: Rc<Conversation>,
    options: RefCell<ConversationStateOptions>,
    shown: RefCell<Option<ConversationState>>,
}

impl Host {
    fn draw(&self) {
        let state = self.conversation.draw(self.options.borrow().clone());
        self.shown.replace(Some(state));
        self.conversation.after_draw();
    }
}

fn shared<T>(values: HashMap<String, T>) -> HashMap<String, Shared<T>> {
    let values = values.into_iter();
    values
        .map(|(name, value)| (name, Shared::new(value)))
        .collect()
}

#[test]
fn holds_a_conversation_as_the_original_did() {
    check("conversation", |case| {
        let requests = shared(case.argument::<HashMap<String, ConversationTabRequest>>(0));
        let anchors = shared(case.argument::<HashMap<String, PendingTuiAnchor>>(1));
        let steps: Vec<Vec<Value>> = case.argument(2);
        let window = Rc::new(FakeWindow::default());
        let host: Rc<RefCell<Option<Rc<Host>>>> = Rc::default();
        let notes = |line: &'static str| -> Rc<dyn Fn()> {
            let window = Rc::clone(&window);
            Rc::new(move || window.note(json!([line])))
        };
        let lines = play(&window, &steps, |name, values| {
            if name == "show" {
                let shows: Shows = read(&values[0]);
                let options = ConversationStateOptions {
                    project_id: shows.project_id,
                    anchor_session_id: shows.session,
                    request_key: "window".to_owned(),
                    tab_request: shows.tab.map(|name| requests[&name].clone()),
                    scroll_target: shows.scroll,
                    on_scroll_consumed: Some(notes("scroll consumed")),
                    tui_anchor: shows.anchor.map(|name| anchors[&name].clone()),
                    on_tui_anchor_consumed: Some(notes("anchor consumed")),
                    is_task_live: shows.live.map(|live| -> Rc<dyn Fn(&str) -> bool> {
                        Rc::new(move |task_id| live.iter().any(|known| known == task_id))
                    }),
                };
                let known = host.borrow().clone();
                let known = known.unwrap_or_else(|| {
                    let again = Rc::clone(&host);
                    let redraw = window.redraws(move || {
                        let host = again.borrow().clone();
                        if let Some(host) = host {
                            host.draw();
                        }
                    });
                    Rc::new(Host {
                        conversation: Conversation::new(window.clone(), redraw),
                        options: RefCell::default(),
                        shown: RefCell::default(),
                    })
                });
                known.options.replace(options);
                host.replace(Some(Rc::clone(&known)));
                known.draw();
                return;
            }
            if name == "close" {
                host.replace(None);
                return;
            }
            let known = host.borrow().clone().unwrap();
            let state = known.shown.borrow().clone().unwrap();
            match name {
                "select" => state.select_tab(values[0].as_str().unwrap()),
                "consume" => state.consume_scroll(),
                "copy" => state.copy_markdown(),
                "near" => state.paging.pager.near_edge(edge(&values[0])),
                "start" => state.paging.pager.jump_to_start(),
                "look" => window.note(json!([show(&state)])),
                _ => panic!("no step {name}"),
            }
        });
        host.replace(None);
        case.assert_returns(&lines);
    });
}

/// When a conversation that is still going asks again, if each answer takes `took` ms. The first one is there at once.
fn live_reads(took: u32, total: u32) -> Vec<u32> {
    let window = Rc::new(FakeWindow::default());
    let conversation = Conversation::new(window.clone(), Rc::new(|| {}));
    let options = ConversationStateOptions {
        anchor_session_id: "s1".to_owned(),
        ..ConversationStateOptions::default()
    };
    let draw = || {
        conversation.draw(options.clone());
        conversation.after_draw();
    };
    draw();
    let whole = json!({
        "sessionId": "s1", "taskId": null, "taskTitle": "One", "agentName": "claude", "startedAt": "",
        "sessionStatus": "running", "source": "live", "sourcePath": null, "entries": [], "degraded": false,
        "sessions": [], "revision": 1,
    });
    play(
        &window,
        &[vec![json!("answer"), json!("transcripts.get"), whole]],
        |_, _| {},
    );
    draw();
    window.take_lines();
    let (mut reads, mut answers_at) = (Vec::new(), None);
    for now in 1..=total {
        let mut steps = vec![vec![json!("wait"), json!(1)]];
        if answers_at == Some(now) {
            let same = json!({ "unchanged": true, "revision": 1 });
            steps.push(vec![json!("answer"), json!("transcripts.get"), same]);
        }
        let lines = play(&window, &steps, |_, _| {});
        if lines
            .concat()
            .iter()
            .any(|line| line[1] == "transcripts.get")
        {
            reads.push(now);
            answers_at = Some(now + took);
        }
    }
    reads
}

#[test]
fn reads_a_live_conversation_twice_a_second_and_a_slow_one_less_often() {
    assert_eq!(live_reads(10, 2100), [500, 1010, 1520, 2030]);
    // Ten times as long as the answer took, as from a host.
    assert_eq!(live_reads(100, 3000), [500, 1600, 2700]);
    // Never less often than in 0.74.0, as long as it answers in time.
    assert_eq!(live_reads(400, 6000), [500, 3000, 5500]);
    assert_eq!(live_reads(2400, 7000), [500, 3400, 6300]);
}

#[test]
fn knows_the_same_route_again() {
    check("route-signature", |case| {
        let route: Vec<TaskReportRouteColumn> = case.argument(0);
        case.assert_returns(&route_signature(&route));
    });
}

#[test]
fn knows_the_same_conversation_again() {
    check("transcript-signature", |case| {
        let response: Option<TranscriptGetResponse> = case.argument(0);
        let transcript = response.map(Transcript::from);
        case.assert_returns(&transcript_signature(transcript.as_ref()));
    });
}

#[test]
fn takes_a_change_of_what_it_holds() {
    check("response-after-delta", |case| {
        let held: Option<TranscriptGetResponse> = case.argument(0);
        let held = held.map(Transcript::from);
        let delta: TranscriptDeltaResponse = case.argument(1);
        let next = response_after_delta(held.as_ref(), delta).map(|next| {
            let places = next.entries.iter().map(|entry| {
                let held = held.as_ref().map(|held| &held.entries);
                let place = held.and_then(|held| held.iter().position(|known| known == entry));
                place.map_or(json!(-1), |place| json!(place))
            });
            let mut line = serde_json::to_value(&next.about).unwrap();
            line.as_object_mut().unwrap().shift_remove("entries");
            line["places"] = places.collect();
            line["uuids"] = next.entries.iter().map(|entry| entry.uuid()).collect();
            line
        });
        case.assert_returns(&next);
    });
}
