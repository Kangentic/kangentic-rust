use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_shared_types::{Number, SessionStatus, SessionUsagePatch, SpawnSessionInput};
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::Platform;
use crate::agent_parser::AgentParser;
use crate::pty_handle::PtyHandle;
use crate::session_host::PtyExit;
use crate::session_row::{Grid, SessionRow};
use crate::spawn::spawn_failure_handler::SpawnRequest;
use crate::spawn::start_error::{LiveRefusal, LiveRefusalOutcome, OldKill, SpawnFailure};
use crate::testing::failures::Failure;
use crate::testing::main_thread::FakeMain;
use crate::testing::pty::FakePty;
use crate::testing::read_steps;
use crate::testing::rows::FakeRow;
use crate::testing::spawn_flow::{FlowStory, FullAgent, Outcome, PlainAgent, model};
use crate::testing::text::{expand, fold_all};

const ID: &str = "session-0001";

/// A row that is there before the start.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Seed {
    id: String,
    status: SessionStatus,
    #[serde(default)]
    started_at: String,
    project_id: Option<String>,
    pty: Option<u64>,
    label: Option<String>,
    named_by_user: Option<bool>,
    #[serde(default)]
    attached: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Started {
    Terminal(u64),
    Failed(FailedStart),
}

#[derive(Deserialize)]
struct FailedStart {
    #[serde(flatten)]
    failure: Failure,
    #[serde(rename = "previousScrollback", default)]
    previous_scrollback: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settled {
    outcome: LiveRefusalOutcome,
    ran_for_ms: i64,
    old_kill: Option<OldKill>,
    live_session_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Advance(u64),
    Exit(u64, i64, Option<i64>),
    Status(String, SessionStatus),
    Intentional(String),
    Override(String, i64),
    LoosePty(String),
    OtherPty(String, u64),
    RemoveAtExit(String),
    Usage,
    Drop(String),
}

/// `Story` of the recordings.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Story {
    input: Value,
    agent: Option<String>,
    #[serde(default)]
    rows: Vec<Seed>,
    shell: Option<String>,
    pending_resize: Option<Grid>,
    inherited: Option<Grid>,
    restored: Option<Grid>,
    cancelled_from: Option<usize>,
    register: Option<Failure>,
    #[serde(default)]
    no_relay: bool,
    starts: Option<VecDeque<Started>>,
    settled: Option<Settled>,
    #[serde(default)]
    held: Vec<String>,
    scrollback: Option<String>,
    branch: Option<String>,
    #[serde(default)]
    pull_request: bool,
    rejoin: Option<u64>,
    opening_text: Option<String>,
    #[serde(default)]
    paused_at_end: bool,
    #[serde(default)]
    steps: Vec<Vec<Value>>,
}

/// A terminal that a host kept running, with nothing known of how its agent was started.
fn taken_back(number: u64, fakes: &FlowStory) -> RejoinSpawn {
    RejoinSpawn {
        pty: FakePty::logged(number, &fakes.log),
        opening_text: None,
        carried: None,
    }
}

fn input_of(given: &Value) -> SpawnSessionInput {
    let mut input = json!({
        "id": ID, "taskId": "task-0001", "projectId": "project-1", "cwd": "/project", "startPath": "board",
        "command": "claude --resume abc",
    });
    let fields = input.as_object_mut().unwrap();
    fields.extend(given.as_object().unwrap().clone());
    let command = expand(fields["command"].as_str().unwrap());
    fields.insert("command".to_owned(), json!(command));
    serde_json::from_value(input).unwrap()
}

fn seed_rows(fakes: &FlowStory, seeds: Vec<Seed>) -> Vec<Rc<FakeRow>> {
    let seeded: Vec<Rc<FakeRow>> = seeds
        .into_iter()
        .map(|seed| {
            let log = fakes.log.clone();
            let id = seed.id.clone();
            let attachment = seed.attached.then(|| {
                Box::new(move || log.push(json!(["agent.dispose", id]))) as Box<dyn FnOnce()>
            });
            let pty = seed
                .pty
                .map(|number| FakePty::logged(number, &fakes.log) as Rc<dyn PtyHandle>);
            Rc::new(FakeRow {
                task_id: "task-0001".to_owned(),
                project_id: seed.project_id.unwrap_or_else(|| "project-1".to_owned()),
                started_at: seed.started_at,
                pty: RefCell::new(pty),
                attachment: RefCell::new(attachment),
                label: seed.label,
                is_named_by_user: seed.named_by_user,
                ..FakeRow::new(&seed.id, seed.status)
            })
        })
        .collect();
    for row in &seeded {
        fakes.rows.put(row.clone());
    }
    seeded
}

fn answer_of(outcome: &Outcome) -> Value {
    match outcome {
        Ok(row) => json!(row.id()),
        Err(error) => {
            let agent_name = match error {
                SpawnError::Refused(refusal) => refusal.agent_name.clone(),
                _ => None,
            };
            json!({ "name": error.name(), "message": error.to_string(), "agentName": agent_name })
        }
    }
}

fn take_step(fakes: &FlowStory, step: Step, agent: Option<&FullAgent>) {
    let find = |id: &str| fakes.rows.find(id).unwrap();
    match step {
        Step::Advance(milliseconds) => fakes.main.advance(milliseconds),
        Step::Exit(pty, exit_code, signal) => fakes.host.exit(pty, PtyExit { exit_code, signal }),
        Step::Status(id, status) => find(&id).set_status(status),
        Step::Intentional(id) => find(&id).is_intentional_exit.set(true),
        Step::Override(id, exit_code) => find(&id).override_exit_code.set(Some(exit_code)),
        Step::LoosePty(id) => find(&id).clear_pty(),
        Step::OtherPty(id, number) => {
            *find(&id).pty.borrow_mut() = Some(FakePty::logged(number, &fakes.log));
        }
        Step::RemoveAtExit(id) => find(&id).remove_from_host_at_exit(),
        Step::Usage => {
            for context in agent.into_iter().flat_map(|agent| agent.contexts.take()) {
                (context.apply_usage)(SessionUsagePatch {
                    model: Some(model("model-2", "Model 2")),
                    ..SessionUsagePatch::default()
                });
                agent.unwrap().contexts.borrow_mut().push(context);
            }
        }
        Step::Drop(id) => fakes.rows.rows.borrow_mut().retain(|row| row.id != id),
    }
    fakes.main.settle();
    let abandoned = fakes.sessions.abandoned.take();
    for (id, mut exited) in abandoned {
        match (&mut exited).now_or_never() {
            Some(()) => fakes.log.push(json!(["abandoned terminal ended", id])),
            None => fakes.sessions.abandoned.borrow_mut().push((id, exited)),
        }
    }
}

/// `rows` of the recordings: every row that was there at the start or is at the end.
fn rows_of(fakes: &FlowStory, mut all: Vec<Rc<FakeRow>>) -> Vec<Value> {
    for row in fakes.rows.rows.borrow().iter() {
        if !all.iter().any(|known| Rc::ptr_eq(known, row)) {
            all.push(row.clone());
        }
    }
    let described = all.iter().map(|row| {
        let is_registered = fakes
            .rows
            .find(&row.id)
            .is_some_and(|held| Rc::ptr_eq(&held, row));
        json!([
            row.id,
            is_registered,
            row.status(),
            row.exit_code.get(),
            row.pty().is_none(),
            row.is_removed_at_exit.get(),
            row.exited_at.get().map(Number::new),
        ])
    });
    described.collect()
}

/// The ids in the command, or in what an agent on a host was opened with. Without them in the row, a pause takes one of
/// them for the agent's own.
#[test]
fn the_ids_in_what_an_agent_is_started_with_go_to_the_host_and_stay_with_the_session() {
    for case in
        kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "newer/spawn-flow-sent-ids")
    {
        let story: Story = case.argument(0);
        let fakes = fakes();
        let agent = story
            .agent
            .map(|_| Rc::new(PlainAgent) as Rc<dyn AgentParser>);
        let request = SpawnRequest {
            input: input_of(&story.input),
            agent,
        };
        let rejoin = story.rejoin.map(|number| RejoinSpawn {
            opening_text: story.opening_text,
            ..taken_back(number, &fakes)
        });
        assert!(fakes.start(request, rejoin).is_ok());
        let calls = fakes.recorded_calls();
        let ids_in = |name: &str, at: usize| {
            let call = calls.iter().find(|call| call[0] == name);
            call.map_or(Value::Null, |call| call[at]["quotedSessionIds"].clone())
        };
        case.assert_returns(&json!({ "host": ids_in("host.spawn", 1), "row": ids_in("add", 2) }));
    }
}

/// What a shell shows is read against the line it was typed. A launcher file is started by a line of its own.
#[test]
fn the_line_that_a_shell_will_show_stays_with_the_session() {
    for case in
        kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "newer/spawn-flow-typed-line")
    {
        let story: Story = case.argument(0);
        let fakes = fakes();
        if let Some(shell) = story.shell {
            *fakes.sessions.shell.borrow_mut() = Ok(shell);
        }
        let request = SpawnRequest {
            input: input_of(&story.input),
            agent: Some(Rc::new(PlainAgent)),
        };
        let rejoin = story.rejoin.map(|number| taken_back(number, &fakes));
        assert!(fakes.start(request, rejoin).is_ok());
        let typed = fakes.rows.typed.take().unwrap();
        case.assert_returns(&fold_all(typed));
    }
}

/// The second try comes only when the old terminal is gone. Else two agents would work in one folder.
#[test]
fn a_start_is_tried_again_once_the_terminal_that_was_let_go_of_is_gone() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "newer/spawn-flow-let-go")
    {
        let story: Story = case.argument(0);
        let fakes = fakes();
        *fakes.refusals.settled.borrow_mut() = story.settled.map(live_refusal);
        *fakes.host.starts.borrow_mut() = starts_of(story.starts);
        let request = SpawnRequest {
            input: input_of(&story.input),
            agent: Some(Rc::new(PlainAgent)),
        };
        let answer = fakes
            .log
            .with_warnings(|| answer_of(&fakes.start(request, None)));
        let calls = fakes.recorded_calls();
        let named = |name: &str| {
            calls
                .iter()
                .filter(|call| call[0] == name)
                .cloned()
                .collect()
        };
        let (starts, built): (Vec<Value>, Vec<Value>) = (named("host.spawn"), named("exit"));
        case.assert_returns(&json!({ "answer": answer, "starts": starts.len(), "built": built }));
    }
}

fn live_refusal(settled: Settled) -> LiveRefusal {
    LiveRefusal {
        outcome: settled.outcome,
        ran_for_ms: settled.ran_for_ms,
        old_kill: settled.old_kill,
        live_session_ids: settled.live_session_ids,
    }
}

fn starts_of(starts: Option<VecDeque<Started>>) -> VecDeque<Result<u64, SpawnFailure>> {
    let starts = starts.unwrap_or_else(|| [Started::Terminal(1)].into());
    starts
        .into_iter()
        .map(|start| match start {
            Started::Terminal(number) => Ok(number),
            Started::Failed(start) => Err(SpawnFailure {
                error: start.failure.start_error(),
                previous_scrollback: start.previous_scrollback,
            }),
        })
        .collect()
}

fn replays(fixture: &str, platform: Platform) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let story: Story = case.argument(0);
        let files: Vec<(&str, &str)> = case
            .files()
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let main = FakeMain::with_files(&files);
        let fakes = FlowStory::new(main, platform, &case.argument::<String>(1), !story.no_relay);
        let seeded = seed_rows(&fakes, story.rows);
        let sessions = &fakes.sessions;
        if let Some(shell) = story.shell {
            *sessions.shell.borrow_mut() = Ok(shell);
        }
        sessions.pending_resize.set(story.pending_resize);
        sessions.inherited.set(story.inherited);
        sessions.restored.set(story.restored);
        sessions.cancelled_from.set(story.cancelled_from);
        sessions.pauses_at_end.set(story.paused_at_end);
        *fakes.remote.failure.borrow_mut() = story.register.map(|failure| failure.start_error());
        *fakes.refusals.settled.borrow_mut() = story.settled.map(live_refusal);
        *fakes.host.starts.borrow_mut() = starts_of(story.starts);
        *fakes.host.held.borrow_mut() = story.held;
        *fakes.host.scrollback.borrow_mut() = story.scrollback;
        *fakes.parts.branch.borrow_mut() = story.branch;
        fakes.parts.has_pull_request.set(story.pull_request);
        let full_agent = (story.agent.as_deref() == Some("full")).then(|| {
            Rc::new(FullAgent {
                log: fakes.log.clone(),
                contexts: RefCell::default(),
            })
        });
        let plain = || Rc::new(PlainAgent) as Rc<dyn AgentParser>;
        let agent = match &full_agent {
            Some(agent) => Some(agent.clone() as Rc<dyn AgentParser>),
            None => story.agent.map(|_| plain()),
        };
        let request = SpawnRequest {
            input: input_of(&story.input),
            agent,
        };
        let rejoin = story.rejoin.map(|number| RejoinSpawn {
            opening_text: story.opening_text,
            ..taken_back(number, &fakes)
        });

        let answer = fakes.log.with_warnings(|| {
            let outcome = fakes.start(request, rejoin);
            fakes.log.push("answered");
            for step in read_steps(story.steps) {
                take_step(&fakes, step, full_agent.as_deref());
            }
            answer_of(&outcome)
        });
        case.assert_returns(&fold_all(json!({
            "answer": answer,
            "calls": fakes.recorded_calls(),
            "rows": rows_of(&fakes, seeded),
        })));
        case.assert_files(&fakes.main.disk.texts());
    }
}

#[test]
fn starts_and_ends_sessions_as_the_original_on_linux() {
    replays("spawn-flow-linux", Platform::Linux);
}

#[test]
fn starts_and_ends_sessions_as_the_original_on_windows() {
    replays("spawn-flow-win32", Platform::Windows);
}

// What the recordings cannot hold: a quit, a disk that fails, a generated id and what only a trace shows.

const STATUS: &str = "/project/.kangentic/sessions/session-0001/status.json";

fn fakes() -> FlowStory {
    let main = FakeMain::with_files(&[("/project/file", "")]);
    let fakes = FlowStory::new(main, Platform::Linux, "bash", true);
    fakes.host.starts.borrow_mut().push_back(Ok(1));
    fakes
}

/// The recordings do not hold the setup, because the original has none.
#[test]
fn only_the_shell_of_an_agent_gets_the_setup_of_its_history() {
    for (shell, has_agent, has_setup) in [
        ("pwsh", true, true),
        ("pwsh", false, false),
        ("bash", true, false),
    ] {
        let fakes = fakes();
        *fakes.sessions.shell.borrow_mut() = Ok(shell.to_owned());
        let mut request = request(&json!({}));
        if !has_agent {
            request.agent = None;
        }
        let _started = fakes.start(request, None);
        let args = fakes.host.last_args.take();
        let setup = crate::spawn::pty_spawn::KEEP_AGENT_LINES_OUT_OF_HISTORY;
        assert_eq!(
            args.ends_with(&setup.map(str::to_owned)),
            has_setup,
            "{shell} {has_agent}: {args:?}"
        );
    }
}

fn request(input: &Value) -> SpawnRequest {
    SpawnRequest {
        input: input_of(input),
        agent: Some(Rc::new(PlainAgent)),
    }
}

fn on_host() -> Value {
    json!({
        "statusOutputPath": STATUS,
        "cliTarget": {
            "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "zsh", "localHome": "/mirror",
            "roots": [{ "local": "/project", "host": "/srv/api" }], "linuxCliPath": "agent",
        },
        "remote": { "hostId": "host-a", "cwd": "/srv/api", "shellName": "zsh" },
    })
}

/// A quit that begins when the returned function is called.
fn quit(fakes: &FlowStory) -> Box<dyn FnOnce()> {
    let is_shutting_down = fakes.sessions.is_shutting_down.clone();
    Box::new(move || is_shutting_down.set(true))
}

const ENDS: [&str; 3] = ["pty.kill", "relay.release", "add"];

/// "refuses to start once the app is quitting" and "kills a PTY that arrived after the quit began" of the
/// original's tests of `performSpawn`.
#[test]
fn starts_nothing_during_a_quit() {
    let at_start = fakes();
    quit(&at_start)();
    let outcome = at_start.start(request(&json!({})), None);
    assert_eq!(
        outcome.err().unwrap().to_string(),
        "Cannot spawn session during shutdown"
    );
    assert_eq!(at_start.log.take(), Vec::<Value>::new());

    let during_start = fakes();
    *during_start.host.during_start.borrow_mut() = Some(quit(&during_start));
    let outcome = during_start.start(request(&on_host()), None);
    assert!(matches!(outcome, Err(SpawnError::ShuttingDown)));
    let ended = during_start.calls_of(&ENDS);
    assert_eq!(
        ended,
        [json!(["relay.release", ID]), json!(["pty.kill", 1])]
    );
}

/// Lets nothing through, and notes what it was asked.
#[derive(Default)]
struct ShutGate(RefCell<Vec<(Option<String>, bool, bool)>>);

impl StartGate for ShutGate {
    fn refusal(&self, start: AskedStart<'_>) -> Option<String> {
        let command = start.command.map(str::to_owned);
        self.0
            .borrow_mut()
            .push((command, start.has_agent, start.is_remote));
        Some("not here".to_owned())
    }
}

#[test]
fn a_start_that_the_gate_refuses_opens_no_terminal() {
    let gate = Rc::new(ShutGate::default());
    let fakes = fakes().with_gate(gate.clone());
    let sibling = json!([{ "id": "session-0000", "status": "running", "pty": 9 }]);
    seed_rows(&fakes, serde_json::from_value(sibling).unwrap());
    let outcome = fakes.start(request(&json!({ "command": "agent --model x" })), None);
    let refusal = outcome.err().unwrap().to_string();
    assert!(refusal.contains("not here"), "{refusal}");
    assert_eq!(fakes.host.starts.borrow().len(), 1, "a terminal was opened");
    let asked = gate.0.take();
    assert_eq!(asked, [(Some("agent --model x".to_owned()), true, false)]);
    let sibling = fakes.rows.find("session-0000").unwrap();
    assert!(
        sibling.pty().is_some(),
        "the task's other session lost its terminal"
    );
    assert_eq!(fakes.calls_of(&ENDS), Vec::<Value>::new());
}

/// Lets everything through, and notes which sessions it was told have a terminal.
#[derive(Default)]
struct OpenGate(RefCell<Vec<bool>>);

impl StartGate for OpenGate {
    fn refusal(&self, start: AskedStart<'_>) -> Option<String> {
        let running = [start.session_id, "session-0000"].map(|id| (start.is_running)(id));
        self.0.borrow_mut().extend(running);
        None
    }
}

#[test]
fn a_gate_that_lets_a_start_through_is_told_which_sessions_have_a_terminal() {
    let gate = Rc::new(OpenGate::default());
    let fakes = fakes().with_gate(gate.clone());
    let sibling = json!([{ "id": "session-0000", "status": "running", "pty": 9 }]);
    seed_rows(&fakes, serde_json::from_value(sibling).unwrap());
    let outcome = fakes.start(request(&json!({ "command": "agent --model x" })), None);
    assert!(outcome.is_ok());
    assert_eq!(gate.0.take(), [false, true]);
}

/// It runs already, so there is nothing to ask about.
#[test]
fn a_terminal_that_is_taken_back_passes_no_gate() {
    let gate = Rc::new(ShutGate::default());
    let fakes = fakes().with_gate(gate.clone());
    let rejoin = Some(taken_back(7, &fakes));
    assert!(fakes.start(request(&json!({})), rejoin).is_ok());
    assert!(gate.0.take().is_empty());
}

/// An agent that worked on while another version took the app's place. It has the start it had, so the search for its id
/// looks at the files from then, and its telemetry goes on. One on a host has nothing of this.
#[test]
fn a_terminal_of_an_earlier_version_keeps_the_start_of_its_session() {
    const STARTED: &str = "2026-12-24T10:00:00.000Z";
    for is_carried in [true, false] {
        let fakes = fakes();
        let rejoin = RejoinSpawn {
            carried: is_carried.then(|| {
                Box::new(CarriedSession {
                    started_at: STARTED.to_owned(),
                    ..CarriedSession::default()
                })
            }),
            ..taken_back(7, &fakes)
        };
        let row = fakes.start(request(&json!({})), Some(rejoin)).unwrap();
        let started_ms = is_carried.then_some(1_798_106_400_000.0);
        assert_eq!(fakes.parts.id_start.get(), started_ms);
        assert_eq!(row.started_at() == STARTED, is_carried);
        let names = ["telemetry taken over", "telemetry.initSession"];
        let begun = fakes.calls_of(&names);
        assert_eq!(begun.len(), 1);
        assert_eq!(begun[0][0], names[usize::from(!is_carried)]);
    }
}

/// An agent on a host outlives the app, so a quit does not end the one that is being taken back.
#[test]
fn a_quit_leaves_a_terminal_that_is_taken_back() {
    let fakes = fakes();
    *fakes.remote.during_register.borrow_mut() = Some(quit(&fakes));
    let outcome = fakes.start(request(&on_host()), Some(taken_back(7, &fakes)));
    assert!(matches!(outcome, Err(SpawnError::ShuttingDown)));
    assert_eq!(fakes.calls_of(&ENDS), [json!(["relay.release", ID])]);
}

/// A quit while the host's earlier terminal is cleared: the start is not tried again, and has failed.
#[test]
fn a_quit_skips_the_second_try() {
    let fakes = fakes();
    let refused = json!({ "name": "Error", "message": "live", "code": "SPAWN_REFUSED_LIVE" });
    let refused: Failure = serde_json::from_value(refused).unwrap();
    *fakes.host.starts.borrow_mut() = [Err(SpawnFailure {
        error: refused.start_error(),
        previous_scrollback: String::new(),
    })]
    .into();
    *fakes.refusals.settled.borrow_mut() = Some(LiveRefusal {
        outcome: LiveRefusalOutcome::Cleared,
        ran_for_ms: 10,
        old_kill: None,
        live_session_ids: None,
    });
    *fakes.refusals.during_settle.borrow_mut() = Some(quit(&fakes));
    let row = fakes.start(request(&on_host()), None).unwrap();
    assert_eq!(row.status(), SessionStatus::Exited);
    assert_eq!(fakes.calls_of(&["host.spawn"]).len(), 1);
    assert_eq!(fakes.outside.last_tags()["live_refusal"], "retry_skipped");
}

/// "reports a launcher that could not be written, and types the command" of
/// `error-reporting-pty-behavior.test.ts`.
#[test]
fn types_a_command_whose_launcher_cannot_be_written() {
    let fakes = fakes();
    let folder = "/project/.kangentic/sessions/session-0001";
    fakes
        .main
        .disk
        .set_broken(folder, Some(std::io::ErrorKind::PermissionDenied));
    let command = "claude <x*2000>";
    let input = json!({ "statusOutputPath": STATUS, "command": command });
    let lines = fakes.log.with_warnings(|| {
        fakes.start(request(&input), None).unwrap();
        fakes.log.take()
    });
    let texts: Vec<&str> = lines.iter().filter_map(Value::as_str).collect();
    assert_eq!(texts[0], "report launcher_write Error");
    assert!(
        texts[1].starts_with("[SPAWN] Launcher file write failed (")
            && texts[1].ends_with(") for session=session-, typing the command"),
        "{texts:?}"
    );
    let row = lines.iter().find(|entry| entry[0] == "add").unwrap();
    assert_eq!(row[2]["launcherUsed"], Value::Null);

    fakes.main.advance(100);
    let typed = json!(["pty.write", 1, format!("clear; {}\r", expand(command))]);
    assert_eq!(fakes.calls_of(&["pty.write"]), [typed]);
}

/// The report of a stalled start reads it from the row.
#[test]
fn the_row_says_who_chose_the_renderer() {
    for (input, expected) in [
        (json!({ "rendererFrom": "settings" }), json!("settings")),
        (json!({}), Value::Null),
    ] {
        let fakes = fakes();
        fakes.start(request(&input), None).unwrap();
        let added = fakes.calls_of(&["add"]);
        assert_eq!(added[0][2]["rendererFrom"], expected);
    }
}

#[test]
fn a_session_without_an_id_gets_one() {
    let fakes = fakes();
    let mut request = request(&json!({}));
    request.input.id = None;
    let row = fakes.start(request, None).unwrap();
    let id = uuid::Uuid::parse_str(&row.id()).unwrap();
    assert_eq!(id.get_version_num(), 4);
    let started = fakes.calls_of(&["host.spawn"]);
    assert_eq!(started[0][1]["sessionId"], row.id());
}

#[test]
fn a_session_is_traced_in_its_folder_until_it_ends() {
    let fakes = fakes();
    fakes
        .start(request(&json!({ "statusOutputPath": STATUS })), None)
        .unwrap();
    let folder = "/project/.kangentic/sessions/session-0001";
    assert_eq!(
        fakes.calls_of(&["unrecorded"]),
        [
            json!(["unrecorded", "trace into", ID, folder]),
            json!(["unrecorded", "capture window", ID])
        ]
    );
    let ended = PtyExit {
        exit_code: 0,
        signal: None,
    };
    fakes.host.exit(1, ended);
    assert_eq!(
        fakes.calls_of(&["unrecorded"]),
        [json!(["unrecorded", "trace ended", ID])]
    );
}

#[test]
fn the_subscription_to_the_end_is_kept_on_the_row() {
    let fakes = fakes();
    fakes.start(request(&json!({})), None).unwrap();
    assert_eq!(fakes.rows.find(ID).unwrap().disposables.get(), 1);
}

/// The recordings leave out what the transcripts of a host are asked for with.
#[test]
fn a_host_is_asked_for_the_transcripts_of_the_agent() {
    for (agent, name) in [(true, Some("named")), (false, None)] {
        let fakes = fakes();
        let mut input = on_host();
        input["agentName"] = json!("named");
        let mut request = request(&input);
        if !agent {
            request.agent = None;
        }
        fakes.start(request, None).unwrap();
        let registration = fakes.remote.last.take().unwrap();
        let transcripts = registration.transcripts;
        assert_eq!(transcripts.agent_name.as_deref(), name);
        assert_eq!(transcripts.cwd, "/project");
        assert_eq!(json!(transcripts.cli_target)["hostId"], "host-a");
    }
}

#[test]
fn a_line_whose_terminal_is_gone_is_only_traced() {
    let fakes = fakes();
    let row = fakes
        .start(request(&json!({ "command": "é😀" })), None)
        .unwrap();
    row.clear_pty();
    fakes.log.take();
    fakes.main.advance(100);
    // The length is counted as JavaScript does, with "clear; " and the Enter.
    assert_eq!(
        fakes.log.take(),
        [json!(["unrecorded", "write skipped", ID, 11])]
    );
}

/// The original always waits 100 ms. No recording can hold this.
#[test]
fn a_shell_that_reads_gets_its_line_at_once() {
    let fakes = fakes();
    fakes
        .start(request(&json!({ "command": "claude" })), None)
        .unwrap();
    fakes.main.advance(7);
    assert!(fakes.calls_of(&["pty.write"]).is_empty());
    fakes.sessions.shell_reads.notify_one();
    fakes.main.settle();
    let typed = [json!(["pty.write", 1, "clear; claude\r"])];
    assert_eq!(fakes.calls_of(&["pty.write"]), typed);
    // Nothing types it again when the time is over.
    fakes.main.advance(200);
    assert!(fakes.calls_of(&["pty.write"]).is_empty());
}

/// Such a shell gets its line after 100 ms, whatever it says before.
#[test]
fn windows_and_hosts_type_the_line_when_the_original_does() {
    let main = FakeMain::with_files(&[("/project/file", "")]);
    let windows = FlowStory::new(main, Platform::Windows, "pwsh", true);
    windows.host.starts.borrow_mut().push_back(Ok(1));
    *windows.sessions.shell.borrow_mut() = Ok("pwsh".to_owned());
    let mut there = on_host();
    there["command"] = json!("claude");
    for (fakes, input) in [(windows, json!({ "command": "claude" })), (fakes(), there)] {
        fakes.start(request(&input), None).unwrap();
        fakes.sessions.shell_reads.notify_one();
        fakes.main.advance(99);
        assert!(fakes.calls_of(&["pty.write"]).is_empty(), "{input}");
        fakes.main.advance(1);
        assert_eq!(fakes.calls_of(&["pty.write"]).len(), 1, "{input}");
    }
}

#[test]
fn a_failed_shell_lookup_ends_the_start() {
    let fakes = fakes();
    *fakes.sessions.shell.borrow_mut() = Err("no shell found".to_owned());
    let outcome = fakes.start(request(&json!({})), None);
    assert_eq!(outcome.err().unwrap().to_string(), "no shell found");
}

/// "a spawn waits at most five seconds for node" of the original's `hook-node.test.ts`.
#[tokio::test(start_paused = true)]
async fn a_start_does_not_wait_longer_than_five_seconds_for_node() {
    let never = || std::future::pending().boxed();
    let main = FakeMain::with_files(&[("/project/file", "")]);
    let fakes = FlowStory::searching(main, Platform::Linux, "bash", true, never);
    fakes.host.starts.borrow_mut().push_back(Ok(1));
    let agent = FullAgent {
        log: fakes.log.clone(),
        contexts: RefCell::default(),
    };
    let request = SpawnRequest {
        input: input_of(&json!({})),
        agent: Some(Rc::new(agent)),
    };
    let began = tokio::time::Instant::now();
    fakes.flow.perform_spawn(request, None).await.unwrap();
    let waited = began.elapsed();
    assert!(
        (Duration::from_secs(5)..Duration::from_millis(5_010)).contains(&waited),
        "{waited:?}"
    );
    let row = fakes.calls_of(&["add"]);
    assert_eq!(row[0][2]["nodeOnPathAtSpawn"], "unknown");
}
