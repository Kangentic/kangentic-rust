//! What a clean-up that failed reports: `recordings/reaps.ts`.

use std::collections::HashMap;
use std::rc::Rc;

use kangentic_agent_common::Platform;
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_host::scheduling_gap::{GapMark, SchedulingGap};
use kangentic_pty_output::process_tag::reap::ReapPass;
use kangentic_pty_output::process_tag::scan::ToolFailureCause;
use kangentic_remote_link::error::RemoteError;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::reports::task_reap::{
    LaterReapOutcome, TaskReapCaller, TaskReapFailure, TaskReapFailureSettlement,
    TaskReapFailureToSettle, TaskReapReport, TaskReapReportHold, TaskReapReporter, TaskReapStage,
    hold_outcome_after_reap,
};
use crate::testing::FakeMain;
use crate::testing::outside::{FakeOutside, Step};

/// `HeldTaskReapReport` of the recordings.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recorded {
    stage: String,
    code: String,
    caller: String,
    load_error: Option<String>,
    pass: Option<String>,
    cause: Option<String>,
    host_gap: Option<SchedulingGap>,
    #[serde(default)]
    retried: bool,
}

impl From<Recorded> for TaskReapReport {
    fn from(report: Recorded) -> Self {
        Self {
            stage: TaskReapStage::from_text(&report.stage).unwrap(),
            code: TaskReapFailure::from_text(&report.code).unwrap(),
            caller: TaskReapCaller::from_text(&report.caller).unwrap(),
            load_error: report.load_error,
            pass: report.pass.map(|word| match word.as_str() {
                "first" => ReapPass::First,
                "second" => ReapPass::Second,
                _ => ReapPass::Last,
            }),
            cause: report.cause.map(|word| match word.as_str() {
                "timeout" => ToolFailureCause::Timeout,
                "spawn_error" => ToolFailureCause::SpawnError,
                "exit_code" => ToolFailureCause::ExitCode,
                _ => ToolFailureCause::Signal,
            }),
            host_gap: report.host_gap,
            retried: report.retried,
        }
    }
}

struct Player {
    fake: FakeMain,
    outside: FakeOutside,
    reporter: Rc<TaskReapReporter>,
    holds: HashMap<String, Rc<TaskReapReportHold>>,
}

impl Player {
    fn hold_of(&mut self, name: Option<String>) -> Option<Rc<TaskReapReportHold>> {
        let hold = self.holds.entry(name?);
        Some(
            hold.or_insert_with(|| TaskReapReportHold::new(self.reporter.clone()))
                .clone(),
        )
    }

    fn take(&mut self, step: &Step) {
        let report = || TaskReapReport::from(step.get::<Recorded>(1));
        match step.name() {
            "report" => self.reporter.report(&report(), step.get(2)),
            "held" => {
                let hold = self.hold_of(step.get(2));
                self.reporter.report_or_hold(report(), hold.as_deref());
            }
            "fails" => {
                let failure = TaskReapFailureToSettle {
                    report: report(),
                    hold: self.hold_of(step.get(2)),
                    host_gap_mark: GapMark {
                        host_run: Some(1),
                        seen: 0,
                    },
                    may_retry: step.get(3),
                };
                let (reporter, log) = (self.reporter.clone(), self.fake.log.clone());
                self.fake.main().spawn(async move {
                    let settlement = match reporter.settle(failure).await {
                        TaskReapFailureSettlement::Retry => "retry",
                        TaskReapFailureSettlement::Counted => "counted",
                        TaskReapFailureSettlement::Reported => "reported",
                    };
                    log.note(json!(["settled", settlement]));
                });
            }
            "ends" => {
                let outcome = LaterReapOutcome::from_text(step.text(2)).unwrap();
                self.hold_of(step.get(1)).unwrap().settle(outcome);
            }
            "wait" => self.fake.advance(step.get(1)),
            _ => assert!(self.outside.take_step(step), "no step {}", step.name()),
        }
    }

    fn play(mut self, steps: &[Step]) -> Vec<Value> {
        let log = self.fake.log.clone();
        log.with_lines(|| {
            for step in steps {
                self.take(step);
                self.fake.advance(0);
            }
            self.fake.advance(10_000);
        });
        log.take()
    }
}

#[test]
fn a_clean_up_that_failed_is_reported_as_the_original_does() {
    for case in super::load("task-reap-stories") {
        let fake = FakeMain::new();
        let outside = FakeOutside::new(&fake);
        let (errors, usage, gap) = (outside.errors(), outside.usage(), outside.gap());
        let player = Player {
            reporter: TaskReapReporter::new(fake.main(), errors, usage, gap, Platform::Windows),
            fake,
            outside,
            holds: HashMap::new(),
        };
        case.assert_returns(&player.play(&case.argument::<Vec<Step>>(0)));
    }
}

#[test]
fn the_words_of_a_clean_up() {
    let outcomes = [(false, true), (false, false), (true, true), (true, false)].map(
        |(is_later, is_finished)| {
            hold_outcome_after_reap(is_later, is_finished)
                .map_or("reap_later", |outcome| outcome.as_str())
        },
    );
    let failures = [
        HostRequestError::timeout("reap"),
        HostRequestError::exited(),
        RemoteError::new("no").into(),
    ];
    for case in super::load("task-reap-words") {
        case.assert_returns(&json!([
            outcomes,
            failures.each_ref().map(TaskReapFailure::from)
        ]));
    }
}
