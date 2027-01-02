//! The cases of the original's tests of its client, over a transport a test plays.
//!
//! The cases with the real core inside the app are in `core::tests::in_process`. An error that is no `Error` has no
//! counterpart.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use kangentic_agent_common::process::{
    Child, ChildEvent, ChildStdio, CliStopMode, Signal, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecError, ExecOptions, HostExecRequest,
};
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPtyOptions, PtyArguments, PtyError, PtyEvent,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_output::process_tag::reap::{
    StopProcessRequest, TaggedReapRequest, TaggedReapResult, TaskProbeRequest,
};
use kangentic_remote_link::error::YesNo;
use kangentic_remote_link::link::host_request_unanswered::{
    HOST_REQUEST_UNANSWERED_ERROR_NAME, host_request_wait_of,
};
use serde_json::{Value, json};

use super::programs::RawSpawnError;
use super::transport::{HearEvent, OnLate, TakeAnswer};
use super::*;
use crate::lock;
use crate::processes::testing::TokioClock;
use crate::spawn::testing::{on_local_set, settle};

const FIRST_SEND_MS: i64 = 1_900_000_000_000;
/// What the transport waits when it is told nothing.
const TRANSPORT_DEFAULT: Duration = Duration::from_millis(15_000);

/// How the played host answers.
enum Answers {
    /// All the same, at once.
    Always(Value),
    /// One after the other, at once.
    InTurn(VecDeque<Value>),
    /// All the same, after this long, or a timeout first.
    After(Duration, Value),
    Fails(HostRequestError),
    /// Never: what would hear the answer is let go of, as when the transport goes.
    Never,
}

struct AskedFor {
    method: &'static str,
    params: Value,
    timeout: Option<Duration>,
}

struct FakeTransport {
    answers: Mutex<Answers>,
    asked: Mutex<Vec<AskedFor>>,
    on_late: Mutex<Option<OnLate>>,
    posted: Mutex<Vec<Value>>,
    listener: Mutex<Option<HearEvent>>,
    lifecycle: Mutex<Option<Arc<dyn HostLifecycle>>>,
    stopped: Mutex<Vec<u32>>,
    losses: AtomicU64,
}

impl HostTransport for FakeTransport {
    fn post(&self, command: HostCommand) {
        lock(&self.posted).push(serde_json::to_value(command).unwrap());
    }

    fn post_start(&self, command: HostCommand) -> u64 {
        self.post(command);
        self.losses.load(Ordering::SeqCst)
    }

    fn request(&self, request: HostRequest, options: RequestOptions, take: TakeAnswer) {
        let method = request.method().as_str();
        lock(&self.asked).push(AskedFor {
            method,
            params: request.params(),
            timeout: options.timeout,
        });
        *lock(&self.on_late) = options.on_late;
        let timeout = options.timeout.unwrap_or(TRANSPORT_DEFAULT);
        if matches!(*lock(&self.answers), Answers::Never) {
            return;
        }
        let (after, answer) = match &mut *lock(&self.answers) {
            Answers::Always(value) => (Duration::ZERO, Ok(Some(value.clone()))),
            Answers::InTurn(values) => (Duration::ZERO, Ok(values.pop_front())),
            Answers::After(after, _) if *after >= timeout => {
                (timeout, Err(HostRequestError::timeout(method)))
            }
            Answers::After(after, value) => (*after, Ok(Some(value.clone()))),
            Answers::Fails(error) => (Duration::ZERO, Err(error.clone())),
            Answers::Never => return,
        };
        tokio::task::spawn_local(async move {
            if !after.is_zero() {
                tokio::time::sleep(after).await;
            }
            take(answer);
        });
    }

    fn set_event_listener(&self, listener: HearEvent) {
        *lock(&self.listener) = Some(listener);
    }

    fn set_lifecycle_listener(&self, listener: Arc<dyn HostLifecycle>) {
        *lock(&self.lifecycle) = Some(listener);
    }

    fn host_pid(&self) -> Option<u32> {
        Some(1234)
    }

    fn stop_lost_pty_tree(&self, pid: u32) {
        lock(&self.stopped).push(pid);
    }

    fn shut_down(&self, _exit_wait: Option<Duration>) {}
}

/// Nothing here reads the tags, so it passes the facts on as they are.
struct NotedFacts(Arc<TimeoutFacts>);

thread_local! {
    static DESCRIBED: RefCell<Option<Arc<TimeoutFacts>>> = const { RefCell::new(None) };
}

impl start_error::TimeoutFacts for NotedFacts {
    fn request_tags(&self) -> Tags {
        Tags::default()
    }

    fn settled_tags(&self) -> Option<LocalBoxFuture<'static, Tags>> {
        let late_answer = self.0.late_answer.clone()?;
        Some(late_answer.map(|_| Tags::default()).boxed_local())
    }
}

#[derive(Default)]
struct KeptLifecycle {
    lost: RefCell<Vec<Vec<String>>>,
    restarts: Cell<u32>,
}

impl SessionsLifecycle for KeptLifecycle {
    fn host_lost(&self, session_ids: Vec<String>) {
        self.lost.borrow_mut().push(session_ids);
    }

    fn host_restarted(&self) {
        self.restarts.set(self.restarts.get() + 1);
    }
}

struct Rig {
    client: Rc<PtyHostClient>,
    transport: Arc<FakeTransport>,
    lifecycle: Rc<KeptLifecycle>,
}

fn rig(answers: Answers) -> Rig {
    let transport = Arc::new(FakeTransport {
        answers: Mutex::new(answers),
        asked: Mutex::default(),
        on_late: Mutex::default(),
        posted: Mutex::default(),
        listener: Mutex::default(),
        lifecycle: Mutex::default(),
        stopped: Mutex::default(),
        losses: AtomicU64::new(0),
    });
    let client = PtyHostClient::new(
        Arc::clone(&transport) as Arc<dyn HostTransport>,
        Arc::new(TokioClock::from(FIRST_SEND_MS)),
        Rc::new(|facts| {
            DESCRIBED.with(|described| *described.borrow_mut() = Some(Arc::clone(&facts)));
            Rc::new(NotedFacts(facts))
        }),
    );
    let lifecycle = Rc::<KeptLifecycle>::default();
    client.set_lifecycle_handler(Rc::clone(&lifecycle) as Rc<dyn SessionsLifecycle>);
    Rig {
        client,
        transport,
        lifecycle,
    }
}

/// A host that starts everything with this pid.
fn starting(pid: u32) -> Rig {
    rig(Answers::Always(json!({ "ok": true, "pid": pid })))
}

fn params(session_id: &str, host_id: Option<&str>) -> SpawnParams {
    SpawnParams {
        session_id: session_id.to_owned(),
        project_id: "project-1".to_owned(),
        agent_name: None,
        transient: false,
        file: "bash".to_owned(),
        args: Vec::new(),
        cwd: "/mock/project".to_owned(),
        env: IndexMap::default(),
        grid: Grid {
            cols: 100,
            rows: 40,
        },
        carryover_from_session_id: None,
        agent_session_id_known: false,
        exit_sequence: Vec::new(),
        task_id: "task-1".to_owned(),
        host_id: host_id.map(str::to_owned),
        quoted_session_ids: Vec::new(),
    }
}

fn raw_options() -> OffMainPtyOptions {
    OffMainPtyOptions {
        name: "xterm-256color".to_owned(),
        cols: 80,
        rows: 24,
        cwd: "/mock".to_owned(),
        env: IndexMap::default(),
    }
}

fn no_arguments() -> PtyArguments {
    PtyArguments::List(Vec::new())
}

impl Rig {
    async fn emit(&self, event: Value) {
        self.emit_now(event);
        settle().await;
    }

    fn emit_now(&self, event: Value) {
        let listener = lock(&self.transport.listener).clone().unwrap();
        listener(serde_json::from_value(event).unwrap());
    }

    async fn host_down(&self) {
        self.transport.losses.fetch_add(1, Ordering::SeqCst);
        self.hear_host_down().await;
    }

    /// The loss is told, which can come a moment after it.
    async fn hear_host_down(&self) {
        let lifecycle = lock(&self.transport.lifecycle).clone().unwrap();
        lifecycle.host_down(self.transport.losses.load(Ordering::SeqCst));
        settle().await;
    }

    async fn start(&self, session_id: &str, host_id: Option<&str>) -> Rc<RemotePty> {
        self.client
            .start(params(session_id, host_id))
            .await
            .ok()
            .unwrap()
    }

    fn posted(&self) -> Vec<Value> {
        lock(&self.transport.posted).clone()
    }

    fn forget_posted(&self) {
        lock(&self.transport.posted).clear();
    }

    /// The parameters and the time of the last request.
    fn last_asked(&self) -> (&'static str, Value, Option<Duration>) {
        let asked = lock(&self.transport.asked);
        let last = asked.last().unwrap();
        (last.method, last.params.clone(), last.timeout)
    }

    fn end_late(&self, end: LateEnd) {
        let on_late = lock(&self.transport.on_late).take().unwrap();
        on_late(end);
    }

    /// Keeps how the terminal ends.
    fn await_exit(&self, pty: &RemotePty) -> (Rc<RefCell<Vec<PtyExit>>>, PtyDisposable) {
        let exits = Rc::<RefCell<Vec<PtyExit>>>::default();
        let kept = Rc::clone(&exits);
        let listener = Box::new(move |exit| kept.borrow_mut().push(exit));
        (exits, self.client.on_pty_exit(pty.pty_id(), listener))
    }
}

const fn exit(exit_code: i64) -> PtyExit {
    PtyExit {
        exit_code,
        signal: None,
    }
}

fn exit_event(pty: &RemotePty, exit_code: i64) -> Value {
    json!({
        "type": "exit", "ptyId": pty.pty_id().0, "sessionId": pty.session_id(),
        "exitCode": exit_code, "signal": null,
    })
}

#[tokio::test]
async fn a_terminal_on_a_host_has_no_pid_here() {
    on_local_set(async {
        let rig = starting(4321);
        let local = rig.start("local-1", None).await;
        assert_eq!(local.pid(), Some(4321));
        assert_eq!((local.columns(), local.rows()), (100, 40));
        let remote = rig.start("remote-1", Some("host-a")).await;
        assert_eq!(remote.pid(), None);
        assert_eq!(remote.host_id(), Some("host-a"));
    })
    .await;
}

#[tokio::test]
async fn a_terminal_that_ended_takes_no_input_and_no_second_kill() {
    on_local_set(async {
        let rig = starting(99);
        let pty = rig.start("session-1", None).await;
        let pty_id = pty.pty_id().0;
        pty.resize(120, 30).unwrap();
        assert_eq!((pty.columns(), pty.rows()), (120, 30));
        pty.write("hello");
        pty.seal_user_input();
        pty.kill().unwrap();
        assert_eq!(
            rig.posted(),
            [
                json!({ "type": "resizePty", "ptyId": pty_id, "cols": 120, "rows": 30 }),
                json!({ "type": "write", "ptyId": pty_id, "data": "hello" }),
                json!({ "type": "sealUserInput", "ptyId": pty_id }),
                json!({ "type": "kill", "ptyId": pty_id }),
            ]
        );

        rig.emit(exit_event(&pty, 0)).await;
        rig.forget_posted();
        assert_eq!(pty.kill().unwrap_err().code.as_deref(), Some("ESRCH"));
        assert!(pty.resize(80, 24).is_err());
        pty.write("ignored");
        pty.seal_user_input();
        assert!(rig.posted().is_empty());
    })
    .await;
}

#[tokio::test]
async fn the_last_who_waits_for_a_terminal_hears_its_end() {
    on_local_set(async {
        let rig = starting(99);
        let pty = rig.start("session-1", None).await;
        let (first, take_back_first) = rig.await_exit(&pty);
        let (second, _keep) = rig.await_exit(&pty);
        // It is not the first one's any more.
        take_back_first();
        rig.emit(exit_event(&pty, 3)).await;
        assert!(first.borrow().is_empty());
        assert_eq!(*second.borrow(), [exit(3)]);
        assert!(pty.has_exited());

        let pty = rig.start("session-2", None).await;
        let (taken_back, take_back) = rig.await_exit(&pty);
        take_back();
        rig.emit(exit_event(&pty, 3)).await;
        let (later, _keep) = rig.await_exit(&pty);
        settle().await;
        assert!(taken_back.borrow().is_empty());
        assert!(later.borrow().is_empty());
    })
    .await;
}

/// The original's event loop runs the code after a start before it reads the next message.
#[tokio::test]
async fn an_end_that_comes_right_behind_the_start_is_heard_by_who_started_it() {
    on_local_set(async {
        let rig = starting(99);
        let started = rig.client.start(params("session-1", None));
        settle().await;
        rig.emit(json!({
            "type": "exit", "ptyId": 1, "sessionId": "session-1", "exitCode": 7, "signal": null,
        }))
        .await;
        let pty = started.await.ok().unwrap();
        assert!(pty.has_exited());
        let (exits, _keep) = rig.await_exit(&pty);
        assert!(exits.borrow().is_empty(), "never inside the call");
        settle().await;
        assert_eq!(*exits.borrow(), [exit(7)]);
    })
    .await;
}

#[tokio::test]
async fn a_start_the_host_refused_has_its_error_and_the_scrollback() {
    on_local_set(async {
        let rig = rig(Answers::Always(json!({
            "ok": false,
            "error": { "message": "File not found: agy", "code": "ENOENT" },
            "previousScrollback": "earlier",
        })));
        let failure = rig
            .client
            .spawn(params("session-1", None))
            .await
            .err()
            .unwrap();
        assert_eq!(failure.error.error.message, "File not found: agy");
        assert!(failure.error.error.has_code("ENOENT"));
        assert!(failure.error.host_request.is_none());
        assert_eq!(failure.previous_scrollback, "earlier");
        assert!(rig.posted().is_empty(), "it is not running");
    })
    .await;
}

#[tokio::test]
async fn a_start_nobody_answered_fails_and_ends_what_may_still_start() {
    on_local_set(async {
        let rig = rig(Answers::Fails(HostRequestError::exited()));
        for pty_id in 1..=2 {
            let failure = rig
                .client
                .start(params("session-1", None))
                .await
                .err()
                .unwrap();
            assert_eq!(failure.error.error.message, "The pty host exited");
            assert!(matches!(
                failure.error.host_request,
                Some(HostRequestCause::Exited)
            ));
            assert_eq!(failure.previous_scrollback, "");
            assert_eq!(rig.last_asked().1["ptyId"], pty_id);
            let killed = json!({ "type": "kill", "ptyId": pty_id });
            assert_eq!(rig.posted().last(), Some(&killed));
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn each_start_says_when_it_was_sent() {
    on_local_set(async {
        let rig = starting(4242);
        rig.start("session-1", None).await;
        assert_eq!(rig.last_asked().1["sentAtMs"], FIRST_SEND_MS);
        tokio::time::advance(Duration::from_secs(7)).await;
        rig.start("session-2", None).await;
        assert_eq!(rig.last_asked().1["sentAtMs"], FIRST_SEND_MS + 7_000);
    })
    .await;
}

#[tokio::test]
async fn a_start_names_the_call_and_the_wait_the_link_could_not_answer() {
    on_local_set(async {
        let mut unanswered = RemoteError::named(HOST_REQUEST_UNANSWERED_ERROR_NAME, "lost");
        unanswered.host_gap = Some(YesNo::Yes);
        unanswered.host_took_request = Some(YesNo::Yes);
        let rig = rig(Answers::Fails(unanswered.into()));
        let started = rig.client.start(params("remote-1", Some("host-a")));
        let failure = started.await.err().unwrap();
        let wait = host_request_wait_of(&failure.error.error).unwrap();
        assert_eq!(wait.method, "spawn");
        assert_eq!(wait.host_gap, Some(YesNo::Yes));
        assert_eq!(wait.host_took_request, Some(YesNo::Yes));
    })
    .await;
}

fn timed_out() -> Answers {
    Answers::Fails(HostRequestError::Timeout {
        method: "spawn".to_owned(),
        facts: Some(Arc::new(TimeoutFacts {
            method: "spawn".to_owned(),
            timer_late_ms: 0,
            host_held: Arc::new(|| Some(false)),
            late_answer: None,
            exec_queue: None,
        })),
    })
}

/// Starts a session on a host too slow for it, waits, ends the request, and gives what the report hears.
async fn late_answer_after(waited: Duration, end: LateEnd) -> LateAnswer {
    let rig = rig(timed_out());
    let failure = rig
        .client
        .start(params("session-1", None))
        .await
        .err()
        .unwrap();
    assert!(matches!(
        failure.error.host_request,
        Some(HostRequestCause::Timeout(Some(_)))
    ));
    assert_eq!(rig.posted(), [json!({ "type": "kill", "ptyId": 1 })]);
    let facts = DESCRIBED.with(RefCell::take).unwrap();
    settle().await;
    tokio::time::sleep(waited).await;
    settle().await;
    rig.end_late(end);
    facts.late_answer.clone().unwrap().await
}

#[tokio::test(start_paused = true)]
async fn the_report_of_a_start_that_timed_out_hears_what_came_of_it() {
    on_local_set(async {
        let answered = || LateEnd::Answered(Some(json!({ "ok": true, "pid": 77 })));
        let cases = [
            (4_000, answered(), LateOutcome::Late, Some(4_000)),
            (9_000, LateEnd::Failed, LateOutcome::LateError, Some(9_000)),
            (0, LateEnd::Lost, LateOutcome::HostExited, None),
            // Past the bound, the first outcome stands.
            (60_001, answered(), LateOutcome::None, None),
        ];
        for (waited_ms, end, outcome, answered_after_ms) in cases {
            let heard = late_answer_after(Duration::from_millis(waited_ms), end).await;
            assert_eq!(heard.outcome, outcome);
            assert_eq!(
                heard.answered_after_ms.is_some(),
                answered_after_ms.is_some()
            );
            if let (Some(heard), Some(expected)) = (heard.answered_after_ms, answered_after_ms) {
                assert!((expected..expected + 10).contains(&heard), "{heard}");
            }
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_host_far_away_gets_longer_to_start_a_terminal() {
    on_local_set(async {
        let rig = rig(Answers::After(
            Duration::from_secs(20),
            json!({ "ok": true, "pid": 4321 }),
        ));
        let on_host = rig.start("remote-1", Some("host-a")).await;
        assert_eq!(on_host.host_id(), Some("host-a"));

        let sent = tokio::time::Instant::now();
        let failure = rig
            .client
            .start(params("local-1", None))
            .await
            .err()
            .unwrap();
        let waited = sent.elapsed();
        assert!(
            waited >= SPAWN_REQUEST_TIMEOUT
                && waited < SPAWN_REQUEST_TIMEOUT + Duration::from_millis(5)
        );
        assert_eq!(failure.error.error.name, "PtyHostTimeoutError");
    })
    .await;
}

#[tokio::test]
async fn a_question_about_a_session_far_away_outlasts_the_link() {
    on_local_set(async {
        let rig = starting(4321);
        let remote = rig.start("remote-1", Some("host-a")).await;
        let local = rig.start("local-1", None).await;
        let ask_all = |session_id: &str, pty_id| {
            lock(&rig.transport.asked).clear();
            let client = &rig.client;
            // Each is sent at the call.
            drop(client.scrollback(session_id, false));
            drop(client.scrollback_for_renderer(session_id, false, 1, 1));
            drop(client.drain_writes(pty_id));
            drop(client.prompt_draft(session_id));
            drop(client.serialized_frame(session_id, false));
            drop(client.seed_frame(session_id, false, None));
            drop(client.raw_output(session_id, RawScrollbackOptions::default()));
            drop(client.own_raw_output(session_id));
            drop(client.output_peek(session_id));
            drop(client.open_history_view(session_id));
            let asked = lock(&rig.transport.asked);
            asked.iter().map(|asked| asked.timeout).collect::<Vec<_>>()
        };
        let waits = ask_all("remote-1", remote.pty_id());
        assert_eq!(waits.len(), 10);
        assert!(
            waits
                .iter()
                .all(|wait| wait.unwrap() > LINK_REQUEST_TIMEOUT)
        );
        assert_eq!(ask_all("local-1", local.pty_id()), [None; 10]);

        let own = RawScrollbackOptions {
            timeout: Some(Duration::from_millis(500)),
            own_output_only: true,
            ..RawScrollbackOptions::default()
        };
        drop(rig.client.raw_output("remote-1", own));
        let (method, params, timeout) = rig.last_asked();
        assert_eq!(method, "getRawScrollback");
        let of_its_own = json!({ "sessionId": "remote-1", "ownOutputOnly": true });
        assert_eq!(params, of_its_own);
        assert_eq!(timeout, Some(Duration::from_millis(500)));
    })
    .await;
}

#[tokio::test]
async fn an_operation_on_a_host_waits_past_the_link() {
    on_local_set(async {
        let rig = rig(Answers::Always(json!({ "ok": true })));
        let helper = |timeout_ms| RemoteHostRequest::Helper {
            host_id: "host-a".to_owned(),
            method: "runCommand".to_owned(),
            params: json!({}),
            raw: None,
            timeout_ms,
        };
        let transport = rig.client.transport();
        transport.remote(helper(Some(600_000))).await.unwrap();
        assert_eq!(rig.last_asked().2, Some(Duration::from_millis(602_000)));
        transport.remote(helper(None)).await.unwrap();
        assert_eq!(rig.last_asked().2, Some(Duration::from_millis(32_000)));
        let remove = RemoteHostRequest::RemoveHost {
            host_id: "host-a".to_owned(),
        };
        transport.remote(remove).await.unwrap();
        assert_eq!(rig.last_asked().2, None);
    })
    .await;
}

fn adopted(session_id: &str) -> AdoptedSession {
    AdoptedSession {
        session_id: session_id.to_owned(),
        columns: 80,
        rows: 24,
    }
}

#[tokio::test]
async fn only_the_sessions_a_host_gives_back_are_kept() {
    on_local_set(async {
        let rig = rig(Answers::Always(json!([
            { "sessionId": "s1", "rejoined": true },
            { "sessionId": "s2", "rejoined": false },
        ])));
        let sessions = ["s1", "s2", "s3"].map(adopted);
        let adopted = rig
            .client
            .adopt_remote_sessions("host-a", &sessions)
            .await
            .unwrap();
        let (method, params, timeout) = rig.last_asked();
        assert_eq!(method, "remote");
        assert_eq!(params["op"], "adopt");
        assert_eq!(
            params["sessions"][1],
            json!({ "sessionId": "s2", "ptyId": 2 })
        );
        assert!(timeout.unwrap() > 2 * LINK_REQUEST_TIMEOUT);
        let is_back: Vec<_> = adopted
            .iter()
            .map(|(id, pty)| (id.as_str(), pty.is_some()))
            .collect();
        assert_eq!(is_back, [("s1", true), ("s2", false), ("s3", false)]);
        assert_eq!(rig.client.live_remote_sessions("host-a"), ["s1"]);

        *lock(&rig.transport.answers) = Answers::Fails(HostRequestError::exited());
        let sessions = [self::adopted("s4")];
        assert!(
            rig.client
                .adopt_remote_sessions("host-a", &sessions)
                .await
                .is_err()
        );
        assert_eq!(rig.client.live_remote_sessions("host-a"), ["s1"]);

        let back = adopted["s1"].as_ref().unwrap();
        rig.client.forget_remote_pty(back.pty_id());
        assert!(rig.client.live_remote_sessions("host-a").is_empty());
    })
    .await;
}

#[tokio::test]
async fn the_live_terminals_of_one_host_are_listed() {
    on_local_set(async {
        let rig = starting(4321);
        let first = rig.start("a-1", Some("host-a")).await;
        let ended = rig.start("a-2", Some("host-a")).await;
        let second = rig.start("a-3", Some("host-a")).await;
        rig.start("b-1", Some("host-b")).await;
        rig.start("local-1", None).await;
        rig.emit(exit_event(&ended, 0)).await;
        let route = |pty: &RemotePty| RemoteSessionRoute {
            session_id: pty.session_id().to_owned(),
            pty_id: pty.pty_id().0,
        };
        assert_eq!(
            rig.client.live_remote_ptys("host-a"),
            [route(&first), route(&second)]
        );
        assert_eq!(rig.client.live_remote_sessions("host-b"), ["b-1"]);
        assert!(rig.client.live_remote_ptys("host-c").is_empty());
    })
    .await;
}

/// A host ignores each kill after the first, so a later one says nothing about how long the terminal had.
#[tokio::test(start_paused = true)]
async fn a_terminal_keeps_the_time_of_its_first_kill() {
    on_local_set(async {
        let rig = starting(4321);
        rig.start("local-1", None).await;
        let pty = rig.start("a-1", Some("host-a")).await;
        assert_eq!(pty.kill_sent_at_ms(), None);
        pty.kill().unwrap();
        let first = pty.kill_sent_at_ms().unwrap();
        assert!(first >= FIRST_SEND_MS);
        tokio::time::advance(Duration::from_secs(3)).await;
        pty.kill().unwrap();
        assert_eq!(pty.kill_sent_at_ms(), Some(first));

        let live = rig.client.live_remote_ptys_of("host-a");
        assert_eq!(live.len(), 1);
        assert!(Rc::ptr_eq(&live[0], &pty));
        assert!(rig.client.has_live_remote_pty("a-1"));
        assert!(!rig.client.has_live_remote_pty("local-1"));
        rig.emit(exit_event(&pty, 0)).await;
        assert!(!rig.client.has_live_remote_pty("a-1"));
        assert!(rig.client.live_remote_ptys_of("host-a").is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_terminal_its_host_says_is_gone_ends_once() {
    on_local_set(async {
        let rig = starting(4321);
        for (session_id, exit_code, told) in [("a-1", None, -2), ("a-2", Some(129), 129)] {
            let pty = rig.start(session_id, Some("host-a")).await;
            let (exits, _keep) = rig.await_exit(&pty);
            rig.client.settle_gone_remote_pty(&pty, exit_code);
            assert!(pty.has_exited());
            assert_eq!(*exits.borrow(), [exit(told)]);
            assert!(rig.client.live_remote_ptys_of("host-a").is_empty());
            // An exit that comes all the same, and a second look at the host, find nothing.
            rig.emit(exit_event(&pty, 0)).await;
            rig.client.settle_gone_remote_pty(&pty, None);
            assert_eq!(exits.borrow().len(), 1);
        }
    })
    .await;
}

#[tokio::test]
async fn a_host_that_dies_ends_its_own_terminals_and_leaves_those_far_away() {
    on_local_set(async {
        let pids = [501, 502, 503, 504].map(|pid| json!({ "ok": true, "pid": pid }));
        let rig = rig(Answers::InTurn(pids.into()));
        let live = rig.start("live", None).await;
        let ended = rig.start("ended", None).await;
        let remote = rig.start("remote", Some("host-a")).await;
        let spawned = rig
            .client
            .programs()
            .spawn_raw("claude", &no_arguments(), &raw_options());
        let mut raw = spawned.await.unwrap();
        rig.emit(exit_event(&ended, 0)).await;

        let stopped_when_told = Rc::<RefCell<Vec<u32>>>::default();
        let (kept, transport) = (Rc::clone(&stopped_when_told), Arc::clone(&rig.transport));
        let told = Box::new(move |exit: PtyExit| {
            assert_eq!(exit.exit_code, -2);
            kept.borrow_mut().clone_from(&lock(&transport.stopped));
        });
        let _keep_live = rig.client.on_pty_exit(live.pty_id(), told);
        let (remote_exits, _keep) = rig.await_exit(&remote);
        rig.host_down().await;

        assert_eq!(*lock(&rig.transport.stopped), [504, 501]);
        assert_eq!(*stopped_when_told.borrow(), [504, 501]);
        assert_eq!(
            raw.events.recv().await,
            Some(PtyEvent::Exit {
                exit_code: -2,
                signal: None
            })
        );
        assert!(live.has_exited());
        assert!(remote_exits.borrow().is_empty());
        assert!(!remote.has_exited());
        assert_eq!(*rig.lifecycle.lost.borrow(), [vec!["live".to_owned()]]);

        let lifecycle = lock(&rig.transport.lifecycle).clone().unwrap();
        lifecycle.host_up(false);
        lifecycle.host_up(true);
        settle().await;
        assert_eq!(rig.lifecycle.restarts.get(), 1);
    })
    .await;
}

#[tokio::test]
async fn sessions_an_ssh_host_lost_end_before_the_event_is_told() {
    on_local_set(async {
        let rig = starting(4321);
        let lost = rig.start("remote-1", Some("host-a")).await;
        let kept = rig.start("remote-2", Some("host-a")).await;
        let local = rig.start("local-1", None).await;
        let (exits, _keep) = rig.await_exit(&lost);
        let told = Rc::<Cell<u32>>::default();
        let (counted, ended) = (Rc::clone(&told), Rc::clone(&lost));
        rig.client.set_event_handler(move |event| {
            assert!(matches!(event, HostEvent::RemoteSessions { .. }));
            assert!(ended.has_exited());
            counted.set(counted.get() + 1);
        });
        let event = |lost: &[&str]| {
            json!({
                "type": "remoteSessions", "hostId": "host-a", "lost": lost, "adoptable": [],
            })
        };
        // A terminal on this computer is not the host's to lose.
        rig.emit(event(&["remote-1", "local-1"])).await;
        rig.emit(event(&[])).await;
        assert_eq!(*exits.borrow(), [exit(-2)]);
        assert!(!kept.has_exited() && !local.has_exited());
        assert!(lock(&rig.transport.stopped).is_empty());
        assert_eq!(*rig.lifecycle.lost.borrow(), [vec!["remote-1".to_owned()]]);
        assert_eq!(told.get(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_listener_that_panics_keeps_the_news_from_nobody_else() {
    on_local_set(async {
        let rig = starting(4321);
        let broken = [rig.start("s1", None).await, rig.start("s2", None).await];
        let _keep = broken.each_ref().map(|pty| {
            let panics = Box::new(|_| panic!("a defect of the app"));
            rig.client.on_pty_exit(pty.pty_id(), panics)
        });
        let last = rig.start("s3", None).await;
        let (exits, _keep) = rig.await_exit(&last);
        rig.emit(exit_event(&broken[0], 0)).await;
        rig.host_down().await;
        assert_eq!(*exits.borrow(), [exit(-2)]);
        let lost = ["s2", "s3"].map(str::to_owned).to_vec();
        assert_eq!(*rig.lifecycle.lost.borrow(), [lost]);

        rig.client
            .set_event_handler(|_| panic!("another defect of the app"));
        rig.emit(json!({ "type": "outputSeen", "sessionId": "s1", "chunks": 1 }))
            .await;
        let after = rig.start("s4", None).await;
        let (exits, _keep) = rig.await_exit(&after);
        rig.emit(exit_event(&after, 0)).await;
        assert_eq!(*exits.borrow(), [exit(0)]);
    })
    .await;
}

#[tokio::test]
async fn who_hears_of_a_lost_session_can_stop_waiting_for_the_next() {
    on_local_set(async {
        let rig = starting(4321);
        let first = rig.start("remote-1", Some("host-a")).await;
        let second = rig.start("remote-2", Some("host-a")).await;
        let (exits, keep) = rig.await_exit(&second);
        let stop_waiting = Box::new(move |_| keep());
        let _keep = rig.client.on_pty_exit(first.pty_id(), stop_waiting);
        let lost = ["remote-1", "remote-2"];
        rig.emit(
            json!({ "type": "remoteSessions", "hostId": "host-a", "lost": lost, "adoptable": [] }),
        )
        .await;
        assert!(second.has_exited());
        assert!(exits.borrow().is_empty());
    })
    .await;
}

#[tokio::test]
async fn an_exit_can_have_only_a_signal() {
    on_local_set(async {
        let rig = starting(99);
        let pty = rig.start("session-1", None).await;
        let (exits, _keep) = rig.await_exit(&pty);
        rig.emit(json!({
            "type": "exit", "ptyId": 1, "sessionId": "session-1", "exitCode": 0, "signal": 15,
        }))
        .await;
        let killed = PtyExit {
            exit_code: 0,
            signal: Some(15),
        };
        assert_eq!(*exits.borrow(), [killed]);
    })
    .await;
}

#[tokio::test]
async fn an_answer_about_processes_is_told_when_it_comes_too_late() {
    on_local_set(async {
        let rig = rig(Answers::Fails(HostRequestError::timeout(
            "reapTaggedProcesses",
        )));
        let transport = rig.client.transport();
        let wait = Duration::from_millis(5_000);
        let killed = Arc::<Mutex<Vec<Value>>>::default();

        let reap: TaggedReapRequest =
            serde_json::from_value(json!({ "tasks": [], "mainPid": 1000, "stop": true })).unwrap();
        let answer = serde_json::to_value(TaggedReapResult {
            killed_pids: vec![7, 8],
            ..TaggedReapResult::default()
        })
        .unwrap();
        for (end, told) in [
            (LateEnd::Answered(Some(answer.clone())), vec![answer]),
            (
                LateEnd::Answered(Some(json!("no answer of this kind"))),
                vec![json!("TypeError")],
            ),
            (LateEnd::Failed, vec![]),
            (LateEnd::Lost, vec![]),
        ] {
            let kept = Arc::clone(&killed);
            let hear = Box::new(move |late: Result<TaggedReapResult, HostRequestError>| {
                let told = late.map(|late| serde_json::to_value(late).unwrap());
                lock(&kept).push(told.unwrap_or_else(|error| json!(error.name())));
            });
            let asked = transport.reap_tagged_processes(reap.clone(), wait, Some(hear));
            assert!(asked.await.is_err());
            assert_eq!(rig.last_asked().2, Some(wait));
            rig.end_late(end);
            assert_eq!(std::mem::take(&mut *lock(&killed)), told);
        }

        let stop: StopProcessRequest =
            serde_json::from_value(json!({ "pid": 4242, "startKey": "start-4242", "mainPid": 1 }))
                .unwrap();
        let hear = Box::new(|_| panic!("it ends nothing here"));
        assert!(
            transport
                .stop_reported_process(stop.clone(), wait, Some(hear))
                .await
                .is_err()
        );
        assert_eq!(rig.last_asked().0, "stopReportedProcess");
        assert!(lock(&rig.transport.on_late).is_some());
        // Nobody who wants to hear of it, nothing to keep.
        assert!(
            transport
                .stop_reported_process(stop, wait, None)
                .await
                .is_err()
        );
        assert!(lock(&rig.transport.on_late).is_none());
    })
    .await;
}

#[tokio::test]
async fn a_screen_can_be_asked_for_as_it_is_now() {
    on_local_set(async {
        let rig = rig(Answers::Always(json!("SCREEN")));
        let params = json!({ "sessionId": "s", "settle": false });
        assert_eq!(rig.client.scrollback("s", false).await.unwrap(), "SCREEN");
        assert_eq!(rig.last_asked(), ("getScrollback", params.clone(), None));
        assert_eq!(
            rig.client.serialized_frame("s", false).await.unwrap(),
            "SCREEN"
        );
        assert_eq!(rig.last_asked(), ("getSerializedFrame", params, None));
    })
    .await;
}

#[tokio::test]
async fn the_raw_output_is_asked_for_with_what_was_set_and_nothing_else() {
    on_local_set(async {
        let rig = rig(Answers::Always(json!("ring")));
        let ask = async |timeout_ms: Option<u64>, tail: Option<f64>| {
            let options = RawScrollbackOptions {
                timeout: timeout_ms.map(Duration::from_millis),
                tail_chars: tail.map(Number::new),
                own_output_only: false,
            };
            assert_eq!(rig.client.raw_output("s", options).await.unwrap(), "ring");
            let (method, params, timeout) = rig.last_asked();
            assert_eq!(method, "getRawScrollback");
            (params, timeout)
        };
        let wait = Some(Duration::from_millis(5));
        assert_eq!(ask(None, None).await, (json!({ "sessionId": "s" }), None));
        assert_eq!(
            ask(Some(5), None).await,
            (json!({ "sessionId": "s" }), wait)
        );
        let with_tail = |tail: u32| json!({ "sessionId": "s", "tailChars": tail });
        assert_eq!(ask(None, Some(10.0)).await, (with_tail(10), None));
        assert_eq!(ask(None, Some(0.0)).await, (with_tail(0), None));
        assert_eq!(ask(Some(5), Some(10.0)).await, (with_tail(10), wait));

        assert_eq!(rig.client.own_raw_output("s").await.unwrap(), "ring");
        let own = json!({ "sessionId": "s", "ownOutputOnly": true });
        assert_eq!(rig.last_asked().1, own);
        assert_eq!(
            rig.client.raw_scrollback("s").await.as_deref(),
            Some("ring")
        );
        *lock(&rig.transport.answers) = Answers::Fails(HostRequestError::exited());
        assert_eq!(rig.client.raw_scrollback("s").await, None);
    })
    .await;
}

#[tokio::test]
async fn a_screen_is_asked_for_with_its_depth() {
    on_local_set(async {
        let answer =
            json!({ "frame": "GRID", "barrierOffset": 42, "settleMs": 5, "serializeMs": 2 });
        let rig = rig(Answers::Always(answer));
        let cases = [
            (
                Some(0),
                json!({ "sessionId": "s", "settle": true, "scrollbackLines": 0 }),
            ),
            (
                Some(320),
                json!({ "sessionId": "s", "settle": true, "scrollbackLines": 320 }),
            ),
            (None, json!({ "sessionId": "s", "settle": true })),
        ];
        for (depth, params) in cases {
            let frame = rig.client.seed_frame("s", true, depth).await.unwrap();
            assert_eq!((frame.frame.as_str(), frame.barrier_offset), ("GRID", 42));
            assert_eq!(rig.last_asked(), ("getSeedFrame", params, None));
        }
    })
    .await;
}

#[tokio::test]
async fn the_questions_about_tasks_keep_the_time_they_are_given() {
    on_local_set(async {
        let rig = rig(Answers::Always(json!({
            "found": ["claude.exe"], "stillRunning": [], "waitedMs": 1200,
        })));
        let transport = rig.client.transport();
        let tasks = vec!["task-a".to_owned(), "task-b".to_owned()];
        let answer = transport.await_agent_exit(tasks, Duration::from_millis(13_000));
        assert_eq!(answer.await.unwrap().found, ["claude.exe"]);
        assert_eq!(
            rig.last_asked(),
            (
                "awaitAgentExit",
                json!({ "taskIds": ["task-a", "task-b"] }),
                Some(Duration::from_millis(13_000))
            )
        );

        *lock(&rig.transport.answers) = Answers::Always(json!({ "entries": [], "failed": false }));
        let probe: TaskProbeRequest = serde_json::from_value(json!({
            "tasks": [], "mainPid": 1000, "readConnections": true,
        }))
        .unwrap();
        let answer = transport.probe_task_processes(probe, Duration::from_millis(5_000));
        assert!(!answer.await.unwrap().failed);
        let (method, params, timeout) = rig.last_asked();
        assert_eq!(
            (method, timeout),
            ("probeTaskProcesses", Some(Duration::from_millis(5_000)))
        );
        assert_eq!(params["mainPid"], 1000);

        let unsupported = json!({ "outcome": "unsupported", "errorName": null });
        *lock(&rig.transport.answers) = Answers::Always(unsupported.clone());
        let checked = transport
            .check_app_nap(Duration::from_millis(3_000))
            .await
            .unwrap();
        assert_eq!(serde_json::to_value(checked).unwrap(), unsupported);
        assert_eq!(
            rig.last_asked(),
            (
                "appNapSelfCheck",
                json!({}),
                Some(Duration::from_millis(3_000))
            )
        );

        *lock(&rig.transport.answers) = Answers::Always(json!([]));
        assert!(transport.list_processes(None).await.unwrap().is_empty());
        assert_eq!(rig.last_asked(), ("listProcesses", json!({}), None));
        assert!(transport.list_processes(Some(7)).await.unwrap().is_empty());
        assert_eq!(rig.last_asked().1, json!({ "shellPid": 7 }));

        let census =
            kangentic_pty_output::process_tag::census::HostMemoryCensus::empty(false, false);
        *lock(&rig.transport.answers) = Answers::Always(serde_json::to_value(&census).unwrap());
        let asked = kangentic_pty_output::process_tag::census::HostMemoryCensusRequest {
            electron_pids: vec![900],
            agent_process_names: vec!["claude".to_owned()],
        };
        let answer = transport.census_host_memory(asked, Duration::from_millis(4_000));
        assert_eq!(answer.await.unwrap(), census);
        let params = json!({ "electronPids": [900], "agentProcessNames": ["claude"] });
        assert_eq!(
            rig.last_asked(),
            (
                "censusHostMemory",
                params,
                Some(Duration::from_millis(4_000))
            )
        );
    })
    .await;
}

#[tokio::test]
async fn a_terminal_without_a_session_fails_as_unreachable_only_when_nobody_answered() {
    on_local_set(async {
        let rig = rig(Answers::Fails(HostRequestError::timeout("spawnRaw")));
        let spawner = rig.client.programs().pty_spawner();
        let failure = spawner("agy", &no_arguments(), &raw_options())
            .await
            .err()
            .unwrap();
        let PtyError::HostUnavailable(message) = failure else {
            panic!("the host did not answer");
        };
        assert_eq!(message, "The pty host did not answer spawnRaw in time");
        assert_eq!(rig.last_asked().2, Some(SPAWN_REQUEST_TIMEOUT));
        assert_eq!(rig.posted(), [json!({ "type": "kill", "ptyId": 1 })]);

        let refusal =
            json!({ "ok": false, "error": { "message": "File not found: agy", "code": "ENOENT" } });
        *lock(&rig.transport.answers) = Answers::Always(refusal);
        let programs = rig.client.programs();
        let failure = programs
            .spawn_raw("agy", &no_arguments(), &raw_options())
            .await;
        let Err(RawSpawnError::Refused(error)) = failure else {
            panic!("the host refused");
        };
        assert_eq!(error.message, "File not found: agy");
        assert!(error.has_code("ENOENT"));
        let failure = spawner("agy", &no_arguments(), &raw_options())
            .await
            .err()
            .unwrap();
        assert!(
            matches!(&failure, PtyError::Failed(message) if message == "File not found: agy"),
            "{failure:?}"
        );

        // A command line reaches the host as one text, and a wait nobody can answer any more ends.
        *lock(&rig.transport.answers) = Answers::Never;
        let line = PtyArguments::Line("-p \"what changed\"".to_owned());
        let opened = programs.spawn_raw("agy", &line, &raw_options()).await;
        let Err(RawSpawnError::HostUnavailable(message)) = opened else {
            panic!("nobody answered");
        };
        assert_eq!(message, HostRequestError::exited().to_string());
        assert_eq!(rig.last_asked().1["args"], "-p \"what changed\"");
    })
    .await;
}

/// The host tells what a terminal prints right behind its answer.
#[tokio::test]
async fn a_terminal_without_a_session_loses_nothing_that_comes_right_behind_its_start() {
    on_local_set(async {
        let rig = starting(777);
        let opening = rig
            .client
            .programs()
            .spawn_raw("claude", &no_arguments(), &raw_options());
        settle().await;
        rig.emit_now(json!({ "type": "rawData", "ptyId": 1, "data": "Select model" }));
        rig.emit_now(json!({ "type": "rawExit", "ptyId": 1, "exitCode": 0, "signal": null }));
        let mut raw = opening.await.unwrap();
        assert_eq!(raw.handle.pid(), 777);
        assert_eq!(
            raw.events.recv().await,
            Some(PtyEvent::Data("Select model".to_owned()))
        );
        let ended = PtyEvent::Exit {
            exit_code: 0,
            signal: None,
        };
        assert_eq!(raw.events.recv().await, Some(ended));
        assert_eq!(raw.events.recv().await, None);
        raw.handle.write("late");
        raw.handle.resize(80, 24);
        raw.handle.kill();
        assert!(rig.posted().is_empty());
    })
    .await;
}

fn cli_options() -> SpawnOptions {
    SpawnOptions {
        cwd: Some("/work".to_owned()),
        env: [("PATH".to_owned(), "/bin".to_owned())]
            .into_iter()
            .collect(),
        ..SpawnOptions::default()
    }
}

fn run(rig: &Rig, options: &SpawnOptions) -> Child {
    rig.client.programs().spawn_cli("claude", &[], options)
}

fn told(child: &mut Child) -> Vec<String> {
    let mut told = Vec::new();
    while let Ok(event) = child.events.try_recv() {
        let ended = |status: &kangentic_agent_common::process::ExitStatus| {
            format!("{:?} {:?}", status.code, status.signal.as_deref())
        };
        told.push(match event {
            ChildEvent::Spawned => format!("spawn {:?}", child.handle.pid()),
            ChildEvent::Stdout(data) => format!("stdout {}", String::from_utf8(data).unwrap()),
            ChildEvent::Stderr(data) => format!("stderr {}", String::from_utf8(data).unwrap()),
            ChildEvent::StdinFailed(error) => format!("stdin {}", error.message),
            ChildEvent::Failed(error) => {
                format!("error {} {:?}", error.message, error.code.as_deref())
            }
            ChildEvent::Exit(status) => format!("exit {}", ended(&status)),
            ChildEvent::Close(status) => format!("close {}", ended(&status)),
        });
    }
    told
}

const LOST: [&str; 3] = [
    "error The pty host stopped while the agent was running None",
    "exit None Some(\"SIGKILL\")",
    "close None Some(\"SIGKILL\")",
];

#[tokio::test]
async fn a_program_is_there_before_the_host_has_started_it() {
    on_local_set(async {
        let rig = starting(1);
        let arguments = ["-p".to_owned()];
        let child = rig
            .client
            .programs()
            .spawn_cli("claude", &arguments, &cli_options());
        assert_eq!(child.handle.pid(), None);
        assert!(child.handle.is_hosted());
        let params = json!({
            "processId": 1, "command": "claude", "args": ["-p"], "cwd": "/work", "shell": false,
            "env": { "PATH": "/bin" }, "detached": false,
        });
        assert_eq!(
            rig.posted(),
            [json!({ "type": "cliSpawn", "params": params })]
        );

        rig.forget_posted();
        let asked = SpawnOptions {
            stdio: ChildStdio::Ignore,
            windows_hide: false,
            outlives_app: true,
            stdin_file: Some("/work/input.bin".to_owned()),
            user_command: true,
            windows_verbatim_arguments: true,
            detached: true,
            shell: true,
            caller: Some("script".to_owned()),
            ..cli_options()
        };
        run(&rig, &asked);
        let params = &rig.posted()[0]["params"];
        assert_eq!(params["stdio"], "ignore");
        assert_eq!(params["windowsHide"], false);
        assert_eq!(params["outlivesApp"], true);
        assert_eq!(params["stdinFile"], "/work/input.bin");
        for set in [
            "userCommand",
            "windowsVerbatimArguments",
            "detached",
            "shell",
        ] {
            assert_eq!(params[set], true, "{set}");
        }
        assert_eq!(params["caller"], "script");
    })
    .await;
}

#[tokio::test]
async fn a_program_tells_what_the_host_tells_of_it_until_it_is_closed() {
    on_local_set(async {
        let rig = starting(1);
        let mut child = run(&rig, &cli_options());
        for event in [
            json!({ "type": "cliSpawned", "processId": 1, "pid": 4321 }),
            json!({ "type": "cliData", "processId": 1, "stream": "stdout", "data": b"hello " }),
            json!({ "type": "cliData", "processId": 1, "stream": "stderr", "data": b"warn" }),
            json!({ "type": "cliData", "processId": 1, "stream": "stdout", "data": b"world" }),
            json!({ "type": "cliExit", "processId": 1, "code": 0, "signal": null }),
            json!({ "type": "cliClose", "processId": 1, "code": 0, "signal": null }),
            json!({ "type": "cliData", "processId": 1, "stream": "stdout", "data": b"late" }),
        ] {
            rig.emit_now(event);
        }
        assert_eq!(
            told(&mut child),
            [
                "spawn Some(4321)",
                "stdout hello ",
                "stderr warn",
                "stdout world",
                "exit Some(0) None",
                "close Some(0) None",
            ]
        );
        assert_eq!(child.handle.exit_status().code, Some(0));

        let mut missing = run(&rig, &cli_options());
        let error = json!({ "message": "spawn missing-cli ENOENT", "code": "ENOENT" });
        rig.emit_now(json!({ "type": "cliError", "processId": 2, "error": error }));
        rig.emit_now(json!({ "type": "cliClose", "processId": 2, "code": null, "signal": null }));
        assert_eq!(
            told(&mut missing),
            [
                "error spawn missing-cli ENOENT Some(\"ENOENT\")",
                "close None None"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_input_of_a_program_ends_once() {
    on_local_set(async {
        let rig = starting(1);
        let child = run(&rig, &cli_options());
        rig.forget_posted();
        child.handle.write_stdin(b"{\"type\":\"user\"}\n");
        child.handle.end_stdin();
        child.handle.end_stdin();
        child.handle.write_stdin(b"after end");
        assert_eq!(
            rig.posted(),
            [
                json!({ "type": "cliWrite", "processId": 1, "data": "{\"type\":\"user\"}\n" }),
                json!({ "type": "cliEndInput", "processId": 1 }),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_program_is_stopped_until_it_exited_and_its_tree_until_it_closed() {
    on_local_set(async {
        let rig = starting(1);
        let child = run(&rig, &cli_options());
        rig.forget_posted();
        child.handle.stop_tree(CliStopMode::Tree);
        assert!(child.handle.kill(Signal::Terminate));
        child.handle.stop_tree(CliStopMode::Process);
        rig.emit_now(json!({ "type": "cliExit", "processId": 1, "code": 0, "signal": null }));
        child.handle.stop_tree(CliStopMode::Tree);
        child.handle.stop_tree(CliStopMode::Process);
        child.handle.stop_tree(CliStopMode::TreeNow);
        rig.emit_now(json!({ "type": "cliClose", "processId": 1, "code": 0, "signal": null }));
        child.handle.stop_tree(CliStopMode::TreeNow);
        assert_eq!(
            rig.posted(),
            [
                json!({ "type": "cliStop", "processId": 1 }),
                json!({ "type": "cliStop", "processId": 1 }),
                json!({ "type": "cliStop", "processId": 1, "mode": "process" }),
                json!({ "type": "cliStop", "processId": 1, "mode": "treeNow" }),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_host_that_dies_fails_every_program_and_stops_what_does_not_outlive_the_app() {
    on_local_set(async {
        let rig = starting(1);
        let mut running = run(&rig, &cli_options());
        let mut finished = run(&rig, &cli_options());
        let outlives = SpawnOptions {
            outlives_app: true,
            ..cli_options()
        };
        let mut outliving = run(&rig, &outlives);
        rig.emit_now(json!({ "type": "cliSpawned", "processId": 1, "pid": 501 }));
        rig.emit_now(json!({ "type": "cliClose", "processId": 2, "code": 0, "signal": null }));
        rig.emit_now(json!({ "type": "cliSpawned", "processId": 3, "pid": 503 }));
        for child in [&mut running, &mut finished, &mut outliving] {
            told(child);
        }
        rig.host_down().await;
        assert_eq!(told(&mut running), LOST);
        assert_eq!(told(&mut outliving), LOST);
        assert!(told(&mut finished).is_empty());
        assert_eq!(*lock(&rig.transport.stopped), [501]);
    })
    .await;
}

#[tokio::test]
async fn a_program_that_exited_before_its_host_died_keeps_its_exit() {
    on_local_set(async {
        let rig = starting(1);
        let mut child = run(&rig, &cli_options());
        rig.emit_now(json!({ "type": "cliSpawned", "processId": 1, "pid": 501 }));
        rig.emit_now(json!({ "type": "cliExit", "processId": 1, "code": 0, "signal": null }));
        told(&mut child);
        rig.forget_posted();
        rig.host_down().await;
        assert_eq!(told(&mut child), [LOST[0], LOST[2]]);
        assert_eq!(child.handle.exit_status().code, Some(0));
        assert!(lock(&rig.transport.stopped).is_empty());
        // A lost program is not started again: its answer would be paid for twice.
        assert!(rig.posted().is_empty());
    })
    .await;
}

/// The transport tells of a loss on a thread of its own, so a start can go out before or after it is heard.
#[tokio::test]
async fn a_program_ends_with_the_host_its_start_went_to() {
    on_local_set(async {
        let rig = starting(1);
        let mut before = run(&rig, &cli_options());
        rig.transport.losses.store(1, Ordering::SeqCst);
        let mut after = run(&rig, &cli_options());
        rig.hear_host_down().await;
        assert_eq!(told(&mut before), LOST);
        assert!(told(&mut after).is_empty());
        rig.emit_now(json!({ "type": "cliSpawned", "processId": 2, "pid": 502 }));
        assert_eq!(told(&mut after), ["spawn Some(502)"]);

        // Its start went out before the loss, which was heard before the start had been noted.
        rig.transport.losses.store(0, Ordering::SeqCst);
        let mut between = run(&rig, &cli_options());
        assert_eq!(told(&mut between), LOST);
    })
    .await;
}

/// The host has a folder of its own, so a program the app names none for starts in the app's.
#[tokio::test]
async fn a_program_with_no_folder_of_its_own_starts_in_the_folder_of_the_app() {
    on_local_set(async {
        let rig = starting(1);
        let _child = run(&rig, &SpawnOptions::default());
        let here = std::env::current_dir().unwrap();
        let sent = &rig.posted()[0]["params"]["cwd"];
        assert_eq!(sent, &json!(here.to_string_lossy()));
    })
    .await;
}

#[tokio::test]
async fn a_program_run_to_its_end_answers_what_it_printed_or_why_it_failed() {
    on_local_set(async {
        let rig = rig(Answers::Always(
            json!({ "ok": true, "stdout": "out", "stderr": "" }),
        ));
        let exec = rig.client.programs().executor();
        let request = || HostExecRequest {
            command: kangentic_agent_common::utility_process::off_main_exec::ExecCommand::Line(
                "git status".to_owned(),
            ),
            options: ExecOptions::default(),
            caller: None,
        };
        let wait = Duration::from_millis(9_000);
        assert_eq!(exec(request(), wait).await.unwrap().stdout, "out");
        let (method, params, timeout) = rig.last_asked();
        assert_eq!((method, timeout), ("exec", Some(wait)));
        assert_eq!(params["kind"], "exec");
        assert_eq!(params["command"], "git status");

        *lock(&rig.transport.answers) = Answers::Always(json!({
            "ok": false,
            "error": {
                "message": "Command failed", "exitCode": 1, "killed": false, "signal": null,
                "stdout": "", "stderr": "fatal",
            },
        }));
        let Err(ExecError::Failed(failure)) = exec(request(), wait).await else {
            panic!("the program failed");
        };
        assert_eq!(
            (failure.exit_code, failure.stderr.as_str()),
            (Some(1), "fatal")
        );

        *lock(&rig.transport.answers) = Answers::Fails(HostRequestError::timeout("exec"));
        assert!(matches!(
            exec(request(), wait).await,
            Err(ExecError::HostTimeout { method }) if method == "exec"
        ));
        *lock(&rig.transport.answers) = Answers::Fails(HostRequestError::exited());
        assert!(matches!(
            exec(request(), wait).await,
            Err(ExecError::HostExited(_))
        ));
        let refused = kangentic_remote_link::error::RemoteError::new("no such method");
        *lock(&rig.transport.answers) = Answers::Fails(HostRequestError::Refused(refused));
        assert!(matches!(
            exec(request(), wait).await,
            Err(ExecError::Other(message)) if message == "no such method"
        ));
    })
    .await;
}

#[tokio::test]
async fn a_new_size_of_a_session_reaches_the_host() {
    on_local_set(async {
        let rig = starting(1);
        let grid = Grid {
            cols: 190,
            rows: 30,
        };
        SessionHost::resize_session(&*rig.client, "session-1", grid);
        let told =
            json!({ "type": "resizeBuffer", "sessionId": "session-1", "cols": 190, "rows": 30 });
        assert_eq!(rig.posted(), [told]);
    })
    .await;
}

#[tokio::test]
async fn a_start_whose_client_goes_ends_with_a_failure() {
    on_local_set(async {
        let rig = rig(Answers::Never);
        let starting = rig.client.start(params("session-1", None));
        drop(rig);
        let failure = tokio::time::timeout(Duration::from_secs(30), starting)
            .await
            .unwrap()
            .err()
            .unwrap();
        assert_eq!(failure.error.error.message, "The pty host exited");
    })
    .await;
}

fn kept(pty_id: u64, session_id: &str) -> KeptTerminal {
    KeptTerminal {
        pty_id,
        session_id: session_id.to_owned(),
        pid: 77,
        columns: 120,
        rows: 30,
    }
}

/// The app was replaced, and the host kept its terminals.
#[tokio::test]
async fn a_kept_terminal_is_held_with_its_news_until_its_session_is_there() {
    on_local_set(async {
        let rig = starting(4321);
        let heard = Rc::<RefCell<Vec<HostEvent>>>::default();
        let hears = Rc::clone(&heard);
        rig.client
            .set_event_handler(move |event| hears.borrow_mut().push(event));
        let last = LastNumbers {
            pty_id: 7,
            ..LastNumbers::default()
        };
        rig.client.hold_kept(last, vec![kept(7, "kept-1")]);
        let pty = rig.client.held_terminal("kept-1").unwrap();
        assert_eq!((pty.pty_id(), pty.pid()), (PtyId(7), Some(77)));
        assert_eq!((pty.columns(), pty.rows()), (120, 30));
        assert!(rig.client.held_terminal("other").is_none());

        // A number that is used twice would type into the wrong terminal.
        assert_eq!(rig.start("new-1", None).await.pty_id(), PtyId(8));

        rig.emit(exit_event(&pty, 3)).await;
        assert!(heard.borrow().is_empty(), "nobody knows the session yet");
        let (exits, _stop) = rig.await_exit(&pty);
        settle().await;
        assert_eq!(
            *exits.borrow(),
            [exit(3)],
            "its end is told to who comes late"
        );
        rig.client.release_held("kept-1");
        assert!(rig.client.held_terminal("kept-1").is_none());
        assert!(rig.client.release_held("kept-1").is_empty());
    })
    .await;
}
