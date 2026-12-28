//! The runs of automations, and what the workflow engine did for a task.

use kangentic_database::DatabaseKind::Project;
use kangentic_db_repositories::{
    AUTOMATION_RUN_RETENTION, AUTOMATION_RUNS_LISTED, AutomationRunRepository, ColumnStopCause,
    RunAutomation, RunConditionAnswer, RunFinalLineAnswer, StartRunInput, TASK_RUNS_LISTED,
    WORKFLOW_RUNS_KEPT_AFTER_DONE_MS, WorkflowStepCheck, WorkflowTask, workflow_keeps_runs,
};
use kangentic_port_fixtures::load;
use kangentic_shared_types::{AutomationRunStatus, Number};
use serde::Deserialize;
use serde_json::json;

use crate::harness::{CRATE, answer, replay};

#[derive(Deserialize)]
struct Automation {
    id: String,
    name: String,
    r#type: String,
    swimlane_id: String,
    trigger: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    met: bool,
    reason: Option<String>,
    call_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    id: String,
    automation: Automation,
    task_id: String,
    condition: Option<Answer>,
    final_line: Option<Answer>,
    background_call_id: Option<String>,
}

impl Start {
    fn as_input(&self) -> StartRunInput<'_> {
        StartRunInput {
            id: &self.id,
            automation: RunAutomation {
                id: &self.automation.id,
                name: &self.automation.name,
                kind: &self.automation.r#type,
                swimlane_id: &self.automation.swimlane_id,
                trigger: &self.automation.trigger,
            },
            task_id: &self.task_id,
            condition: self.condition.as_ref().map(|condition| RunConditionAnswer {
                met: condition.met,
                reason: condition.reason.as_deref(),
                call_id: condition.call_id.as_deref(),
            }),
            final_line: self.final_line.as_ref().map(|line| RunFinalLineAnswer {
                met: line.met,
                reason: line.reason.as_deref().unwrap(),
            }),
            background_call_id: self.background_call_id.as_deref(),
        }
    }
}

/// The fields of every write the engine makes, which the original takes as one object.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Engine {
    task_id: String,
    swimlane_id: String,
    #[serde(default)]
    workflow_id: String,
    met: Option<bool>,
    reason: Option<String>,
    detail: Option<String>,
    background_call_id: Option<String>,
    unjudged_status: Option<AutomationRunStatus>,
    status: Option<AutomationRunStatus>,
    counted_nudges: Option<Number>,
    cause: Option<String>,
    at: Option<String>,
}

impl Engine {
    fn task(&self) -> WorkflowTask<'_> {
        WorkflowTask {
            task_id: &self.task_id,
            swimlane_id: &self.swimlane_id,
            workflow_id: &self.workflow_id,
        }
    }

    fn reason(&self) -> &str {
        self.reason.as_deref().unwrap()
    }

    fn detail(&self) -> &str {
        self.detail.as_deref().unwrap()
    }
}

#[test]
fn automation_runs() {
    replay("automation-runs", Project, |world, method, values| {
        let runs = AutomationRunRepository::new(&world.connection, &world.stamps);
        let text = |index| values.text(index);
        let since = |index| values.optional_text(index);
        let start = || values.get::<Start>(0);
        let engine = || values.get::<Engine>(0);
        match method {
            "start" => answer(runs.start(&start().as_input())),
            "finish" => {
                let attempts = values
                    .get::<Option<Number>>(3)
                    .unwrap_or_else(|| 1_i64.into());
                answer(runs.finish(&text(0), values.get(1), since(2).as_deref(), attempts))
            }
            "updateDetail" => answer(runs.update_detail(&text(0), &text(1))),
            "reviseOutcome" => answer(runs.revise_outcome(&text(0), values.get(1), &text(2))),
            "recordSkipped" => answer(runs.record_skipped(&start().as_input(), &text(1))),
            "recordDeliveredByCaller" => {
                answer(runs.record_delivered_by_caller(&start().as_input(), &text(1)))
            }
            "recordWorkflowStep" => {
                let engine = engine();
                let check = WorkflowStepCheck {
                    met: engine.met,
                    reason: engine.reason.as_deref(),
                    detail: engine.detail(),
                    background_call_id: engine.background_call_id.as_deref(),
                    unjudged_status: engine.unjudged_status,
                };
                answer(runs.record_workflow_step(engine.task(), &check))
            }
            "hasWorkflowStepSince" => {
                answer(runs.has_workflow_step_since(&text(0), &text(1), &text(2)))
            }
            "hasWorkflowStepDetailSince" => answer(runs.has_workflow_step_detail_since(
                &text(0),
                &text(1),
                since(2).as_deref(),
                &text(3),
            )),
            "recordWorkflowRecovery" => {
                let engine = engine();
                let status = engine.status.unwrap();
                answer(runs.record_workflow_recovery(engine.task(), status, engine.detail()))
            }
            "recordWorkflowInterrupt" => {
                let engine = engine();
                answer(runs.record_workflow_interrupt(engine.task(), engine.detail()))
            }
            "recordWorkflowStall" => {
                let engine = engine();
                let nudges = engine.counted_nudges.unwrap();
                answer(runs.record_workflow_stall(engine.task(), engine.reason(), nudges))
            }
            "recordWorkflowWaiting" => {
                let engine = engine();
                answer(runs.record_workflow_waiting(engine.task(), engine.reason()))
            }
            "recordColumnStop" => {
                let engine = engine();
                let cause = match engine.cause.as_deref().unwrap() {
                    "spent-row" => ColumnStopCause::SpentRow,
                    _ => ColumnStopCause::Reply,
                };
                answer(runs.record_column_stop(
                    &engine.task_id,
                    &engine.swimlane_id,
                    cause,
                    engine.reason(),
                    engine.background_call_id.as_deref(),
                ))
            }
            "recordColumnStopCleared" => {
                let engine = engine();
                answer(runs.record_column_stop_cleared(
                    &engine.task_id,
                    &engine.swimlane_id,
                    engine.reason(),
                    engine.background_call_id.as_deref(),
                ))
            }
            "columnStop" => answer(runs.column_stop(&text(0), &text(1), since(2).as_deref())),
            "recordWorkflowRecoveryStart" => {
                let engine = engine();
                let (at, detail) = (engine.at.as_deref(), engine.detail.as_deref());
                answer(runs.record_workflow_recovery_start(engine.task(), at, detail))
            }
            "latestWorkflowRecoveryBoundaryAt" => answer(
                runs.latest_workflow_recovery_boundary_at(&text(0), &text(1), since(2).as_deref()),
            ),
            "latestWorkflowWaitingAt" => {
                answer(runs.latest_workflow_waiting_at(&text(0), &text(1), since(2).as_deref()))
            }
            "isWaitingOnUser" => {
                answer(runs.is_waiting_on_user(&text(0), &text(1), since(2).as_deref()))
            }
            "workflowRecoverySince" => {
                answer(runs.workflow_recovery_since(&text(0), &text(1), since(2).as_deref()))
            }
            "listStalledTasks" => {
                // The original's answer is a `Map`, which the recorder writes as pairs.
                let stalled = runs.list_stalled_tasks();
                answer(stalled.map(|stalled| stalled.into_iter().collect::<Vec<_>>()))
            }
            "isStalled" => answer(runs.is_stalled(&text(0))),
            "hasRunSince" => answer(runs.has_run_since(&text(0), &text(1), since(2).as_deref())),
            "hasEnterRunSince" => {
                answer(runs.has_enter_run_since(&text(0), &text(1), since(2).as_deref()))
            }
            "hasSkipSince" => {
                answer(runs.has_skip_since(&text(0), &text(1), since(2).as_deref(), &text(3)))
            }
            "countRuns" => answer(runs.count_runs(&text(0), &text(1))),
            "listForTask" => answer(runs.list_for_task(
                &text(0),
                values.get::<Option<u32>>(1).unwrap_or(TASK_RUNS_LISTED),
            )),
            "listForAutomation" => answer(
                runs.list_for_automation(
                    &text(0),
                    values
                        .get::<Option<u32>>(1)
                        .unwrap_or(AUTOMATION_RUNS_LISTED),
                ),
            ),
            "listedByDefault" => answer(runs.list_for_task("a", TASK_RUNS_LISTED).and_then(
                |of_task| {
                    let of_automation = runs.list_for_automation("auto", AUTOMATION_RUNS_LISTED)?;
                    Ok([of_task.len(), of_automation.len()])
                },
            )),
            "markStaleRunsInterrupted" => answer(runs.mark_stale_runs_interrupted(&text(0))),
            "pruneTo" => {
                let limit = values
                    .get::<Option<u32>>(0)
                    .unwrap_or(AUTOMATION_RUN_RETENTION);
                let keep = values.get::<Option<Vec<String>>>(1).unwrap_or_default();
                answer(runs.prune_to(limit, &keep))
            }
            "workflowIdsKeepingRuns" => {
                let elsewhere: Vec<String> = values.get(1);
                answer(
                    runs.workflow_ids_keeping_runs(values.get(0), |home, workflow| {
                        elsewhere.contains(&format!("{home}/{workflow}"))
                    }),
                )
            }
            other => panic!("{other}"),
        }
    });
}

#[test]
fn how_long_runs_are_kept() {
    for case in load(CRATE, "workflow-keeps-runs") {
        let finished_at: Option<String> = case.argument(1);
        // The recording's largest time is written as a float.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of milliseconds"
        )]
        let now = case.argument::<f64>(2) as i64;
        case.assert_returns(&workflow_keeps_runs(
            &case.argument::<String>(0),
            finished_at.as_deref(),
            now,
        ));
    }
    for case in load(CRATE, "automation-run-limits") {
        case.assert_returns(&json!([
            AUTOMATION_RUN_RETENTION,
            WORKFLOW_RUNS_KEPT_AFTER_DONE_MS
        ]));
    }
}
