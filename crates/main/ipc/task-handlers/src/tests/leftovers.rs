//! `fixtures/record/leftovers.ts`

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeRemovalCaller;
use kangentic_ipc_task_lifecycle::cleanup::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET,
};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::LeftoverStopOutcome;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::sendable::{app as fake, set_app};
use super::windows::typed;
use super::world::{FakeApp, World};
use crate::leftover_processes::{
    DoneWorktreeRemovals, LeftoverProcessMessages, LeftoverProcessParts, OnLateOutcome,
    ReportedProcesses,
};

struct FakeProcesses {
    fake: Rc<FakeApp>,
    late: RefCell<Vec<Option<OnLateOutcome>>>,
}

impl ReportedProcesses for FakeProcesses {
    fn stop(
        &self,
        process: &ProcessIdentity,
        on_late: OnLateOutcome,
    ) -> LocalBoxFuture<'static, LeftoverStopOutcome> {
        self.late.borrow_mut().push(Some(on_late));
        let stopped = self
            .fake
            .later("stop", json!([process.pid, process.start_key]));
        Box::pin(async move { typed(stopped.await.unwrap()) })
    }

    fn check(&self, processes: Vec<ProcessIdentity>) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        let processes: Vec<_> = processes
            .iter()
            .map(|process| json!({ "pid": process.pid, "startKey": process.start_key }))
            .collect();
        let checked = self.fake.later("check", json!([processes]));
        Box::pin(async move { typed(checked.await.unwrap()) })
    }
}

impl DoneWorktreeRemovals for FakeApp {
    fn retry(
        &self,
        project_path: Option<String>,
        task_id: String,
        caller: WorktreeRemovalCaller,
    ) -> LocalBoxFuture<'static, ()> {
        let removed = self.later("retry", json!([project_path, task_id, caller.as_str()]));
        Box::pin(async move { drop(removed.await) })
    }
}

/// Writes each event down.
struct Usage;

impl UsageEvents for Usage {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        fake().bench.log(json!(["track", name, props]));
    }

    fn client_id(&self) -> Option<String> {
        unreachable!()
    }
}

struct App {
    reports: Rc<LeftoverProcessReports>,
    processes: Rc<FakeProcesses>,
    messages: Rc<LeftoverProcessMessages>,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    set_app(&fake);
    let reports = LeftoverProcessReports::new(
        bench.timers.clone(),
        bench.clone(),
        fake.clone(),
        REPORT_QUIET,
        REPORT_MAX_WAIT,
    );
    let processes = Rc::new(FakeProcesses {
        fake: fake.clone(),
        late: RefCell::default(),
    });
    let window = fake.clone();
    let messages = LeftoverProcessMessages::new(LeftoverProcessParts {
        reports: reports.clone(),
        processes: processes.clone(),
        removals: fake,
        settled: Rc::new(move |settled| {
            window.tell("send", json!(["leftoverProcesses:stopSettled", settled]))
        }),
        usage: Arc::new(Usage),
        background: bench.clone(),
    });
    App {
        reports,
        processes,
        messages: Rc::new(messages),
    }
}

fn check(app: &App, process_ids: Value) -> Answer {
    let messages = app.messages.clone();
    Answer::later(async move { Ok(json!(messages.check(&process_ids).await)) })
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "add" => {
            let entries: Vec<LeftoverEntry> = values.get(0);
            let project_path: Option<String> = values.get(2);
            let nobody = Rc::new(|_: &_| Ok(()));
            app.reports.add(
                nobody,
                &entries,
                &HashMap::new(),
                values.get(1),
                project_path.as_deref(),
            );
        }
        "stop" => {
            let (messages, process_id) = (app.messages.clone(), values.get::<Value>(0));
            return Answer::later(async move { Ok(json!(messages.stop(&process_id).await)) });
        }
        "check" => return check(app, values.get(0)),
        "check-many" => {
            let unknown = (0..values.get::<usize>(0)).map(|index| json!(format!("x{index}")));
            return check(app, unknown.chain([values.get(1)]).collect());
        }
        "check-numbers" => {
            let numbers = (0..values.get::<usize>(0)).map(Value::from);
            return check(app, numbers.chain([values.get(1)]).collect());
        }
        "late" => {
            let on_late = app.processes.late.borrow_mut()[values.get::<usize>(0)].take();
            on_late.unwrap()(values.get(1));
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn stops_what_a_task_left_running() {
    replay("leftovers", app, call);
}
