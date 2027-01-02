//! What the small modules answer, against `fixtures/record/small.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_agent_launch::prompt::WorkflowXmlInput;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{PlanApproval, SessionStatus, SuspendedBy, Swimlane};
use serde::Deserialize;
use serde_json::{Value, json};

use super::app::{TestApp, Values, replay};
use crate::service::requests::require_started;
use crate::tasks::LinkEndState;
use crate::turn::wait::{
    PERSON_GATE_LINE, Refusing, column_purpose, resolve_wait_names, split_plan_step_waits,
    waits_at, waits_on_route,
};
use crate::{ListenerId, TaskOnBoard, WorkflowError, WorkflowMove, hidden_boards_of};

type Answer = Result<Value, WorkflowError>;

pub(super) fn home(app: &TestApp, method: &str, values: &Values<'_>) -> Option<Answer> {
    let workflows = &app.workflows;
    let project_id = values.get::<Option<String>>(0).unwrap_or_default();
    let second = || values.text(1);
    Some(Ok(match method {
        "home" => {
            let task = app.task(&project_id, &second());
            json!([
                workflows.is_in_workflow(&task, &project_id),
                workflows.task_workflow_state(&task, &project_id),
                workflows.is_task_workflow_paused(&task, &project_id),
                workflows.is_task_held_by_pause(&task, &project_id),
                workflows.is_running_step_task(&project_id, &task.id),
                workflows.is_never_started(&project_id, &task, &app.columns(&project_id)),
            ])
        }
        "workflowOfTask" => {
            let found = workflows.workflow_of_task(&app.task(&project_id, &second()), &project_id);
            return Some(found.map(|workflow| json!(workflow)));
        }
        "isRunningStepTask" => json!(workflows.is_running_step_task(&project_id, &second())),
        "requireWorkflow" => {
            let found = workflows.require_workflow(&project_id, &second());
            return Some(found.map(|workflow| json!(workflow.title)));
        }
        "requireStarted" => {
            let found = workflows.require_workflow(&project_id, &second());
            return Some(
                found
                    .and_then(|workflow| require_started(&workflow, "linking tasks"))
                    .map(|()| Value::Null),
            );
        }
        "safeColumns" => {
            let columns = workflows.safe_columns(&project_id);
            json!(
                columns
                    .iter()
                    .map(|column| &column.name)
                    .collect::<Vec<_>>()
            )
        }
        "ready" => {
            return Some(
                workflows
                    .require_ready()
                    .map(|()| json!(workflows.is_ready())),
            );
        }
        _ => return None,
    }))
}

#[test]
fn a_task_knows_its_workflow() {
    replay("task-home", |app, method, values| {
        home(app, method, values)
            .or_else(|| lock(app, method, values))
            .unwrap_or_else(|| facts(app, method, values))
    });
}

#[test]
fn a_workflow_finds_its_tasks_on_every_board() {
    replay("workflow-tasks", |app, method, values| {
        let workflows = &app.workflows;
        let (project_id, second) = (values.text(0), values.text(1));
        match method {
            "readTasks" => {
                let read = workflows.read_workflow_tasks(&project_id, &second)?;
                let tasks = read
                    .tasks
                    .iter()
                    .map(|entry| json!([entry.project_id, entry.task.id]));
                let hidden = read.hidden_tasks.iter();
                let hidden = hidden
                    .map(|entry| json!([entry.project_id, entry.project_name, entry.task.id]));
                let mut unread: Vec<&String> = read.unread_project_ids.iter().collect();
                unread.sort();
                Ok(json!([
                    tasks.collect::<Vec<_>>(),
                    unread,
                    hidden.collect::<Vec<_>>(),
                    hidden_boards_of(&read.hidden_tasks),
                ]))
            }
            "boardProjectIds" => {
                let workflow = workflows.require_workflow(&project_id, &second)?;
                Ok(json!(workflows.board_project_ids(&project_id, &workflow)?))
            }
            "linkEndState" => {
                let (present, unread) = (values.get(2), values.get(3));
                let state =
                    workflows.link_end_state(&project_id, &second, "w", &present, &unread)?;
                Ok(json!(match state {
                    LinkEndState::Present => "present",
                    LinkEndState::Gone => "gone",
                    LinkEndState::Held => "held",
                }))
            }
            "pausedTasks" => {
                let members = workflows.read_workflow_tasks(&project_id, &second)?.tasks;
                let columns_of = |project_id: &str| -> Rc<[Swimlane]> {
                    workflows.safe_columns(project_id).into()
                };
                Ok(json!(workflows.paused_tasks(&members, columns_of)?))
            }
            _ => panic!("no method {method}"),
        }
    });
}

pub(super) fn lock(app: &TestApp, method: &str, values: &Values<'_>) -> Option<Answer> {
    let workflows = &app.workflows;
    let project_id = values.get::<Option<String>>(0).unwrap_or_default();
    let task = || app.task(&project_id, &values.text(1));
    let to = || values.text(2);
    let origin = || -> WorkflowMoveOrigin { values.get(3) };
    Some(Ok(match method {
        "checkMove" => {
            let asked = workflows.check_move(WorkflowMove {
                project_id: &project_id,
                task: &task(),
                to_swimlane_id: &to(),
                origin: origin(),
                mover_is_task_agent: values.get(4),
            });
            return Some(asked.map(|refusal| json!(refusal)));
        }
        "isReopenMove" => json!(workflows.is_reopen_move(&project_id, &task(), &to(), origin())),
        "checkMoveForAgent" => {
            json!(workflows.check_move_for_agent(&project_id, &task(), &to(), values.get(3)))
        }
        "titleAndHold" => json!([
            workflows.workflow_title_of(&task(), &project_id),
            workflows.task_hold_refusal(&task(), &project_id)
        ]),
        "precheck" => {
            let task = workflows.read_task_for_precheck(&project_id, &values.text(1));
            json!(task.map(|task| task.title))
        }
        "isStopped" => {
            let task = task();
            let columns = app.columns(&project_id);
            let column = columns.iter().find(|column| column.id == task.swimlane_id);
            json!(workflows.is_task_stopped(&task, column.unwrap()))
        }
        _ => return None,
    }))
}

#[test]
fn a_workflow_locks_its_tasks() {
    replay("move-lock", |app, method, values| {
        lock(app, method, values).unwrap_or_else(|| panic!("no method {method}"))
    });
}

pub(super) fn facts(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    assert_eq!(method, "promptFacts");
    let task = app.task(&values.text(0), &values.text(1));
    let project_id: Option<String> = values.get(2);
    let facts = app.workflows.prompt_facts(&task, project_id.as_deref());
    Ok(facts.map_or(Value::Null, |facts| facts_as_recorded(&facts)))
}

fn facts_as_recorded(facts: &WorkflowXmlInput) -> Value {
    let waits_for = facts.waits_for.iter().map(|blocker| {
        json!({
            "number": blocker.number, "title": blocker.title, "column": blocker.column,
            "branch": blocker.branch, "prUrl": blocker.pr_url,
        })
    });
    let blocks = facts
        .blocks
        .iter()
        .map(|blocked| json!({ "number": blocked.number, "title": blocked.title, "column": blocked.column }));
    json!({
        "title": facts.title,
        "route": facts.route,
        "column": facts.column,
        "planExitTo": facts.plan_exit_to,
        "ownConversation": facts.own_conversation,
        "waitsFor": waits_for.collect::<Vec<_>>(),
        "blocks": blocks.collect::<Vec<_>>(),
    })
}

#[test]
fn an_agent_is_told_what_its_task_waits_for() {
    replay("prompt-facts", facts);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnBoard {
    project_id: String,
    task_id: String,
}

pub(super) fn set_plan_approval(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    assert_eq!(method, "setPlanApproval");
    let OnBoard {
        project_id,
        task_id,
    } = values.get(2);
    let on_board = TaskOnBoard {
        project_id: &project_id,
        task_id: &task_id,
    };
    let requested: Option<PlanApproval> = values.get(3);
    let task = app.workflows.set_task_plan_approval(
        &values.text(0),
        &values.text(1),
        on_board,
        requested,
    )?;
    Ok(json!(task))
}

#[test]
fn a_task_sets_who_approves_its_plan() {
    replay("task-plan-approval", set_plan_approval);
}

#[test]
fn a_task_waits_where_it_was_asked_to_and_where_its_board_waits() {
    replay("column-waits", |app, method, values| {
        if method == "personGateLine" {
            return Ok(json!(PERSON_GATE_LINE));
        }
        let project_id = values.text(0);
        if project_id == "gone" {
            return Ok(json!(app.workflows.board_wait_reader().read(
                &project_id,
                &[],
                None
            )));
        }
        let columns = app.columns(&project_id);
        let task = || app.task(&project_id, &values.text(1));
        Ok(match method {
            "purposes" => json!(columns.iter().map(column_purpose).collect::<Vec<_>>()),
            "boardWaits" => {
                let task = values
                    .get::<Option<String>>(1)
                    .map(|id| app.task(&project_id, &id));
                let route = task.as_ref().map(Into::into);
                json!(
                    app.workflows
                        .board_wait_reader()
                        .read(&project_id, &columns, route)
                )
            }
            "askedWaits" => {
                let wait_ids: Vec<String> = values.get(2);
                let reader = app.workflows.board_wait_reader();
                json!(reader.asked_waits(&project_id, &columns, (&task()).into(), &wait_ids))
            }
            "waitsAt" => {
                let task = task();
                let waits = columns.iter().filter(|column| waits_at(&task, column, &[]));
                json!(waits.map(|column| &column.name).collect::<Vec<_>>())
            }
            "waitNames" => {
                let refusing = Refusing {
                    label: "#7",
                    prefix: "Task 7: ",
                };
                let names: Vec<String> = values.get(2);
                json!(resolve_wait_names(
                    &columns,
                    (&task()).into(),
                    &names,
                    refusing
                )?)
            }
            "splitWaits" => {
                let (waits, plan_steps) = (values.get(1), values.get(2));
                let split =
                    split_plan_step_waits(&columns, waits, &plan_steps, values.get(3), "Task 7: ")?;
                json!([split.waits, split.plan_approval, split.names_plan_step])
            }
            "waitsOnRoute" => {
                let wait_ids: Vec<String> = values.get(2);
                json!(waits_on_route(&columns, (&task()).into(), &wait_ids))
            }
            _ => panic!("no method {method}"),
        })
    });
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SessionChanges {
    status: Option<SessionStatus>,
    suspended_by: Option<SuspendedBy>,
}

#[test]
fn whoever_shows_a_workflow_hears_that_it_changed() {
    let listeners: RefCell<HashMap<String, ListenerId>> = RefCell::default();
    replay("change-notices", |app, method, values| {
        let workflows = &app.workflows;
        match method {
            "announceBoard" => workflows.announce_board_change(&values.text(0)),
            "announceComplete" => {
                workflows.announce_complete(&values.text(0), &values.text(1), values.get(2))?;
            }
            "wake" => workflows.wake_engine(values.get::<Option<String>>(0).as_deref()),
            "notify" => workflows.notify_changed(&values.text(0), &values.text(1)),
            "notifyTask" => {
                let task = app.task(&values.text(0), &values.text(1));
                let project_id: Option<String> = values.get(2);
                workflows.notify_workflow_of_task(Some(&task), project_id.as_deref());
            }
            "window" => app.show_window(values.get(0)),
            "listen" => {
                let (name, fails, note) = (values.text(0), values.get::<bool>(1), app.noter());
                let listener = name.clone();
                let id = workflows.on_changed(Rc::new(move || {
                    note(json!(["listener", listener]));
                    if fails {
                        return Err(WorkflowError::App("This listener failed.".into()));
                    }
                    Ok(())
                }));
                listeners.borrow_mut().insert(name, id);
            }
            "unlisten" => workflows.remove_changed_listener(listeners.borrow()[&values.text(0)]),
            "catchUp" => workflows.request_catch_up(&app.session(&values.text(0))),
            "sessionEvent" => {
                let mut session = app.session(&values.text(1));
                let changes: SessionChanges = values.get(2);
                session.status = changes.status.unwrap_or(session.status);
                if let Some(paused_by) = changes.suspended_by {
                    session.suspended_by = Some(Some(paused_by.into()));
                }
                match values.text(0).as_str() {
                    "session-changed" => app.refresh.session_changed(&session.id, &session),
                    _ => app.refresh.session_removed(&session.id, &session),
                }
            }
            _ => panic!("no method {method}"),
        }
        Ok(Value::Null)
    });
}

#[test]
fn a_project_is_looked_at_before_it_is_opened() {
    super::app::with_world(
        json!({
            "projects": [{ "id": "a" }, { "id": "b" }, { "id": "bare" }, { "id": "nofile", "at": "gone" }, { "id": "closed", "at": "closed" }],
            "rows": {
                "a": [
                    "INSERT INTO workflows (id, title, state, created_at) VALUES ('w', 'W', 'paused', 't')",
                    "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id) VALUES ('t', 'T', 1, '00000000-0000-4000-8000-000000000001', 0, 't', 't', 'w')",
                ],
                "b": ["INSERT INTO workflows (id, title, state, created_at) VALUES ('w', 'W', 'done', 't')"],
                "bare": ["DROP TABLE workflows"],
            },
        }),
        |app| {
            let probe = |project_id: &str| {
                let probe = app.workflows.probe_project(project_id)?;
                Ok::<_, WorkflowError>((probe.homes_active, Vec::from_iter(probe.member_of)))
            };
            assert_eq!(probe("a").unwrap(), (true, vec!["w".to_owned()]));
            assert_eq!(probe("b").unwrap(), (false, Vec::new()));
            assert_eq!(probe("bare").unwrap(), (false, Vec::new()));
            assert_eq!(probe("nofile").unwrap(), (false, Vec::new()));
            assert!(probe("closed").is_err());
        },
    );
}

/// A nudge about one background command that runs for 90 minutes.
fn nudge_about(shell_id: &str, command: &str) -> crate::NudgeInput {
    crate::NudgeInput {
        column_name: "Executing".to_owned(),
        reason: None,
        left_running: false,
        blockers: Vec::new(),
        restarted: false,
        memory: crate::engine::memory_gate::GateMemoryReading {
            low: false,
            free_bytes: None,
        },
        landed_siblings: Vec::new(),
        base_branch: "main".to_owned(),
        open_shells: vec![crate::OpenShellFact {
            id: shell_id.to_owned(),
            command: Some(command.to_owned()),
            age_ms: 90.0 * 60_000.0,
            output_bytes: None,
        }],
        can_mark_services: false,
        holds_move: false,
        held_move_to: None,
    }
}

#[test]
fn the_one_hold_of_an_agent_that_names_no_command_is_told_without_an_id() {
    let held = kangentic_activity_tracking::background_shell::BACKGROUND_HOLD_ID;
    let message = crate::nudge_message(&nudge_about(held, "npm test"));
    assert!(
        message.contains("Background work you started is still running (1h 30m)."),
        "{message}"
    );
    assert!(!message.contains(held), "{message}");
}

#[test]
fn a_nudge_that_is_too_long_to_type_leaves_the_command_out_first() {
    let mut input = nudge_about("shell-one", &"x".repeat(80));
    // Lengthens the column's name, one character at a time, until the command no longer fits.
    let message = loop {
        let message = crate::nudge_message(&input);
        if !message.contains("xxxx") {
            break message;
        }
        input.column_name.push('n');
    };
    assert!(message.encode_utf16().count() <= 960, "{message}");
    assert!(
        message.contains("Your background command shell-one (running 1h 30m) is still running."),
        "{message}"
    );
}
