//! A workflow's agent, against `fixtures/record/agent.ts`: what it is told, its start, and its life.

use std::ptr::from_ref;

use kangentic_shared_types::{Number, Workflow, WorkflowAgentStatus};
use serde::Deserialize;
use serde_json::{Value, json};

use super::app::{TestApp, Values, replay, with_world};
use crate::{
    AgentGrid, RestartOutcome, WORKFLOW_AGENT_VARIABLE_NAMES, WorkflowAgentContinueReason,
    WorkflowError,
};

type Answer = Result<Value, WorkflowError>;

fn workflow(app: &TestApp, values: &Values<'_>) -> Workflow {
    app.workflows
        .require_workflow(&values.text(0), &values.text(1))
        .unwrap()
}

pub(super) fn told(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    let home = values.get::<Option<String>>(0).unwrap_or_default();
    Ok(match method {
        "columns" => json!(workflows.describe_columns_for_planning(&home)),
        "brief" => json!(workflows.brief_xml(&home, &workflow(app, values))),
        "variables" => json!(WORKFLOW_AGENT_VARIABLE_NAMES),
        "first" => {
            let reserved = values.get::<Option<usize>>(3).unwrap_or_default();
            let workflow = workflow(app, values);
            json!(workflows.agent_first_message(&home, &workflow, &values.text(2), reserved)?)
        }
        "continue" => {
            let reason = match values.text(3).as_str() {
                "not-resumed" => WorkflowAgentContinueReason::NotResumed,
                _ => WorkflowAgentContinueReason::SavedElsewhere,
            };
            let workflow = workflow(app, values);
            json!(workflows.agent_continue_message(&home, &workflow, &values.text(2), reason)?)
        }
        "view" => json!(workflows.read_workflow(&home, &values.text(1))?),
        _ => panic!("no method {method}"),
    })
}

#[test]
fn an_agent_is_told_what_it_plans() {
    replay("agent-told", told);
}

#[test]
fn a_workflow_reads_as_its_plan_and_its_tasks() {
    replay("newer/workflow-view", told);
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Grid {
    cols: Option<Number>,
    rows: Option<Number>,
}

fn grid(values: &Values<'_>) -> AgentGrid {
    let given = values.get::<Option<Grid>>(2);
    let whole = || Grid {
        cols: Some(80.0.into()),
        rows: Some(24.0.into()),
    };
    let Grid { cols, rows } = given.unwrap_or_else(whole);
    AgentGrid { cols, rows }
}

/// A status with every key it has.
fn as_recorded(status: &WorkflowAgentStatus) -> Value {
    json!({
        "session": status.session,
        "unavailable": status.unavailable,
        "setupNeeded": status.setup_needed,
        "startsOnRequest": status.starts_on_request,
    })
}

fn tell(app: &TestApp, values: &Values<'_>) {
    let workflows = &app.workflows;
    let session_id = values.text(1);
    match values.text(0).as_str() {
        "agent-session-id" => {
            workflows.agent_reported_conversation(&session_id, &values.text(3), &values.text(4));
        }
        "idle-timeout" => workflows.agent_idle_timeout(&session_id),
        "agent-absent" => workflows.agent_absent(&session_id),
        "session-removed" => workflows.agent_session_removed(&session_id),
        event => panic!("no event {event}"),
    }
}

fn call(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    let first = values.get::<Option<String>>(0).unwrap_or_default();
    let second = || values.text(1);
    Ok(match method {
        // The port has no listener to add: whoever has the sessions calls the methods.
        "register" => Value::Null,
        "open" => as_recorded(&app.run(workflows.open_agent(&first, &second(), grid(values)))?),
        "openTwice" => {
            let open = || workflows.open_agent(&first, &second(), grid(values));
            let (one, other) = (open(), open());
            let ids = [app.run(one)?, app.run(other)?]
                .map(|status| status.session.map(|session| session.id));
            json!(ids)
        }
        "resume" => {
            as_recorded(&app.run(workflows.resume_agent(&first, &second(), grid(values)))?)
        }
        "pause" => {
            app.run(workflows.pause_agent(&first))?;
            Value::Null
        }
        "end" => {
            app.run(workflows.end_agent(&first));
            Value::Null
        }
        "endProject" => {
            app.run(workflows.end_agents_of_project(&first));
            Value::Null
        }
        "summary" => json!(workflows.agent_summary(&first)),
        "readable" => json!(workflows.readable_projects(&first, &workflow(app, values))?),
        "ask" => {
            json!(workflows.request_agent_project_access(&first, &second(), &values.text(2))?)
        }
        "requireIdle" => {
            workflows.require_agent_idle(&first)?;
            Value::Null
        }
        "move" => {
            let (account, message) = (second(), values.get::<Option<String>>(2));
            let (is_safe, context) = (values.get::<bool>(3), values.get::<Option<String>>(4));
            let moved = workflows.restart_agent_on(
                &first,
                &account,
                message.as_deref(),
                || is_safe,
                context.as_deref(),
            );
            json!(match app.run(moved)? {
                RestartOutcome::Moved => "moved",
                RestartOutcome::Deferred => "deferred",
                RestartOutcome::Failed => "failed",
            })
        }
        "activity" => {
            app.set_activity(&first, values.get(1));
            workflows.agent_activity(&first, values.get(1));
            Value::Null
        }
        "exit" => {
            app.set_exited(&first);
            workflows.agent_exited(&first, values.get(1), values.get(2));
            Value::Null
        }
        "emit" => {
            tell(app, values);
            Value::Null
        }
        "effort" => json!(workflows.efforts().get(&first)),
        "hasFolder" => json!(app.has_folder(&first)),
        _ => panic!("no method {method}"),
    })
}

#[test]
fn a_workflows_agent_starts() {
    replay("agent-starts", call);
}

#[test]
fn a_workflows_agent_pauses_ends_and_starts_again() {
    replay("agent-lives", call);
}

/// A world with a new workflow and these changes.
fn new_workflow(changes: Value) -> Value {
    let mut world = json!({
        "config": { "workflows": { "agent": "planner", "model": "big", "agentPrompt": "Plan." } },
        "rows": { "a": ["INSERT INTO workflows (id, title, state, created_at) VALUES ('w', 'W', 'draft', 't')"] },
    });
    for (key, value) in changes.as_object().unwrap() {
        world[key] = value.clone();
    }
    world
}

#[test]
fn both_who_wait_for_a_start_get_the_very_error_that_was_reported() {
    let fails = json!({ "agents": { "planner": { "trustFails": true } } });
    with_world(new_workflow(fails), |app| {
        let open = || app.workflows.open_agent("a", "w", AgentGrid::default());
        let (one, other) = (open(), open());
        for answer in [app.run(one), app.run(other)] {
            let Err(WorkflowError::Shared(error)) = answer else {
                panic!("the start did not fail for both");
            };
            assert_eq!(from_ref(&*error).addr(), app.reported_at());
        }
        assert_eq!(app.asked(), ["trust", "preflight"]);
    });
}

/// Opens the agent of a new workflow in a world with these changes. Answers whether it runs, and what was asked.
fn asked_at_a_start(changes: Value) -> (Result<bool, String>, Vec<String>) {
    let mut outcome = (Ok(false), Vec::new());
    with_world(new_workflow(changes), |app| {
        let started = app.run(app.workflows.open_agent("a", "w", AgentGrid::default()));
        let runs = started.map(|status| status.session.is_some());
        outcome = (runs.map_err(|error| error.to_string()), app.asked());
    });
    outcome
}

/// The cases of `workflow-agent-remote.test.ts`: the recorder has no host to bring files from.
#[test]
fn the_files_of_a_host_are_brought_before_a_start_and_forgotten_without_one() {
    let (runs, asked) = asked_at_a_start(json!({ "hostFiles": "" }));
    assert_eq!(runs, Ok(true));
    assert_eq!(
        asked,
        ["pull", "trust", "account", "build", "push", "spawn"]
    );

    let (runs, asked) = asked_at_a_start(json!({ "hostFiles": "push fails" }));
    assert_eq!(runs, Err("The host is away.".to_owned()));
    assert_eq!(
        asked,
        [
            "pull",
            "trust",
            "account",
            "build",
            "push",
            "release",
            "abandon",
            "preflight"
        ]
    );

    let deleted =
        json!({ "hostFiles": "", "during": { "trust": [["sql", "a", "DELETE FROM workflows"]] } });
    let (runs, asked) = asked_at_a_start(deleted);
    assert_eq!(runs, Ok(false));
    assert_eq!(
        asked,
        ["pull", "trust", "account", "build", "abandon", "release"]
    );
}

/// A shim that cannot be read past cuts the command short, so the message is typed in after all.
#[test]
fn a_message_that_a_command_cannot_hold_is_typed_in() {
    let (runs, asked) = asked_at_a_start(
        json!({ "agents": { "planner": { "typedFirst": true, "cutShort": true } } }),
    );
    assert_eq!(runs, Ok(true));
    assert_eq!(
        asked,
        ["trust", "account", "build", "build", "spawn", "mark-idle"]
    );
}
