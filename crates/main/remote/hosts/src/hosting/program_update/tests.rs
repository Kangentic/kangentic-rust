use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

use super::*;
use crate::testing::{Answer, Answers, describe_error, run_in_order, settle, settle_in_order, sum};

const START_MS: u64 = 1_000_000;
const TICK_MS: u64 = 250;
const HOST: &str = "host-1-of-two";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Method {
    ProgramInfo,
    Snapshot,
    RunCommand,
    Retire,
    Draft,
    Suspend,
    EndShell,
    Resume,
    StartAgain,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Safe {
    Says(bool),
    Throws(String),
}

#[derive(Clone, Default, Deserialize)]
struct Named {
    id: String,
    host: Option<String>,
    kind: Option<HeldSessionKind>,
    project: Option<String>,
    pid: Option<i64>,
    alive: Option<bool>,
    safe: Option<Safe>,
    draft: Option<bool>,
    restart: Option<Restartability>,
}

#[derive(Default, Deserialize)]
struct NamedHost {
    #[serde(default, deserialize_with = "present")]
    version: Option<Option<String>>,
    pid: Option<i64>,
    unheld: Option<i64>,
    retires: Option<bool>,
    starting: Option<bool>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum UpdateStep {
    Answer {
        method: Method,
        #[serde(default)]
        always: bool,
        #[serde(flatten)]
        answer: Answer,
    },
    Hold {
        method: Method,
    },
    Unhold {
        method: Method,
    },
    Free,
    Session(Box<Named>),
    Host(NamedHost),
    Change,
    Dispose,
    Link {
        state: String,
        host: Option<String>,
    },
    Consider {
        host: Option<String>,
    },
    Forget {
        host: Option<String>,
    },
    Advance {
        ms: u64,
    },
}

#[derive(Deserialize)]
struct Step {
    #[serde(flatten)]
    step: UpdateStep,
    #[serde(default)]
    together: bool,
}

struct FakeSession {
    host: String,
    kind: HeldSessionKind,
    project: String,
    pid: i64,
    alive: bool,
    safe: Safe,
    draft: bool,
    restart: Restartability,
}

struct FakeHost {
    version: Option<String>,
    pid: i64,
    unheld: i64,
    retires: bool,
    starting: bool,
}

type Listener = Arc<dyn Fn() + Send + Sync>;

struct World {
    calls: Mutex<Vec<Value>>,
    answers: Answers<Method>,
    host: Mutex<FakeHost>,
    sessions: Mutex<IndexMap<String, FakeSession>>,
    listener: Mutex<Option<Listener>>,
}

impl World {
    fn note(&self, call: Value) {
        lock(&self.calls).push(call);
    }

    fn live_on(&self, host_id: &str) -> Vec<HeldRemoteSession> {
        let sessions = lock(&self.sessions);
        let live = sessions
            .iter()
            .filter(|(_, session)| session.alive && session.host == host_id);
        live.map(|(id, session)| HeldRemoteSession {
            session_id: id.clone(),
            task_id: (session.kind == HeldSessionKind::Task).then(|| format!("task-{id}")),
            project_id: session.project.clone(),
            kind: session.kind,
        })
        .collect()
    }

    fn change_session(&self, named: Named) {
        let mut sessions = lock(&self.sessions);
        let count = i64::try_from(sessions.len()).unwrap();
        let session = sessions.entry(named.id).or_insert_with(|| FakeSession {
            host: HOST.to_owned(),
            kind: HeldSessionKind::Task,
            project: "project-1".to_owned(),
            pid: 5000 + count,
            alive: true,
            safe: Safe::Says(true),
            draft: false,
            restart: Restartability::Restart,
        });
        session.host = named.host.unwrap_or_else(|| session.host.clone());
        session.kind = named.kind.unwrap_or(session.kind);
        session.project = named.project.unwrap_or_else(|| session.project.clone());
        session.pid = named.pid.unwrap_or(session.pid);
        session.alive = named.alive.unwrap_or(session.alive);
        session.safe = named.safe.unwrap_or_else(|| session.safe.clone());
        session.draft = named.draft.unwrap_or(session.draft);
        session.restart = named.restart.unwrap_or(session.restart);
    }

    fn change_host(&self, named: NamedHost) {
        let mut host = lock(&self.host);
        host.version = named.version.unwrap_or_else(|| host.version.clone());
        host.pid = named.pid.unwrap_or(host.pid);
        host.unheld = named.unheld.unwrap_or(host.unheld);
        host.retires = named.retires.unwrap_or(host.retires);
        host.starting = named.starting.unwrap_or(host.starting);
    }

    fn end(&self, session_id: &str) {
        lock(&self.sessions)[session_id].alive = false;
    }

    fn is_alive(&self, session_id: &str) -> bool {
        lock(&self.sessions)[session_id].alive
    }
}

fn script_answer(args: &[String]) -> Value {
    let stdout = match args[2].as_str() {
        "kangentic-list" => {
            let children = args[3..]
                .iter()
                .map(|pid| pid.parse::<i64>().unwrap() + 100);
            children
                .map(|pid| pid.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        }
        "kangentic-wait" => "0\n".to_owned(),
        "kangentic-stop" => "kangentic-stop:scheduled\n".to_owned(),
        other => panic!("{other} is no script of an update"),
    };
    json!({ "code": 0, "stdout": stdout, "stderr": "", "timedOut": false })
}

#[derive(Clone)]
struct Fake(Arc<World>);

impl UpdateHost for Fake {
    fn program_info(&self, host_id: &str) -> Later<Result<HostProgramInfo>> {
        self.0.note(json!(["info", host_id]));
        let (world, host_id) = (self.0.clone(), host_id.to_owned());
        self.0.answers.ask(Method::ProgramInfo, move || {
            let held = i64::try_from(world.live_on(&host_id).len()).unwrap();
            let host = lock(&world.host);
            Ok(json!({
                "version": host.version, "startedAt": "", "liveSessions": held + host.unheld, "installedVersions": [],
            }))
        })
    }

    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>> {
        self.0.note(json!(["snapshot", host_id]));
        let (world, host_id) = (self.0.clone(), host_id.to_owned());
        self.0.answers.ask(Method::Snapshot, move || {
            let record = |id: &str, pid: i64, alive: bool| {
                json!({
                    "sessionId": id, "taskId": null, "projectId": "project-1", "pid": pid, "alive": alive,
                    "exitCode": null, "wirePtyId": null, "inAltScreen": false,
                })
            };
            let sessions = lock(&world.sessions);
            let on_host = sessions.iter().filter(|(_, session)| session.host == host_id);
            let mut records: Vec<_> = on_host
                .map(|(id, session)| record(id, session.pid, session.alive))
                .collect();
            let host = lock(&world.host);
            records
                .extend((0..host.unheld).map(|index| record(&format!("unheld-{index}"), 9000 + index, true)));
            Ok(json!({ "ownerEpoch": 1, "daemonPid": host.pid, "daemonStartedAt": "", "sessions": records }))
        })
    }

    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        let HostCommandRequest { file, args, .. } = &request;
        let script = sum(args[1].as_bytes());
        self.0.note(json!([
            "run",
            host_id,
            file,
            script,
            args[2..],
            request.timeout_ms
        ]));
        let usual = script_answer(args);
        self.0.answers.ask(Method::RunCommand, move || Ok(usual))
    }

    fn supports(&self, _host_id: &str, method: HelperMethod) -> bool {
        method == HelperMethod::RetireIfIdle && lock(&self.0.host).retires
    }

    fn retire_if_idle(&self, host_id: &str, daemon_pid: i64) -> Later<Result<RetireIfIdleResult>> {
        self.0.note(json!(["retire", host_id, daemon_pid]));
        let usual = json!({ "retired": true, "liveSessions": 0 });
        self.0.answers.ask(Method::Retire, move || Ok(usual))
    }

    fn hold_starts(&self, host_id: &str) -> Release {
        self.0.note(json!(["hold", host_id]));
        let (world, host_id) = (self.0.clone(), host_id.to_owned());
        Box::new(move || world.note(json!(["release", host_id])))
    }
}

struct FakeTerminal {
    world: Arc<World>,
    session_id: String,
}

impl EndedTerminal for FakeTerminal {
    fn start_again(&self) -> Later<Result<()>> {
        self.world.note(json!(["start again", self.session_id]));
        self.world
            .answers
            .ask(Method::StartAgain, || Ok(Value::Null))
    }

    fn give_up(&self) {
        self.world.note(json!(["give up", self.session_id]));
    }
}

impl UpdateSessions for Fake {
    fn live_remote_ptys(&self, host_id: &str) -> Vec<RemoteSessionRoute> {
        let live = self.0.live_on(host_id).into_iter().zip(1..);
        live.map(|(session, pty_id)| RemoteSessionRoute {
            session_id: session.session_id,
            pty_id,
        })
        .collect()
    }

    fn held_sessions(&self, host_id: &str) -> Vec<HeldRemoteSession> {
        self.0.live_on(host_id)
    }

    fn is_at_safe_point(&self, session: &HeldRemoteSession) -> Result<bool> {
        match &lock(&self.0.sessions)[&session.session_id].safe {
            Safe::Says(safe) => Ok(*safe),
            Safe::Throws(message) => Err(HostError::new(message)),
        }
    }

    fn has_start_in_flight(&self) -> bool {
        lock(&self.0.host).starting
    }

    fn has_fresh_draft(&self, session_id: &str) -> Later<Result<bool>> {
        let (world, session_id) = (self.0.clone(), session_id.to_owned());
        let usual = move || Ok(lock(&world.sessions)[&session_id].draft.into());
        self.0.answers.ask(Method::Draft, usual)
    }

    fn suspend_task(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Later<Result<SuspendOutcome>> {
        let (world, session_id) = (self.0.clone(), session.session_id.clone());
        world.note(json!(["suspend", session_id, session.task_id]));
        let answer = self.0.answers.ask::<String>(Method::Suspend, move || {
            if !world.is_alive(&session_id) {
                return Ok("not-live".into());
            }
            if !still_eligible()? {
                return Ok("declined".into());
            }
            world.end(&session_id);
            Ok("paused".into())
        });
        Box::pin(async move {
            Ok(match answer.await?.as_str() {
                "not-live" => SuspendOutcome::NotLive,
                "declined" => SuspendOutcome::Declined,
                _ => SuspendOutcome::Paused,
            })
        })
    }

    fn terminal_restartability(&self, session: &HeldRemoteSession) -> Restartability {
        lock(&self.0.sessions)[&session.session_id].restart
    }

    fn end_terminal(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Result<TerminalEnd> {
        let session_id = session.session_id.clone();
        self.0.note(json!(["end terminal", session_id]));
        if !self.0.is_alive(&session_id) {
            return Ok(TerminalEnd::Failed);
        }
        if !still_eligible()? {
            return Ok(TerminalEnd::Deferred);
        }
        self.0.end(&session_id);
        let world = self.0.clone();
        Ok(TerminalEnd::Ended(Arc::new(FakeTerminal {
            world,
            session_id,
        })))
    }

    fn end_unused_terminal(&self, session: &HeldRemoteSession) {
        self.0.note(json!(["end unused", session.session_id]));
        self.0.end(&session.session_id);
    }

    fn end_shell(&self, session: &HeldRemoteSession) -> Later<Result<()>> {
        let (world, session_id) = (self.0.clone(), session.session_id.clone());
        world.note(json!(["end shell", session_id]));
        self.0.answers.ask(Method::EndShell, move || {
            world.end(&session_id);
            Ok(Value::Null)
        })
    }

    fn resume_tasks(&self, sessions: SessionsByProject) -> Later<Result<()>> {
        let by_project: Vec<_> = sessions.iter().collect();
        self.0.note(json!(["resume", by_project]));
        self.0.answers.ask(Method::Resume, || Ok(Value::Null))
    }

    fn on_session_change(&self, listener: Listener) -> Release {
        self.0.note("listen".into());
        assert!(lock(&self.0.listener).replace(listener).is_none());
        let world = self.0.clone();
        Box::new(move || {
            world.note("stop listening".into());
            *lock(&world.listener) = None;
        })
    }
}

impl Reporter for Fake {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!(source, ReportSource::ProgramUpdate);
        let options = json!({ "tags": { "stage": stage }, "detailTags": { "ran_for": ran_for.unwrap().as_str() } });
        self.0
            .note(json!({ "report": [describe_error(error), options] }));
        false
    }
}

fn link_state(state: &str) -> RemoteLinkState {
    match state {
        "connecting" => RemoteLinkState::Connecting,
        "connected" => RemoteLinkState::Connected,
        "reconnecting" => RemoteLinkState::Reconnecting,
        "stopped" => RemoteLinkState::Stopped,
        other => panic!("{other} is no state of a link"),
    }
}

fn fake_world() -> Fake {
    Fake(Arc::new(World {
        calls: Mutex::default(),
        answers: Answers::default(),
        host: Mutex::new(FakeHost {
            version: Some("0.62.0".to_owned()),
            pid: 4000,
            unheld: 0,
            retires: false,
            starting: false,
        }),
        sessions: Mutex::default(),
        listener: Mutex::default(),
    }))
}

fn updater_of(fake: &Fake, app_version: Option<String>) -> ProgramUpdater {
    let world = fake.0.clone();
    let started = tokio::time::Instant::now();
    ProgramUpdater::new(ProgramUpdaterDeps {
        host: Arc::new(fake.clone()),
        sessions: Arc::new(fake.clone()),
        app_version: Arc::new(move || app_version.clone()),
        reporter: Arc::new(fake.clone()),
        log: Arc::new(move |line: &str| world.note(json!({ "log": line }))),
        clock: Arc::new(move || START_MS + u64::try_from(started.elapsed().as_millis()).unwrap()),
        timing: ProgramUpdateTiming::default(),
    })
}

async fn run_update(app_version: Option<String>, steps: Vec<Step>) -> Value {
    let fake = fake_world();
    let world = &fake.0;
    let updater = updater_of(&fake, app_version);
    let considered = Arc::new(Mutex::new(0));
    let named = |host: Option<String>| host.unwrap_or_else(|| HOST.to_owned());
    for Step { step, together } in steps {
        match step {
            UpdateStep::Answer {
                method,
                always,
                answer,
            } => world.answers.queue(method, answer, always),
            UpdateStep::Hold { method } => world.answers.hold(method),
            UpdateStep::Unhold { method } => world.answers.unhold(method),
            UpdateStep::Free => world.answers.free(),
            UpdateStep::Session(session) => world.change_session(*session),
            UpdateStep::Host(host) => world.change_host(host),
            UpdateStep::Change => {
                let listener = lock(&world.listener).clone();
                if let Some(listener) = listener {
                    listener();
                }
            }
            UpdateStep::Dispose => updater.dispose(),
            UpdateStep::Link { state, host } => {
                updater.on_link_state(&named(host), link_state(&state))
            }
            UpdateStep::Consider { host } => {
                let (answer, considered) = (updater.consider(&named(host)), considered.clone());
                tokio::spawn(async move {
                    answer.await;
                    *lock(&considered) += 1;
                });
            }
            UpdateStep::Forget { host } => updater.forget_host(&named(host)),
            UpdateStep::Advance { ms } => {
                for _ in 0..ms / TICK_MS {
                    tokio::time::advance(Duration::from_millis(TICK_MS)).await;
                    settle().await;
                }
            }
        }
        if !together {
            settle_in_order().await;
        }
    }
    let considered = *lock(&considered);
    updater.dispose();
    settle().await;
    json!({ "considered": considered, "calls": *lock(&world.calls) })
}

#[test]
fn a_hosts_program_is_swapped_between_turns_as_before() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "program-update") {
        run_in_order(async {
            case.assert_returns(&run_update(case.argument(0), case.argument(1)).await)
        });
    }
}

/// The original lets such an error go up, where nobody catches it. The port reports a failed check instead.
#[test]
fn a_look_that_fails_in_an_event_is_reported() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "program-update-uncaught") {
        run_in_order(async {
            let mut answer = run_update(case.argument(0), case.argument(1)).await;
            let calls = answer["calls"].as_array_mut().unwrap();
            let is_report = |call: &Value| call.get("report").is_some();
            let at = calls.iter().position(is_report).unwrap();
            let told: Vec<_> = calls
                .splice(at..at + 2, [json!({ "uncaught": "no look" })])
                .collect();
            let hold = json!({ "tags": { "stage": "hold" }, "detailTags": { "ran_for": "<1s" } });
            let line = "[remote] the program update check of host host-1-o failed: Error";
            assert_eq!(
                told,
                [
                    json!({ "report": [{ "name": "Error", "message": "no look" }, hold] }),
                    json!({ "log": line })
                ]
            );
            case.assert_returns(&answer);
        });
    }
}
#[test]
fn the_waits_are_the_originals() {
    let bounds = ProgramUpdateTiming::default();
    let ms = |wait: Duration| wait.as_millis();
    assert_eq!(
        [
            ms(bounds.settle),
            ms(bounds.empty_bound),
            ms(bounds.empty_poll),
            ms(bounds.drop_bound),
            ms(bounds.reconnect_bound),
            ms(bounds.agent_exit_fallback),
        ],
        [2_000, 10_000, 250, 15_000, 60_000, 3_000]
    );
}

/// One agent between turns on a host that was asked about, so the wait before the swap runs.
fn waiting_to_swap(then: Value) -> Vec<Step> {
    let mut steps = vec![
        json!({ "do": "session", "id": "a" }),
        json!({ "do": "link", "state": "connected" }),
        json!({ "do": "consider" }),
    ];
    steps.extend(then.as_array().unwrap().iter().cloned());
    serde_json::from_value(Value::Array(steps)).unwrap()
}

/// What was asked of the host and of its sessions, by name.
fn asked(answer: &Value) -> Vec<&str> {
    let calls = answer["calls"].as_array().unwrap().iter();
    calls
        .filter_map(|call| call.get(0).and_then(Value::as_str))
        .collect()
}

/// Somebody else may have updated the host while its agents were in a turn.
#[tokio::test(start_paused = true)]
async fn a_program_that_is_current_by_the_time_of_the_swap_stops_no_agent() {
    let steps = waiting_to_swap(json!([
        { "do": "host", "version": "0.63.0" },
        { "do": "advance", "ms": 2000 },
        { "do": "consider" },
    ]));
    let answer = run_update(Some("0.63.0".to_owned()), steps).await;
    let asked = asked(&answer);
    let held_at = asked.iter().position(|call| *call == "hold").unwrap();
    assert_eq!(asked[held_at..], ["hold", "info", "release"], "{answer}");
}

/// A turn that begins while the swap asks the host is not cut off.
#[tokio::test(start_paused = true)]
async fn a_turn_that_begins_as_the_swap_begins_is_not_stopped() {
    let steps = waiting_to_swap(json!([
        { "do": "hold", "method": "programInfo" },
        { "do": "advance", "ms": 2000 },
        { "do": "session", "id": "a", "safe": false },
        { "do": "unhold", "method": "programInfo" },
        { "do": "free" },
    ]));
    let answer = run_update(Some("0.63.0".to_owned()), steps).await;
    let asked = asked(&answer);
    assert!(asked.contains(&"release"), "{answer}");
    assert!(!asked.contains(&"suspend"), "{answer}");
    assert!(
        !asked.contains(&"retire") && !asked.contains(&"run"),
        "{answer}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_host_removed_as_its_swap_goes_back_to_waiting_is_left_alone() {
    let steps = waiting_to_swap(json!([
        { "do": "session", "id": "a", "draft": true },
        { "do": "hold", "method": "draft" },
        { "do": "advance", "ms": 2000 },
        { "do": "forget" },
        { "do": "free" },
        { "do": "advance", "ms": 4000 },
    ]));
    let answer = run_update(Some("0.63.0".to_owned()), steps).await;
    let asked = asked(&answer);
    let holds = asked.iter().filter(|call| **call == "hold").count();
    assert_eq!(holds, 1, "{answer}");
    assert!(asked.contains(&"release"), "{answer}");
    assert!(!asked.contains(&"suspend"), "{answer}");
    let calls = answer["calls"].as_array().unwrap();
    assert!(
        calls.iter().all(|call| call.get("report").is_none()),
        "{answer}"
    );
}

/// Whoever tells of a change may keep the listener longer than the updater lives.
#[tokio::test(start_paused = true)]
async fn a_change_of_a_session_after_the_updater_is_gone_swaps_nothing() {
    let fake = fake_world();
    let updater = updater_of(&fake, Some("0.63.0".to_owned()));
    let session = |safe: bool| -> Named {
        serde_json::from_value(json!({ "id": "a", "safe": safe })).unwrap()
    };
    fake.0.change_session(session(false));
    updater.on_link_state(HOST, RemoteLinkState::Connected);
    updater.consider(HOST).await;
    settle_in_order().await;
    let listener = lock(&fake.0.listener).clone().unwrap();
    drop(updater);
    fake.0.change_session(session(true));
    let before = lock(&fake.0.calls).len();
    listener();
    settle_in_order().await;
    tokio::time::advance(Duration::from_secs(5)).await;
    settle_in_order().await;
    assert_eq!(lock(&fake.0.calls).len(), before);
}
