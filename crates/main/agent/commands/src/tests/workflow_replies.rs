//! What a tool says about a workflow when no agent can judge its steps. The answers are those of
//! `workflow-automation-agent-reply.test.ts`.

use kangentic_workflows::turn::turn_app::ConditionGapCause;
use serde_json::{Map, Value, json};

use super::workflow_app::Boards;
use super::world::{on_one_thread, steps_in};
use crate::app::WorkflowCalls;

// Written out and not imported, because a user reads it.
const SENTENCE: &str = "No Automation agent is ready to judge steps, so cards may wait for the user to drag them on. Set one up in Settings > Workflows > Automation agent.";

fn reply(boards: &Boards, project_ids: &[&str]) -> String {
    let calls: &dyn WorkflowCalls = &*boards.workflows;
    let project_ids: Vec<String> = project_ids.iter().map(|id| (*id).to_owned()).collect();
    on_one_thread(calls.automation_agent_for_reply(&project_ids)).unwrap()
}

#[test]
fn a_project_without_an_agent_is_told_once_and_a_failed_look_is_not() {
    let boards = Boards::new();
    assert_eq!(reply(&boards, &["a", "b", "a"]), "");

    // The path of a CLI is a setting of the project.
    boards.judge_is_missing("b", ConditionGapCause::Unavailable);
    assert_eq!(reply(&boards, &["a", "b", "b"]), SENTENCE);
    assert_eq!(reply(&boards, &["a"]), "");

    // A failed look is tried again at the step. It does not end the look at the other projects.
    boards.judge_is_missing("a", ConditionGapCause::Failed);
    assert_eq!(reply(&boards, &["a", "b"]), SENTENCE);
    assert_eq!(reply(&boards, &["a"]), "");
    assert_eq!(boards.asked(), Vec::<String>::new());
}

fn planned(key: &str, project_id: Option<&str>) -> Value {
    json!({
        "key": key, "title": key, "description": "", "project_id": project_id, "existing_task_id": null,
        "route_start_swimlane_id": null, "route_last_swimlane_id": null, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "labels": [], "priority": 0, "canvas_x": null, "canvas_y": null, "plan_approval": null, "base_branch": null,
        "use_worktree": null, "run_mode": "column_settings", "profile_id": null, "agent_override": null,
        "model_override": null, "effort_override": null, "permission_mode": null,
    })
}

fn on_board(number: u32, project_id: &str, place: &str) -> Value {
    json!({
        "key": format!("#{number}"), "taskId": format!("t{number}"), "displayId": number, "projectId": project_id,
        "otherProject": null, "boardName": null, "title": "A task", "column": "To Do", "place": place, "route": ["Planning", "Executing"],
        "wait": [], "boardWait": ["Executing"], "planWait": [], "waitsFor": [], "profileName": null, "stalled": null,
        "planApproval": null, "ownPlanApproval": null,
        "runSettings": {
            "base_branch": null, "use_worktree": null, "run_mode": "column_settings", "profile_id": null,
            "agent_override": null, "model_override": null, "effort_override": null, "permission_mode": null,
        },
    })
}

/// A draft with a task of each project, and what the workflows say to the two tools.
fn world(more: Value) -> Map<String, Value> {
    let mut world = json!({
        "rows": { "a": ["INSERT INTO workflows (id, title, state, created_at) VALUES ('w1', 'Ship', 'draft', 'w')"] },
        "flow": {
            "save": { "revision": 2, "draft": { "tasks": [planned("one", None), planned("two", Some("b"))], "links": [] } },
            "start": {},
            "tasks": { "w1": [on_board(4, "a", "todo"), on_board(5, "b", "done")] },
            "automation-agent": SENTENCE,
        },
    });
    let world = world.as_object_mut().unwrap();
    world.extend(more.as_object().unwrap().clone());
    std::mem::take(world)
}

fn save_and_start(more: Value) -> Vec<(String, Vec<Value>)> {
    let tools = [
        ("save_workflow", json!({ "workflow": "w1", "tasks": [] })),
        ("start_workflow", json!({ "workflow": "w1" })),
    ];
    let steps = steps_in(world(more), &tools).into_iter();
    steps
        .map(|(answer, asked)| (answer["message"].as_str().unwrap().to_owned(), asked))
        .collect()
}

#[test]
fn saving_and_starting_say_that_no_agent_can_judge_the_steps() {
    let steps = save_and_start(json!({}));
    let asked = |step: usize| {
        let mut asked = steps[step].1.iter();
        asked.find(|event| event[0] == "automation-agent").unwrap()[1].clone()
    };
    let (saved, started) = (&steps[0].0, &steps[1].0);
    let end = format!(" {SENTENCE} The user starts the workflow when they are ready.");
    assert!(saved.ends_with(&end), "{saved}");
    assert!(
        started.contains("#4 in Executing") && started.ends_with(&format!(" {SENTENCE}")),
        "{started}"
    );
    // The project of a task that is in Done already has no step left to judge.
    assert_eq!((asked(0), asked(1)), (json!(["a", "b"]), json!(["a"])));
}

/// The plan is saved by then. An agent that is told "failed" makes a second workflow.
#[test]
fn a_look_for_the_agent_that_fails_leaves_the_sentence_out_and_is_reported() {
    let steps = save_and_start(json!({
        "flowFails": { "automation-agent": { "failed": "The settings cannot be read." } },
    }));
    for ((said, asked), command) in steps.iter().zip(["save_workflow", "start_workflow"]) {
        assert!(!said.contains("Automation agent"), "{said}");
        let reports: Vec<String> = asked
            .iter()
            .filter(|event| event[0] == "reported")
            .map(ToString::to_string)
            .collect();
        assert_eq!(reports.len(), 1, "{asked:?}");
        for part in [command, "reply_clause", "The settings cannot be read."] {
            assert!(reports[0].contains(part), "{reports:?}");
        }
    }
}
