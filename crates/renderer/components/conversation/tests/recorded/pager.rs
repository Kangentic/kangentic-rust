//! The history as it is read, step by step.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    TaskReportRouteColumn, TranscriptGetRequest, TranscriptGetResponse, TranscriptLocateRequest,
    TranscriptLocateResponse, TranscriptPageRequest, TranscriptPageResponse,
    TranscriptTimelineRequest, TranscriptTimelineResponse, TranscriptsGetResult,
};
use kangentic_ui_conversation::conversation::conversation_paging::{TimeRange, WindowEdge};
use kangentic_ui_conversation::conversation::conversation_scrollbar::FarSeekOutcome;
use kangentic_ui_conversation::conversation::conversation_view::InitialPosition;
use kangentic_ui_conversation::conversation::entry::EntryParts;
use kangentic_ui_conversation::conversation::use_conversation_paging::{
    ConversationPaging, ConversationPagingOptions, EdgeStatus, Pager, Transcript,
};
use kangentic_ui_conversation::conversation::window::ConversationWindow;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_utils_board::page::Spawn;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::check;
use super::paging::number;
use super::play::{FakeWindow, play, read};

fn arguments(input: &impl Serialize) -> [Value; 1] {
    [serde_json::to_value(input).unwrap()]
}

impl ConversationWindow for FakeWindow {
    fn transcript(&self, input: TranscriptGetRequest) -> Answer<TranscriptsGetResult> {
        self.call("transcripts.get", &arguments(&input))
    }

    fn transcript_page(&self, input: TranscriptPageRequest) -> Answer<TranscriptPageResponse> {
        self.call("transcripts.page", &arguments(&input))
    }

    fn locate_turn(&self, input: TranscriptLocateRequest) -> Answer<TranscriptLocateResponse> {
        self.call("transcripts.locate", &arguments(&input))
    }

    fn timeline(&self, input: TranscriptTimelineRequest) -> Answer<TranscriptTimelineResponse> {
        self.call("transcripts.timeline", &arguments(&input))
    }

    fn task_route(
        &self,
        project_id: String,
        task_id: String,
    ) -> Answer<Vec<TaskReportRouteColumn>> {
        self.call(
            "sessions.getTaskRoute",
            &[json!(project_id), json!(task_id)],
        )
    }

    fn copy_text(&self, text: String) -> LocalBoxFuture<'static, bool> {
        let written: Answer<Value> = self.call("clipboard.writeText", &[json!(text)]);
        written.map(|written| written.is_ok()).boxed_local()
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        let line = [json!(area), json!(operation), json!(error.message)];
        // It waits for no answer.
        let _reported: Answer<Value> = self.call("report.failure", &line);
    }

    fn local_time(&self) -> LocalTime {
        HooksWindow::local_time(self)
    }
}

/// A line of what shows, without what there is none of.
pub fn tidy(line: Value) -> Value {
    let Value::Object(members) = line else {
        return line;
    };
    let shown: Map<String, Value> = members
        .into_iter()
        .filter(|(_, member)| !member.is_null())
        .collect();
    shown.into()
}

pub fn status(edge: Option<EdgeStatus>) -> Option<&'static str> {
    edge.map(|edge| match edge {
        EdgeStatus::Loading => "loading",
        EdgeStatus::Error => "error",
    })
}

pub fn position(position: &InitialPosition) -> Value {
    match position {
        InitialPosition::Bottom => json!({ "kind": "bottom" }),
        InitialPosition::Top => json!({ "kind": "top" }),
        InitialPosition::Uuid(uuid) => json!({ "kind": "uuid", "uuid": uuid }),
    }
}

pub fn edge(name: &Value) -> WindowEdge {
    if name == "top" {
        WindowEdge::Top
    } else {
        WindowEdge::Bottom
    }
}

fn show(paging: &ConversationPaging) -> Value {
    tidy(json!({
        "enabled": paging.enabled,
        "topEdge": status(paging.top_edge),
        "bottomEdge": status(paging.bottom_edge),
        "generation": paging.generation,
        "opening": paging.opening.as_ref().map(position),
        "jumping": paging.jumping,
        "jumpLabelTs": paging.jump_label_ts,
        "historyUnloaded": paging.history_unloaded,
        "turnTarget": paging.turn_target,
        "copyNotice": paging.copy_notice,
        "first": paging.entries.first().map(|entry| entry.uuid()),
        "last": paging.entries.last().map(|entry| entry.uuid()),
        "count": paging.entries.len(),
        "anchorTs": paging.window.as_ref().map(|window| number(window.anchor_ts)),
        "total": paging.window.as_ref().map(|window| window.logical_total()),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Shows {
    response: Option<String>,
    project_id: Option<String>,
    session_id: String,
    reset_key: String,
    time_ranges: Option<String>,
    opening_ts: Option<f64>,
    visit_ts: Option<f64>,
    turn_uuid: Option<String>,
}

impl Default for Shows {
    fn default() -> Self {
        Self {
            response: None,
            project_id: Some("p1".to_owned()),
            session_id: "s1".to_owned(),
            reset_key: "all".to_owned(),
            time_ranges: None,
            opening_ts: None,
            visit_ts: None,
            turn_uuid: None,
        }
    }
}

#[derive(Deserialize)]
struct Range {
    start: f64,
    end: f64,
}

/// The component around the pager.
struct Host {
    pager: Rc<Pager>,
    options: RefCell<ConversationPagingOptions>,
    shown: RefCell<Option<ConversationPaging>>,
}

impl Host {
    fn draw(&self) {
        let paging = self.pager.draw(self.options.borrow().clone());
        self.shown.replace(Some(paging));
        self.pager.after_draw();
    }
}

#[test]
fn reads_the_history_as_the_reader_comes_near() {
    check("pager", |case| {
        let transcripts: HashMap<String, TranscriptGetResponse> = case.argument(0);
        let transcripts: HashMap<String, Shared<Transcript>> = transcripts
            .into_iter()
            .map(|(name, response)| (name, Shared::new(response.into())))
            .collect();
        let ranges: HashMap<String, Vec<Range>> = case.argument(1);
        let ranges: HashMap<String, Shared<Vec<TimeRange>>> = ranges
            .into_iter()
            .map(|(name, ranges)| {
                let ranges = ranges.iter().map(|range| TimeRange {
                    start: range.start,
                    end: range.end,
                });
                (name, Shared::new(ranges.collect()))
            })
            .collect();
        let steps: Vec<Vec<Value>> = case.argument(2);
        let window = Rc::new(FakeWindow::default());
        let host: Rc<RefCell<Option<Rc<Host>>>> = Rc::default();
        let lines = play(&window, &steps, |name, values| {
            if name == "show" {
                let shows: Shows = read(&values[0]);
                let options = ConversationPagingOptions {
                    response: shows.response.map(|name| transcripts[&name].clone()),
                    project_id: shows.project_id,
                    session_id: shows.session_id,
                    request_key: "window".to_owned(),
                    reset_key: shows.reset_key,
                    time_ranges: shows.time_ranges.map(|name| ranges[&name].clone()),
                    opening_ts: shows.opening_ts,
                    visit_ts: shows.visit_ts,
                    turn_uuid: shows.turn_uuid,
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
                        pager: Pager::new(window.clone(), redraw, &options),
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
            let pager = &known.pager;
            match name {
                "near" => pager.near_edge(edge(&values[0])),
                "retry" => pager.retry(edge(&values[0])),
                "reader" => pager.reader_moved(values[0].as_str()),
                "start" => pager.jump_to_start(),
                "latest" => pager.jump_to_latest(),
                "seek" => {
                    let (logical, notes) = (values[0].clone(), Rc::clone(&window));
                    let sought = pager.seek_logical(logical.as_f64());
                    window.spawn(Box::pin(async move {
                        let outcome = match sought.await {
                            FarSeekOutcome::Landed => "landed",
                            FarSeekOutcome::Failed => "failed",
                            FarSeekOutcome::Dropped => "dropped",
                        };
                        notes.note(json!(["sought", logical, outcome]));
                    }));
                }
                "look" => window.note(json!([show(known.shown.borrow().as_ref().unwrap())])),
                _ => panic!("no step {name}"),
            }
        });
        // The host holds the pager, which holds what draws the host.
        host.replace(None);
        case.assert_returns(&lines);
    });
}
