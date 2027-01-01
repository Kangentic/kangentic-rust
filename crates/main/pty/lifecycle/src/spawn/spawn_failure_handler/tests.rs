use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::SpawnSessionInput;
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::Platform;
use crate::agent_parser::AgentParser;
use crate::spawn::start_error::{HostRequestCause, StartError, TimeoutFacts};
use crate::testing::clock::ManualClock;
use crate::testing::disk::MemoryDisk;
use crate::testing::failures::{Answers, Failure, FakeLaunches, failure_reports};
use crate::testing::host::{FakeHost, FakeSessions};
use crate::testing::log::StoryLog;
use crate::testing::rows::FakeRows;

struct PlainAgent;

impl AgentParser for PlainAgent {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attempt {
    input: Value,
    #[serde(default)]
    has_agent: bool,
    shell: Option<String>,
    shell_exe: Option<String>,
    #[serde(default)]
    previous_scrollback: String,
    remote_step: Option<String>,
}

fn input_of(recorded: Value) -> SpawnSessionInput {
    let mut input = json!({
        "taskId": "task-0001-long", "projectId": "project-1", "command": "agent", "cwd": "/project", "startPath": "board",
    });
    let Value::Object(fields) = recorded else {
        panic!("an input is an object")
    };
    input.as_object_mut().unwrap().extend(fields);
    serde_json::from_value(input).unwrap()
}

#[test]
fn leaves_what_the_original_leaves_after_a_failed_start() {
    fails_as_recorded("spawn-failure");
}

/// The report says how long before the old terminal was told to end. Without that, one whose end was lost looks like one
/// that nobody ever ended.
#[test]
fn a_start_refused_beside_a_terminal_that_was_let_go_of_says_what_that_one_was_sent() {
    fails_as_recorded("newer/spawn-failure-let-go");
}

fn fails_as_recorded(recording: &str) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording) {
        let answers: Answers = case.argument(2);
        let error = StartError {
            host_request: answers.host_request(),
            ..case.argument::<Failure>(0).start_error()
        };
        let attempt: Attempt = case.argument(1);
        let input = input_of(attempt.input);
        let shell = attempt.shell.unwrap_or_else(|| "pwsh".to_owned());
        let effective_cwd = input.remote.as_ref().map_or("/home", |remote| &remote.cwd);

        let log = StoryLog::default();
        let (reports, outside) = failure_reports(&log, answers, Platform::Windows);
        let (_, timers) = ManualClock::with_timers_from(1_700_000_000_000);
        let rows = FakeRows::new(&log);
        let host = FakeHost::new(&log);
        let sessions = FakeSessions::new(&log);
        let request = SpawnRequest {
            input: input.clone(),
            agent: attempt
                .has_agent
                .then(|| Rc::new(PlainAgent) as Rc<dyn AgentParser>),
        };
        let row = log.with_warnings(|| {
            handle_spawn_failure(
                &SpawnFailure {
                    error,
                    previous_scrollback: attempt.previous_scrollback,
                },
                &SpawnAttempt {
                    id: "session-0001",
                    request: &request,
                    shell: &shell,
                    shell_exe: attempt.shell_exe.as_deref().unwrap_or(&shell),
                    effective_cwd,
                    remote_step: attempt.remote_step.as_deref().map(|step| match step {
                        "register" => RemoteSpawnStep::Register,
                        _ => RemoteSpawnStep::Spawn,
                    }),
                },
                SpawnFailureContext {
                    rows: &rows,
                    host: &host,
                    sessions: &sessions,
                    reports: &reports,
                    files: &MemoryDisk::new(case.files()),
                    timers: &timers,
                },
            )
        });
        let mut calls = log.take();
        calls.push(outside.built());
        case.assert_returns(&json!({ "id": row.id(), "calls": calls }));
    }
}

/// A request that ran out of time, whose late answer is known when the test says so.
struct Late(RefCell<Option<Tags>>);

impl TimeoutFacts for Late {
    fn request_tags(&self) -> Tags {
        Tags::from([("exec_queue".to_owned(), "at_send".to_owned())])
    }

    fn settled_tags(&self) -> Option<LocalBoxFuture<'static, Tags>> {
        let settled = self.0.borrow_mut().take()?;
        Some(Box::pin(async { settled }))
    }
}

/// "sends a timeout once its outcome is known, with what the late answer adds" of `pty-spawn.test.ts`.
#[test]
fn a_timeout_is_reported_with_its_outcome() {
    let log = StoryLog::default();
    let (mut reports, outside) = failure_reports(&log, Answers::default(), Platform::Linux);
    let launches = Rc::new(FakeLaunches {
        log: log.clone(),
        answers: Answers::default(),
        held: RefCell::default(),
    });
    reports.launches = launches.clone();
    let settled = Tags::from([("exec_queue".to_owned(), "answered".to_owned())]);
    let error = StartError {
        host_request: Some(HostRequestCause::Timeout(Some(Rc::new(Late(
            RefCell::new(Some(settled)),
        ))))),
        ..RemoteError::named("PtyHostTimeoutError", "no answer").into()
    };
    let diagnostic = diagnose_spawn_failure(&error, "/bin/sh", "/", false, &MemoryDisk::default());
    record_spawn_failure(&diagnostic, "/bin/sh", Tags::new(), None, &error, &reports);
    assert_eq!(
        outside.built(),
        json!(["built"]),
        "nothing is sent before the outcome"
    );

    launches.settle();
    assert_eq!(
        outside.built(),
        json!(["built", ["PtyHostTimeoutError", "no answer"]])
    );
    assert_eq!(outside.last_tags()["exec_queue"], "answered");
}
