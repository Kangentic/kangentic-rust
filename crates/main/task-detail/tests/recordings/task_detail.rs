use std::sync::Arc;

use kangentic_agent_common::clock::Clock;
use kangentic_shared_types::{Number, TaskDetailHost, TaskDetailOwner};
use kangentic_task_detail::{DetailOwnerRegistry, OwnedDetail, is_task_left_open_in_background};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::load;

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Step {
    Open {
        window: Number,
        host: TaskDetailHost,
        project: String,
        task: String,
    },
    Sync {
        window: Number,
        host: TaskDetailHost,
        details: Vec<String>,
    },
    Release {
        window: Number,
    },
}

fn owner(web_contents_id: Number, host: TaskDetailHost) -> TaskDetailOwner {
    TaskDetailOwner {
        web_contents_id,
        host,
    }
}

#[test]
fn tracks_which_window_has_a_detail() {
    for case in load("detail-owners") {
        let mut registry = DetailOwnerRegistry::new();
        let answers: Vec<Value> =
            case.argument::<Vec<Step>>(0)
                .into_iter()
                .map(|step| {
                    let answer = match step {
                        Step::Open {
                            window,
                            host,
                            project,
                            task,
                        } => {
                            json!(registry.resolve_open(
                                &OwnedDetail::new(project, task),
                                owner(window, host)
                            ))
                        }
                        Step::Sync {
                            window,
                            host,
                            details,
                        } => {
                            let details: Vec<OwnedDetail> = details
                                .iter()
                                .map(|key| key.split_once('/').unwrap())
                                .map(|(project, task)| OwnedDetail::new(project, task))
                                .collect();
                            json!(registry.sync_owned(owner(window, host), &details))
                        }
                        Step::Release { window } => {
                            registry.release_all_for(window);
                            Value::Null
                        }
                    };
                    let size = registry.len();
                    assert_eq!(registry.is_empty(), size == 0);
                    json!({
                        "answer": answer,
                        "snapshot": registry.snapshot(),
                        "elsewhere": registry.owned_elsewhere(Number::new(1.0)),
                        "owner": registry.owner_of(&OwnedDetail::new("p", "a")),
                        "size": registry.len(),
                    })
                })
                .collect();
        case.assert_returns(&answers);
    }
}

struct Noon;

impl Clock for Noon {
    fn now_ms(&self) -> i64 {
        12
    }
}

/// The recorder builds the original without its development log, so this one follows the source.
#[test]
fn keeps_the_last_200_events_for_a_development_build() {
    let mut registry = DetailOwnerRegistry::with_log(Arc::new(Noon));
    let detail = OwnedDetail::new("p", "a");
    let board = owner(Number::new(1.0), TaskDetailHost::Board);
    registry.sync_owned(board, std::slice::from_ref(&detail));
    registry.sync_owned(board, std::slice::from_ref(&detail));
    registry.resolve_open(&detail, board);
    registry.resolve_open(&detail, owner(Number::new(2.0), TaskDetailHost::Monitor));
    registry.release_all_for(Number::new(1.0));
    let sync = json!({ "added": ["p:a"], "removed": [], "displaced": [], "reported": ["p:a"] });
    let there = json!({ "webContentsId": 1, "host": "board" });
    assert_eq!(
        json!(registry.snapshot().recent),
        json!([
            { "ts": 12, "action": "sync", "projectId": null, "taskId": null, "webContentsId": 1, "host": "board", "detail": sync },
            { "ts": 12, "action": "resolve", "projectId": "p", "taskId": "a", "webContentsId": 1, "host": "board", "detail": { "kind": "focused-existing" } },
            { "ts": 12, "action": "resolve", "projectId": "p", "taskId": "a", "webContentsId": 2, "host": "monitor", "detail": { "kind": "open-here", "closedElsewhere": there } },
            { "ts": 12, "action": "release-all", "projectId": null, "taskId": null, "webContentsId": 1, "host": null, "detail": { "dropped": ["p:a"] } },
        ])
    );
    for _ in 0..200 {
        registry.release_all_for(Number::new(1.0));
    }
    let recent = registry.snapshot().recent;
    assert_eq!(recent.len(), 200);
    assert_eq!(recent[0].detail, json!({ "dropped": [] }));
}

#[test]
fn logs_what_a_window_took_over_and_what_it_closed() {
    let mut registry = DetailOwnerRegistry::with_log(Arc::new(Noon));
    let (first, second) = (OwnedDetail::new("p", "a"), OwnedDetail::new("p", "b"));
    let board = owner(Number::new(1.0), TaskDetailHost::Board);
    let monitor = owner(Number::new(2.0), TaskDetailHost::Monitor);
    registry.sync_owned(board, &[first.clone(), second]);
    registry.sync_owned(monitor, &[first.clone(), first]);
    registry.sync_owned(board, &[]);
    let details = registry
        .snapshot()
        .recent
        .into_iter()
        .map(|event| json!(event.detail));
    assert_eq!(
        details.collect::<Vec<_>>(),
        [
            json!({ "added": ["p:a", "p:b"], "removed": [], "displaced": [], "reported": ["p:a", "p:b"] }),
            json!({ "added": ["p:a"], "removed": [], "displaced": ["p:a"], "reported": ["p:a"] }),
            json!({ "added": [], "removed": ["p:b"], "displaced": [], "reported": [] }),
        ]
    );
}

#[test]
fn finds_a_task_window_left_open_in_a_background_project() {
    for case in load("task-left-open") {
        let layouts: Option<Map<String, Value>> = case.argument(0);
        let front: Option<String> = case.argument(1);
        let (project, task): (String, String) = (case.argument(2), case.argument(3));
        case.assert_returns(&is_task_left_open_in_background(
            layouts.as_ref(),
            front.as_deref(),
            &project,
            &task,
        ));
    }
}
