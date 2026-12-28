use std::collections::{HashMap, HashSet};

use kangentic_i18n::Text;
use kangentic_shared_domain::workflows::*;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigWorkflows, OrUnknown, PlanApproval, Swimlane, SwimlaneRole, Task,
    TaskMoveRecordOrigin, TaskRunMode, WorkflowState, WorkflowStepPlan, WorkflowSummary,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{assert_constant, each_case, text};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanColumn {
    name: String,
    plan_approval: OrUnknown<PlanApproval>,
    agent_can_approve: bool,
    agent_name: String,
}

#[test]
fn resolves_a_tasks_plan_approval() {
    assert_constant("plan-approval-values", &PlanApproval::ALL);
    each_case("task-plan-approval", |case| {
        let columns: Vec<WorkflowPlanColumn> = case
            .argument::<Vec<PlanColumn>>(1)
            .into_iter()
            .map(|column| WorkflowPlanColumn {
                name: column.name,
                plan_approval: column.plan_approval,
                agent_can_approve: column.agent_can_approve,
                agent_name: column.agent_name,
            })
            .collect();
        let board_name: String = case.argument(2);
        let view = task_plan_approval(case.argument(0), &columns, &board_name, case.argument(3));
        case.assert_returns(&(&view, task_plan_approval_sentence(view.as_ref())));
    });
    each_case("plan-approval-sentence", |case| {
        case.assert_returns(&task_plan_approval_sentence(Some(&case.argument(0))));
    });
    each_case("normalize-plan-approval", |case| {
        case.assert_returns(&normalize_task_plan_approval(
            case.argument(0),
            &case.argument(1),
        ));
    });
    each_case("plan-steps", |case| {
        let value = case.argument(0);
        let plan = WorkflowStepPlan {
            can_approve: case.argument(1),
            agent_name: "Codex".to_owned(),
        };
        case.assert_returns(&(
            plan_step_wait_tip(value).english(),
            plan_step_waits_for_person(&plan, value),
            agent_cannot_approve_plans(&plan.agent_name).english(),
        ));
    });
}

#[test]
fn picks_the_workflow_agent() {
    each_case("workflow-agent-choice", |case| {
        let config: Option<AppConfigWorkflows> = case.argument(0);
        case.assert_returns(&workflow_agent_choice(config.as_ref()));
    });
    each_case("workflow-agent-setup-gap", |case| {
        let (choice, agents): (Value, Vec<AgentDetectionInfo>) =
            (case.argument(0), case.argument(1));
        let text = |key: &str| choice[key].as_str().map(str::to_owned);
        let choice = WorkflowAgentChoice {
            agent: text("agent"),
            model: text("model"),
            effort: None,
        };
        case.assert_returns(&workflow_agent_setup_gap(&agents, &choice));
    });
    each_case("awaits-first-agent", |case| {
        case.assert_returns(&awaits_first_agent(&case.argument(0), case.argument(1)));
    });
}

#[test]
fn has_the_same_prompts() {
    assert_constant(
        "workflow-prompts",
        &(
            DEFAULT_WORKFLOW_AGENT_PROMPT,
            WORKFLOW_ROUTE_RULE,
            WORKFLOW_ROUTE_RULE_FOR_TOOLS,
        ),
    );
    each_case("workflow-prompt-template", |case| {
        case.assert_returns(&workflow_agent_prompt_template(text(case, 0).as_deref()));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Move {
    state: OrUnknown<WorkflowState>,
    origin: WorkflowMoveOrigin,
    from_role: Option<SwimlaneRole>,
    to_role: Option<SwimlaneRole>,
    mover_is_task_agent: bool,
    task_stopped: bool,
}

/// `isMoveByAPerson`, which another crate ports.
fn is_move_by_a_person(origin: TaskMoveRecordOrigin) -> bool {
    matches!(
        origin,
        TaskMoveRecordOrigin::Renderer | TaskMoveRecordOrigin::Mobile
    )
}

#[test]
fn locks_a_running_workflow() {
    each_case("workflow-move-refusal", |case| {
        let (task_move, to_swimlane_id): (Move, String) = (case.argument(0), case.argument(1));
        let check = WorkflowMoveCheck {
            display_id: 12.into(),
            workflow_title: "Two boards",
            workflow_state: task_move.state,
            origin: task_move.origin,
            from_swimlane_id: "a",
            from_role: task_move.from_role,
            to_swimlane_id: &to_swimlane_id,
            to_role: task_move.to_role,
            mover_is_task_agent: task_move.mover_is_task_agent,
            task_stopped: task_move.task_stopped,
        };
        let refusal = workflow_move_refusal(&check, is_move_by_a_person);
        case.assert_returns(&refusal.map(|refusal| refusal.english()));
    });
    each_case("stopped-on-board", |case| {
        case.assert_returns(&is_stopped_on_board(BoardStopFacts {
            column_role: case.argument(0),
            session_status: case.argument(1),
            activity: case.argument(2),
            starting: case.argument(3),
        }));
    });
}

#[test]
fn refuses_in_the_same_words() {
    use refusals::*;
    let (one, two, three, four) = ("One", "Two", "Three", "Four");
    let texts: [(&str, Text); 35] = [
        ("cannotWait", cannot_wait(one)),
        ("noBlockerCandidates", no_blocker_candidates()),
        ("blockerDone", blocker_done(one)),
        ("cannotJoinDone", cannot_join_done(one)),
        ("inAnotherWorkflow", in_another_workflow(one)),
        ("selfLink", self_link()),
        ("alreadyWaits", already_waits(one, two)),
        ("loop", closes_loop()),
        ("unlinkChangesNothing", unlink_done_changes_nothing(one)),
        ("unlinkChangesNothing", unlink_started_changes_nothing(one)),
        ("doneStays", done_stays(one)),
        ("routeEmpty", route_empty()),
        ("stepReached", step_reached(one, two)),
        ("boardWait", board_wait(one)),
        ("waitSkipped", wait_skipped(one)),
        ("waitInSkip", wait_in_skip(one)),
        ("waitEnds", wait_ends(one, two)),
        ("waitOffRoute", wait_off_route(one, two, three, four)),
        ("planPassed", plan_passed(one, two)),
        ("planDone", plan_done(one)),
        ("planStepPassed", plan_step_passed(one)),
        ("planStepFollows", plan_step_follows(one)),
        ("waitPlanStepAutomatic", wait_plan_step_automatic(one)),
        ("planApprovalValue", plan_approval_value()),
        ("planApprovalPerTask", plan_approval_per_task()),
        ("notInWorkflow", not_in_workflow(one)),
        ("agentWorking", agent_working()),
        ("locked", locked(one, two)),
        ("toDoNeedsRemove", to_do_needs_remove(one, two)),
        ("pauseToMove", pause_to_move()),
        ("pausedForAgents", paused_for_agents(one, two)),
        ("hiddenBoard", hidden_board(one, two)),
        ("noTaskHold", no_task_hold(one, two)),
        ("removeFirst", remove_first(one, two)),
        ("notFound", not_found(one)),
    ];
    assert_constant(
        "workflow-refusals",
        &texts.map(|(name, text)| (name, text.english())).to_vec(),
    );
    each_case("workflow-task-label", |case| {
        case.assert_returns(&workflow_task_label(
            case.argument(0),
            &case.argument::<String>(1),
        ));
    });
}

fn asked_and_board_waits() -> (Vec<String>, HashSet<String>) {
    (
        ["work", "test", "a"].map(str::to_owned).to_vec(),
        ["test", "review"].map(str::to_owned).into(),
    )
}

#[test]
fn follows_a_route() {
    let (asked, board) = asked_and_board_waits();
    let waits = RouteStepWaits {
        asked: &asked,
        board: &board,
    };
    let id = |column: Option<&Swimlane>| column.map(|column| column.id.clone());
    each_case("route-columns", |case| {
        let (columns, fields): (Vec<Swimlane>, RouteFields) = (case.argument(0), case.argument(1));
        let route = Route::from(&fields);
        let on_route: Vec<_> = route_columns(&columns, route)
            .iter()
            .map(|column| &column.id)
            .collect();
        let next: Vec<_> = columns
            .iter()
            .map(|column| column.id.as_str())
            .chain(["gone"])
            .map(|current| id(next_on_route(&columns, route, current)))
            .collect();
        let is_on: Vec<_> = columns
            .iter()
            .map(|column| is_on_route(&columns, route, &column.id))
            .collect();
        case.assert_returns(&json!({
            "columns": on_route,
            "start": id(start_column(&columns, route)),
            "next": next,
            "on": is_on,
            "planned": planned_route_steps(&columns, route, None),
            "waiting": planned_route_steps(&columns, route, Some(waits)),
        }));
    });
    each_case("board-columns", |case| {
        let columns: Vec<Swimlane> = case.argument(0);
        let candidates: Vec<_> = route_candidates(&columns)
            .iter()
            .map(|column| &column.id)
            .collect();
        let is_forward = |target| {
            let from = columns.iter();
            from.map(|from| is_forward_of(target, from.position))
                .collect::<Vec<_>>()
        };
        case.assert_returns(&json!({
            "candidates": candidates,
            "ends": board_ends(&columns),
            "forward": columns.iter().map(is_forward).collect::<Vec<_>>(),
        }));
    });
}

#[test]
fn draws_a_tasks_steps() {
    let (asked, board) = asked_and_board_waits();
    let waits = RouteStepWaits {
        asked: &asked,
        board: &board,
    };
    let finished_at: HashMap<String, String> = [
        ("plan", "2026-08-01T01:00:00.000Z"),
        ("review", "2026-08-01T02:00:00.000Z"),
    ]
    .map(|(id, at)| (id.to_owned(), at.to_owned()))
    .into();
    each_case("route-steps", |case| {
        let (columns, task): (Vec<Swimlane>, Task) = (case.argument(0), case.argument(1));
        case.assert_returns(&json!({
            "place": task_place(&columns, &task),
            "bare": route_steps(&columns, &task, &HashMap::new(), None),
            "steps": route_steps(&columns, &task, &finished_at, Some(waits)),
        }));
    });
}

/// The route through a route's own columns goes through the same ones.
#[test]
fn makes_a_route_of_columns() {
    each_case("route-from-columns", |case| {
        let (columns, included): (Vec<Swimlane>, Vec<String>) =
            (case.argument(0), case.argument(1));
        let fields = route_from_columns(&columns, &included);
        case.assert_returns(&fields);
        if let Some(fields) = fields {
            let ids = |fields: &RouteFields| -> Vec<String> {
                route_columns(&columns, fields.into())
                    .iter()
                    .map(|column| column.id.clone())
                    .collect()
            };
            assert_eq!(route_from_columns(&columns, &ids(&fields)), Some(fields));
        }
    });
}

#[test]
fn reads_run_settings() {
    assert_constant(
        "run-setting-lists",
        &(TaskRunMode::ALL, permission_modes(), default_run_settings()),
    );
    each_case("read-run-settings", |case| {
        let settings = read_run_settings(&case.argument(0));
        case.assert_returns(&(&settings, has_run_settings(&settings)));
    });
}

#[test]
fn shows_a_workflows_state() {
    each_case("workflow-shown-state", |case| {
        let summary: WorkflowSummary = case.argument(0);
        case.assert_returns(&(
            workflow_shown_state(&summary),
            is_shown_paused_by_tasks(&summary),
            resume_tip_subject(&summary),
        ));
    });
    each_case("waiting-label", |case| {
        let waiting = waiting_label(&case.argument::<Vec<String>>(0), case.argument(1));
        case.assert_returns(&(waiting.label.english(), waiting.paused));
    });
}
