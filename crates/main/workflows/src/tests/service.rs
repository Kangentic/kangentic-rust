//! What a person or an agent does with a workflow, against `fixtures/record/service.ts`.

use kangentic_db_repositories::WorkflowCreateInput;
use kangentic_shared_types::{Number, Task, Workflow, WorkflowAgentFailure, WorkflowReopenedTask};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::app::{TestApp, Values, replay};
use crate::{
    AddedTaskInput, LinkEndSelector, LinkedTasksInput, PauseOptions, PlanInput, PlannedTaskInput,
    ReleasedWorkflowTask, RemovalDependent, ReopenRecord, TaskOnBoard, TaskRoute, TaskRouteInput,
    WorkflowError, merge_run_settings,
};

type Answer = Result<Value, WorkflowError>;

fn workflow_json(workflow: &Workflow) -> Value {
    json!({
        "id": workflow.id, "title": workflow.title, "state": workflow.state, "revision": workflow.revision,
    })
}

fn task_json(task: &Task) -> Value {
    json!({
        "id": task.id, "title": task.title, "display_id": task.display_id, "swimlane_id": task.swimlane_id,
        "workflow_id": task.workflow_id,
    })
}

fn failures_json(failed: &[WorkflowAgentFailure]) -> Value {
    json!(failed)
}

/// The input without the members that are `null`, which mean the same as missing ones.
fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let kept = members.into_iter().filter(|(_, member)| !member.is_null());
            kept.map(|(key, member)| (key, without_nulls(member)))
                .collect()
        }
        Value::Array(items) => items.into_iter().map(without_nulls).collect(),
        other => other,
    }
}

fn plan(value: Value) -> PlanInput {
    serde_json::from_value(without_nulls(value)).unwrap()
}

fn selected(task: &Value, project: &Value) -> LinkEndSelector {
    LinkEndSelector {
        task: task.as_str().unwrap().to_owned(),
        project: project.as_str().map(str::to_owned),
    }
}

fn linked(input: &Value) -> LinkedTasksInput {
    LinkedTasksInput {
        blocker: selected(&input["blocker"], &input["blockerProject"]),
        blocked: selected(&input["blocked"], &input["blockedProject"]),
    }
}

fn route_input(input: &Value) -> TaskRouteInput {
    let names = |key: &str| serde_json::from_value(input[key].clone()).unwrap();
    let end = |key: &str| {
        let end = input.get(key)?;
        Some(end.as_str().map(str::to_owned))
    };
    TaskRouteInput {
        task: selected(&input["task"], &input["project"]),
        route_start: end("routeStart"),
        route_last: end("routeLast"),
        skip: names("skip"),
        wait: names("wait"),
    }
}

fn added(input: Value) -> AddedTaskInput {
    let waits_for = input["waitsFor"].as_array().into_iter().flatten();
    let waits_for = waits_for.map(|selector| match selector {
        Value::String(_) => selected(selector, &Value::Null),
        selector => selected(&selector["task"], &selector["project"]),
    });
    AddedTaskInput {
        waits_for: waits_for.collect(),
        run_settings: serde_json::from_value(input["runSettings"].clone()).unwrap(),
        task: serde_json::from_value(without_nulls(input)).unwrap(),
    }
}

fn dependents_json(dependents: &[RemovalDependent]) -> Value {
    let one = |dependent: &RemovalDependent| json!({ "displayId": dependent.display_id, "stillWaitsFor": dependent.still_waits_for });
    dependents.iter().map(one).collect()
}

fn released_json(released: &ReleasedWorkflowTask) -> Value {
    json!({
        "projectId": released.project_id, "taskId": released.task_id, "displayId": released.display_id,
        "otherProject": released.other_project, "neverStarted": released.never_started,
    })
}

fn all_released_json(released: &[ReleasedWorkflowTask]) -> Value {
    released.iter().map(released_json).collect()
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RecordedPause {
    caller_session_id: Option<String>,
    reopened_tasks: Vec<WorkflowReopenedTask>,
}

pub(super) fn plans(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    let settings =
        |input: Value| workflows.parse_run_settings(&serde_json::from_value(input).unwrap());
    Ok(match method {
        "create" => {
            let input: Value = values.get(1);
            let text = |key: &str| input[key].as_str().map(str::to_owned);
            workflow_json(&workflows.create_workflow(
                &values.text(0),
                &WorkflowCreateInput {
                    title: text("title"),
                    brief: text("brief"),
                    source_task_id: text("sourceTaskId"),
                },
            )?)
        }
        "save" => {
            workflow_json(&workflows.save_plan("a", &values.text(0), &plan(values.get(1)))?)
        }
        "createPlan" => {
            let input: Value = values.get(0);
            let brief = input["brief"].as_str().map(str::to_owned);
            workflow_json(&workflows.create_workflow_with_plan(
                "a",
                brief.as_deref(),
                &plan(input),
            )?)
        }
        "resolve" => workflow_json(&workflows.resolve_workflow("a", &values.text(0))?),
        "models" => {
            let tasks: Vec<PlannedTaskInput> = values.get(0);
            app.run(workflows.check_planned_models("a", &tasks))?;
            Value::Null
        }
        "parse" => {
            let input: Map<String, Value> = values.get(0);
            let parsed = workflows.parse_run_settings(&input)?;
            // Only the members that the input names.
            let all = [
                ("base_branch", parsed.base_branch.map(|value| json!(value))),
                (
                    "use_worktree",
                    parsed.use_worktree.map(|value| json!(value)),
                ),
                ("run_mode", parsed.run_mode.map(|value| json!(value))),
                ("profile_id", parsed.profile_id.map(|value| json!(value))),
                (
                    "agent_override",
                    parsed.agent_override.map(|value| json!(value)),
                ),
                (
                    "model_override",
                    parsed.model_override.map(|value| json!(value)),
                ),
                (
                    "effort_override",
                    parsed.effort_override.map(|value| json!(value)),
                ),
                (
                    "permission_mode",
                    parsed.permission_mode.map(|value| json!(value)),
                ),
            ];
            let named = all
                .into_iter()
                .filter_map(|(key, value)| Some((key.to_owned(), value?)));
            Value::Object(named.collect())
        }
        "merge" => json!(merge_run_settings(&values.get(0), settings(values.get(1))?)),
        "profile" => {
            let profile_id: Option<String> = values.get(1);
            workflows.require_profile_on_board(&values.text(0), profile_id.as_deref())?;
            Value::Null
        }
        _ => panic!("no method {method}"),
    })
}

pub(super) fn starts(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflow_id = values.text(0);
    if method == "resets" {
        return Ok(json!(app.workflows.check_start("a", &workflow_id)?.resets));
    }
    let reset_task_ids: Option<Vec<String>> = values.get(1);
    let reset_task_ids = reset_task_ids.unwrap_or_default();
    let started = app.run(
        app.workflows
            .start_workflow("a", &workflow_id, &reset_task_ids),
    )?;
    Ok(json!({
        "workflow": workflow_json(&started.workflow), "createdCount": Number::from(started.created_count),
        "linkCount": Number::from(started.link_count), "supersededSource": started.superseded_source,
        "countedFinished": started.counted_finished,
    }))
}

fn pauses(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflow_id = values.text(0);
    if method == "resume" {
        let resumed = app.run(app.workflows.resume_workflow("a", &workflow_id, "a test"))?;
        let report = &resumed.report;
        return Ok(json!({
            "workflow": workflow_json(&resumed.workflow), "resumed": report.resumed, "started": report.started,
            "alreadyRunning": report.already_running, "failed": failures_json(&report.failed),
        }));
    }
    let options: Option<RecordedPause> = values.get(1);
    let options = options.unwrap_or_default();
    let options = PauseOptions {
        caller_session_id: options.caller_session_id.as_deref(),
        reopened_tasks: &options.reopened_tasks,
    };
    let paused = app.run(
        app.workflows
            .pause_workflow("a", &workflow_id, "a test", options),
    )?;
    let report = &paused.report;
    Ok(json!({
        "workflow": workflow_json(&paused.workflow), "callerPausesAfterTurn": paused.caller_pauses_after_turn,
        "paused": report.paused, "notLive": report.not_live, "failed": failures_json(&report.failed),
    }))
}

pub(super) fn members(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    let workflow_id = values.text(0);
    let ids = || (values.text(1), values.text(2));
    Ok(match method {
        "link" => {
            let linked = workflows.link_tasks("a", &workflow_id, &linked(&values.get(1)))?;
            let joined: Vec<Value> = linked.joined.iter().map(task_json).collect();
            json!({ "link": linked.link, "joined": joined })
        }
        "unlink" => json!(workflows.unlink_tasks("a", &workflow_id, &linked(&values.get(1)))?),
        "route" => {
            task_json(&workflows.set_task_route("a", &workflow_id, &route_input(&values.get(1)))?)
        }
        "waits" => {
            let (project_id, task_id) = ids();
            let on_board = TaskOnBoard {
                project_id: &project_id,
                task_id: &task_id,
            };
            let waits: Vec<String> = values.get(3);
            task_json(&workflows.set_task_waits_by_ids("a", &workflow_id, on_board, &waits)?)
        }
        "routeIds" => {
            let (project_id, task_id) = ids();
            let on_board = TaskOnBoard {
                project_id: &project_id,
                task_id: &task_id,
            };
            let route = TaskRoute {
                start: values.get(3),
                last: values.get(4),
                skipped: values.get(5),
            };
            task_json(&workflows.set_task_route_by_ids("a", &workflow_id, on_board, &route)?)
        }
        "add" => {
            task_json(&workflows.add_workflow_task("a", &workflow_id, added(values.get(1)))?)
        }
        "remove" => {
            let input: Value = values.get(1);
            let task = selected(&input["task"], &input["project"]);
            let removal = workflows.remove_from_workflow("a", &workflow_id, &task)?;
            json!({
                "task": task_json(&removal.task), "freed": dependents_json(&removal.freed),
                "stillWaiting": dependents_json(&removal.still_waiting),
            })
        }
        "sendBack" => {
            let input: Value = values.get(1);
            let task = selected(&input["task"], &input["project"]);
            // Whoever asks first hears the column that the task then goes to.
            let asked = workflows.task_to_send_back("a", &workflow_id, &task)?;
            assert_eq!(asked.todo_name, "To Do");
            let sent = app.run(workflows.send_task_to_todo("a", &workflow_id, &task))?;
            json!({ "task": task_json(&sent.task), "waitsFor": sent.waits_for })
        }
        "delete" => {
            let deleted = workflows.delete_workflow("a", &workflow_id)?;
            json!({ "workflow": workflow_json(&deleted.workflow), "released": all_released_json(&deleted.released) })
        }
        "deleteAll" => {
            let deleted = workflows.delete_workflow("a", &workflow_id)?;
            let deletion = app.run(workflows.delete_never_started(deleted.released));
            let failed = deletion.failed.iter().map(|failed| {
                let mut task = released_json(&failed.task);
                task["reason"] = json!(failed.reason);
                task
            });
            json!({
                "deleted": all_released_json(&deletion.deleted), "kept": all_released_json(&deletion.kept),
                "failed": failed.collect::<Vec<_>>(),
            })
        }
        "idle" => {
            workflows.arm_recovery_on_idle(&workflow_id);
            Value::Null
        }
        "rename" => {
            workflow_json(&workflows.rename_workflow("a", &workflow_id, &values.text(1))?)
        }
        "resolve" => workflow_json(&workflows.resolve_workflow("a", &workflow_id)?),
        _ => panic!("no method {method}"),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedReopen {
    home_project_id: String,
    workflow_id: String,
    entries: Vec<WorkflowReopenedTask>,
}

fn reopens(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    let id = values.text(0);
    match method {
        "reopen" => {
            let task_ids: Vec<String> = values.get(1);
            let tasks: Vec<Task> = task_ids
                .iter()
                .map(|task_id| app.task(&id, task_id))
                .collect();
            let records = app.run(workflows.pause_for_reopen(&id, &tasks))?;
            let records = records.iter().map(|record| {
                json!({
                    "homeProjectId": record.home_project_id, "workflowId": record.workflow_id,
                    "entries": record.entries,
                })
            });
            return Ok(records.collect());
        }
        "undo" => {
            let records: Vec<RecordedReopen> = values.get(1);
            let records = records.into_iter().map(|record| ReopenRecord {
                home_project_id: record.home_project_id,
                workflow_id: record.workflow_id,
                entries: record.entries,
            });
            app.run(workflows.undo_reopen(&id, &records.collect::<Vec<_>>()));
        }
        "redone" => {
            let task_ids: Vec<String> = values.get(1);
            let waited_on: Vec<WorkflowReopenedTask> = values.get(2);
            app.run(workflows.resume_after_reopen("a", &id, &task_ids, &waited_on))?;
        }
        "forgetWait" => workflows.forget_reopen_wait("a", &id)?,
        "hidden" => app.run(workflows.pause_workflows_of_project(&id)),
        "detach" => workflows.detach_project(&id)?,
        _ => panic!("no method {method}"),
    }
    Ok(Value::Null)
}

#[test]
fn a_plan_is_saved_or_refused_whole() {
    replay("service-plans", plans);
}

#[test]
fn a_planned_task_says_which_agent_runs_it() {
    replay("service-settings", plans);
}

#[test]
fn a_start_makes_the_planned_tasks() {
    replay("service-starts", starts);
}

#[test]
fn a_start_sends_back_the_tasks_that_have_to_wait() {
    replay("service-resets", starts);
}

#[test]
fn a_pause_stops_every_agent() {
    replay("service-pauses", pauses);
}

#[test]
fn a_resume_brings_every_agent_back() {
    replay("service-resumes", pauses);
}

#[test]
fn tasks_of_a_running_workflow_wait_for_others() {
    replay("service-links", members);
}

#[test]
fn a_task_keeps_the_part_of_its_route_that_it_has_done() {
    replay("service-routes", members);
}

#[test]
fn a_running_workflow_takes_new_tasks() {
    replay("service-adds", members);
}

#[test]
fn a_task_leaves_its_workflow_or_goes_back() {
    replay("service-removals", members);
}

#[test]
fn a_deleted_workflow_leaves_its_tasks_on_their_boards() {
    replay("newer/service-deletes", members);
}

#[test]
fn a_workflow_waits_for_the_done_tasks_a_person_reopened() {
    replay("reopens", reopens);
}

#[test]
fn a_project_that_goes_leaves_no_workflow_behind() {
    replay("project-removals", reopens);
}
