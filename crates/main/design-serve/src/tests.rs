//! Recordings of the original for the texts and for whole starts, and the cases of
//! `tests/unit/design-serve.test.ts` for what happens when. Nothing is run or listened to here.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

use kangentic_port_fixtures::load;
use serde_json::Value;
use tokio::sync::{Notify, watch};

use super::*;
use crate::error::PlainError;
use crate::test_support::Reports;

const PROJECT: &str = "project-1";
const PROJECT_PATH: &str = "/projects/app";
const TASK: &str = "task-1";
const LANE: &str = "lane-design";
const COMMIT: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
const URL: &str = "http://127.0.0.1:7123/demo/";
/// 2026-12-18T10:00:00.000Z
const START_MS: i64 = 1_797_588_000_000;

/// A place where a fake waits while it is closed.
struct Gate {
    open: watch::Sender<bool>,
    reached: AtomicUsize,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            open: watch::Sender::new(true),
            reached: AtomicUsize::new(0),
        }
    }
}

impl Gate {
    async fn pass(&self) {
        let mut open = self.open.subscribe();
        self.reached.fetch_add(1, Ordering::SeqCst);
        open.wait_for(|open| *open).await.unwrap();
    }

    fn close(&self) {
        self.open.send_replace(false);
    }

    fn open(&self) {
        self.open.send_replace(true);
    }

    async fn is_reached(&self, times: usize) {
        until(|| self.reached.load(Ordering::SeqCst) >= times).await;
    }
}

/// Waits for what another task does.
async fn until(is_so: impl Fn() -> bool) {
    let waiting = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("it never came to that");
}

type OnSpawn = Box<dyn Fn(&str) -> Result<(), Cause> + Send + Sync>;

/// The original test's `makeHarness`.
struct FakeDeps {
    port: Option<u16>,
    build: Mutex<Result<WorktreeBuild, Cause>>,
    has_target: AtomicBool,
    /// The column the task is in now.
    lane: Mutex<&'static str>,
    cannot_read_config: AtomicBool,
    cannot_end: AtomicBool,
    listening: AtomicBool,
    /// Why nobody can be asked whether it listens.
    unlistenable: Option<String>,
    clock: AtomicI64,
    /// How far each sleep moves the clock. 0 makes a sleep wait for [`Self::tick`].
    slept_ms: i64,
    sleeping: AtomicUsize,
    wake: Notify,
    port_gate: Gate,
    build_gate: Gate,
    shell_gate: Gate,
    end_gate: Gate,
    spawn_gate: Gate,
    listen_gate: Gate,
    release_gate: Gate,
    on_spawn: Mutex<Option<OnSpawn>>,
    on_subscribe: Mutex<Option<OnSpawn>>,
    spawned: Mutex<Vec<SpawnSessionInput>>,
    ended: Mutex<Vec<String>>,
    released: Mutex<Vec<String>>,
    /// Each page that was closed, and how many sessions had ended by then.
    closed_browsers: Mutex<Vec<(String, String, usize)>>,
    subscribed: AtomicUsize,
    unsubscribed: Arc<AtomicUsize>,
}

impl Default for FakeDeps {
    fn default() -> Self {
        Self {
            port: Some(7123),
            build: Mutex::new(Ok(WorktreeBuild {
                commit: COMMIT.to_owned(),
                dirty: false,
                diff_hash: None,
            })),
            has_target: AtomicBool::new(true),
            lane: Mutex::new(LANE),
            cannot_read_config: AtomicBool::new(false),
            cannot_end: AtomicBool::new(false),
            on_subscribe: Mutex::default(),
            listening: AtomicBool::new(false),
            unlistenable: None,
            clock: AtomicI64::new(START_MS),
            slept_ms: 0,
            sleeping: AtomicUsize::new(0),
            wake: Notify::new(),
            port_gate: Gate::default(),
            build_gate: Gate::default(),
            shell_gate: Gate::default(),
            end_gate: Gate::default(),
            spawn_gate: Gate::default(),
            listen_gate: Gate::default(),
            release_gate: Gate::default(),
            on_spawn: Mutex::default(),
            spawned: Mutex::default(),
            ended: Mutex::default(),
            released: Mutex::default(),
            closed_browsers: Mutex::default(),
            subscribed: AtomicUsize::new(0),
            unsubscribed: Arc::default(),
        }
    }
}

impl FakeDeps {
    fn listens(&self, listening: bool) {
        self.listening.store(listening, Ordering::SeqCst);
    }

    async fn is_polling(&self) {
        until(|| self.sleeping.load(Ordering::SeqCst) > 0).await;
    }

    fn tick(&self) {
        self.wake.notify_waiters();
    }

    fn session(&self, index: usize) -> String {
        self.spawned.lock().unwrap()[index].id.clone().unwrap()
    }

    fn spawns(&self) -> usize {
        self.spawned.lock().unwrap().len()
    }

    fn ended(&self) -> Vec<String> {
        self.ended.lock().unwrap().clone()
    }

    fn released(&self) -> Vec<String> {
        let mut released = self.released.lock().unwrap().clone();
        released.sort();
        released
    }

    fn closed_browsers(&self) -> Vec<(String, String, usize)> {
        self.closed_browsers.lock().unwrap().clone()
    }
}

fn serve_config() -> BoardServeConfig {
    BoardServeConfig {
        command: "npm run serve -- --port {{port}} --label {{other}}".to_owned(),
        url: "http://127.0.0.1:{{port}}/demo/".to_owned(),
    }
}

impl DesignServeDeps for FakeDeps {
    fn serve_for(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause> {
        if self.cannot_read_config.load(Ordering::SeqCst) {
            return Err(Arc::new(PlainError::new("kangentic.json is locked")));
        }
        Ok((project_path == PROJECT_PATH).then(serve_config))
    }

    fn target(&self, project_id: &str, task_id: &str) -> Result<Option<ServeTarget>, Cause> {
        if self.cannot_read_config.load(Ordering::SeqCst) {
            return Err(Arc::new(PlainError::new("kangentic.json is locked")));
        }
        Ok(self.has_target.load(Ordering::SeqCst).then(|| ServeTarget {
            swimlane_id: (*self.lane.lock().unwrap()).to_owned(),
            ..target_of(project_id, task_id)
        }))
    }

    fn reserve_port<'a>(
        &'a self,
        _project_id: &'a str,
        _task_id: &'a str,
    ) -> Answer<'a, Option<u16>> {
        Box::pin(async {
            self.port_gate.pass().await;
            Ok(self.port)
        })
    }

    fn release_port<'a>(&'a self, task_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {
            self.release_gate.pass().await;
            self.released.lock().unwrap().push(task_id.to_owned());
        })
    }

    fn read_build<'a>(&'a self, _cwd: &'a str) -> Answer<'a, WorktreeBuild> {
        Box::pin(async {
            self.build_gate.pass().await;
            self.build.lock().unwrap().clone()
        })
    }

    fn shell_for<'a>(&'a self, _project_path: &'a str, _cwd: &'a str) -> Answer<'a, ServeShell> {
        Box::pin(async {
            self.shell_gate.pass().await;
            Ok(ServeShell {
                shell_name: "bash".to_owned(),
                remote: None,
            })
        })
    }

    fn spawn(&self, input: SpawnSessionInput) -> Answer<'_, ()> {
        Box::pin(async {
            let session_id = input.id.clone().unwrap();
            self.spawned.lock().unwrap().push(input);
            self.spawn_gate.pass().await;
            match &*self.on_spawn.lock().unwrap() {
                Some(on_spawn) => on_spawn(&session_id),
                None => Ok(()),
            }
        })
    }

    fn subscribe_output(&self, session_id: &str) -> ReleaseOutput {
        if let Some(on_subscribe) = &*self.on_subscribe.lock().unwrap() {
            on_subscribe(session_id).unwrap();
        }
        self.subscribed.fetch_add(1, Ordering::SeqCst);
        let unsubscribed = Arc::clone(&self.unsubscribed);
        Box::new(move || {
            unsubscribed.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn end_session<'a>(&'a self, session_id: &'a str) -> Answer<'a, ()> {
        Box::pin(async {
            self.ended.lock().unwrap().push(session_id.to_owned());
            self.end_gate.pass().await;
            if self.cannot_end.load(Ordering::SeqCst) {
                return Err(Arc::new(PlainError::new("the session is stuck")) as Cause);
            }
            Ok(())
        })
    }

    fn is_listening<'a>(&'a self, _project_id: &'a str, port: u16) -> Answer<'a, bool> {
        assert_eq!(Some(port), self.port);
        Box::pin(async {
            self.listen_gate.pass().await;
            match &self.unlistenable {
                Some(message) => Err(Arc::new(PlainError::new(message.as_str())) as Cause),
                None => Ok(self.listening.load(Ordering::SeqCst)),
            }
        })
    }

    fn close_browser(&self, task_id: &str, served_url: &str) {
        let ended = self.ended().len();
        let closed = (task_id.to_owned(), served_url.to_owned(), ended);
        self.closed_browsers.lock().unwrap().push(closed);
    }

    fn now_ms(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        assert_eq!(duration, SERVE_LISTEN_POLL);
        Box::pin(async {
            if self.slept_ms > 0 {
                self.clock.fetch_add(self.slept_ms, Ordering::SeqCst);
                return;
            }
            let woken = self.wake.notified();
            self.sleeping.fetch_add(1, Ordering::SeqCst);
            woken.await;
            self.sleeping.fetch_sub(1, Ordering::SeqCst);
        })
    }
}

fn target_of(project_id: &str, task_id: &str) -> ServeTarget {
    ServeTarget {
        project_id: project_id.to_owned(),
        project_path: PROJECT_PATH.to_owned(),
        task_id: task_id.to_owned(),
        swimlane_id: LANE.to_owned(),
        cwd: "/projects/app/.kangentic/worktrees/1".to_owned(),
        serve: serve_config(),
    }
}

fn serves_with(deps: FakeDeps) -> (DesignServes, Arc<FakeDeps>, Arc<Reports>) {
    let reports = Arc::new(Reports::default());
    let serves = DesignServes::new(Arc::clone(&reports) as _);
    let deps = Arc::new(deps);
    serves.set_deps(Some(Arc::clone(&deps) as _));
    (serves, deps, reports)
}

fn serves() -> (DesignServes, Arc<FakeDeps>, Arc<Reports>) {
    serves_with(FakeDeps::default())
}

/// A server that is up.
async fn serving() -> (DesignServes, Arc<FakeDeps>, String) {
    let (serves, deps, _) = serves();
    deps.listens(true);
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    let session_id = deps.session(0);
    (serves, deps, session_id)
}

fn state_of(serves: &DesignServes, task_id: &str) -> Option<ServeState> {
    serves.served_build_for(task_id).map(|build| build.state)
}

fn failure_of(serves: &DesignServes) -> ServeFailure {
    serves.served_build_for(TASK).unwrap().failure.unwrap()
}

#[test]
fn writes_the_texts_the_original_writes() {
    let folder = env!("CARGO_MANIFEST_DIR");
    for case in load(folder, "serve-command") {
        let (command, shell): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&wrap_serve_command(&command, &shell));
    }
    for case in load(folder, "serve-template") {
        case.assert_returns(&fill_serve_template(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
    for case in load(folder, "serve-build-key") {
        let build: Value = case.argument(0);
        case.assert_returns(&build_key_of(&WorktreeBuild {
            commit: build["commit"].as_str().unwrap().to_owned(),
            dirty: build["dirty"].as_bool().unwrap(),
            diff_hash: build["diffHash"].as_str().map(str::to_owned),
        }));
    }
    for case in load(folder, "serve-diff-hash") {
        let (diff, untracked): (String, Vec<String>) = (case.argument(0), case.argument(1));
        let untracked: Vec<&str> = untracked.iter().map(String::as_str).collect();
        case.assert_returns(&diff_hash_of(&diff, &untracked));
    }
    for case in load(folder, "serve-join-lines") {
        let lines: Vec<Option<String>> = case.argument(0);
        let lines: Vec<Option<&str>> = lines.iter().map(Option::as_deref).collect();
        case.assert_returns(&join_design_lines(&lines));
    }
}

#[test]
fn asks_for_a_shell_pane_that_belongs_to_no_task() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "serve-spawn-input") {
        let remote: Option<SpawnRemote> = case.argument(0);
        let target = ServeTarget {
            cwd: "/w".to_owned(),
            ..target_of("project", "task")
        };
        let input = serve_spawn_input(
            "serve-1",
            &target,
            "npm run serve; exit $?",
            remote.as_ref(),
        );
        let mut input = serde_json::to_value(input).unwrap();
        let ids = [input["taskId"].take(), input["shellFor"]["taskId"].take()];
        let ids = ids.map(|id| Uuid::parse_str(id.as_str().unwrap()).unwrap());
        assert_ne!(ids[0], ids[1]);
        // The recorder counts its ids up from 1.
        input["taskId"] = json!("00000000-0000-4000-8000-000000000001");
        input["shellFor"]["taskId"] = json!("00000000-0000-4000-8000-000000000002");
        case.assert_returns(&json!({ "key": serve_ledger_key("task"), "input": input }));
    }
}

/// `runServe` of the recorder.
async fn run_script(script: &Value) -> Value {
    let plain = |name: &str| script[name].as_str().map(PlainError::new);
    let serves_page = script["serves"] == true;
    let exit = script.get("exitCode").map(|exit_code| exit_code.as_i64());
    let build = WorktreeBuild {
        commit: COMMIT.to_owned(),
        dirty: true,
        diff_hash: Some("0f1e2d3c".to_owned()),
    };
    let (serves, deps, _) = serves_with(FakeDeps {
        port: script.get("port").is_none().then_some(7123),
        build: Mutex::new(
            plain("unreadable").map_or(Ok(build), |error| Err(Arc::new(error) as Cause)),
        ),
        listening: AtomicBool::new(serves_page),
        unlistenable: script["unlistenable"].as_str().map(str::to_owned),
        slept_ms: 60_000,
        ..FakeDeps::default()
    });
    let output: Vec<String> = serde_json::from_value(script["output"].clone()).unwrap_or_default();
    let unstartable = script["unstartable"].as_str().map(str::to_owned);
    let told = serves.clone();
    *deps.on_spawn.lock().unwrap() = Some(Box::new(move |session_id| {
        for chunk in &output {
            told.note_serve_output(session_id, chunk);
        }
        if let Some(message) = &unstartable {
            return Err(Arc::new(PlainError::new(message.as_str())));
        }
        if let Some(exit_code) = exit.filter(|_| !serves_page) {
            told.note_serve_exit(session_id, exit_code);
        }
        Ok(())
    }));
    serves.ensure_design_serve("project", "task").wait().await;
    if let Some(exit_code) = exit.filter(|_| serves_page) {
        serves.note_serve_exit(&deps.session(0), exit_code);
    }
    let build = serves.served_build_for("task");
    let line = serves
        .design_serve_line_for(Some(PROJECT_PATH), "task")
        .await;
    *deps.on_spawn.lock().unwrap() = None;
    json!({ "build": build, "line": line })
}

#[tokio::test]
async fn ends_each_start_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "serve-runs") {
        case.assert_returns(&run_script(&case.argument(0)).await);
    }
}

#[tokio::test]
async fn fills_in_the_port_and_is_ready_once_it_listens() {
    let (serves, deps, _) = serves();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.is_polling().await;
    {
        let spawned = deps.spawned.lock().unwrap();
        assert_eq!(spawned.len(), 1);
        let command = "npm run serve -- --port 7123 --label {{other}}; exit $?";
        assert_eq!(spawned[0].command, command);
        assert_eq!(spawned[0].cwd, "/projects/app/.kangentic/worktrees/1");
    }
    let expected = ServedBuild {
        task_id: TASK.to_owned(),
        url: URL.to_owned(),
        port: 7123,
        build_key: "a1b2c3d".to_owned(),
        commit: COMMIT.to_owned(),
        dirty: false,
        started_at: "2026-12-18T10:00:00.000Z".to_owned(),
        state: ServeState::Starting,
        failure: None,
    };
    assert_eq!(serves.served_build_for(TASK), Some(expected));
    let serving = format!(
        "Kangentic serves this task's worktree at {URL} with the project's serve command. \
         kangentic_artifact_kit opens it in your browser, a hidden page of your own, \
         and captures the page it shows."
    );
    let starting =
        "It is still starting: when kangentic_artifact_kit says so, call it again in a moment.";
    let line = serves.design_serve_line_for(Some(PROJECT_PATH), TASK).await;
    assert_eq!(line, Some(format!("{serving} {starting}")));

    deps.listens(true);
    deps.tick();
    start.wait().await;
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Ready));
    assert_eq!(deps.closed_browsers(), []);
    let line = serves.design_serve_line_for(Some(PROJECT_PATH), TASK).await;
    assert_eq!(line, Some(serving));
}

#[tokio::test]
async fn starts_once_for_two_asks_and_lists_every_build() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    let asks = [
        serves.ensure_design_serve(PROJECT, TASK),
        serves.ensure_design_serve(PROJECT, TASK),
    ];
    assert!(asks[0].is_same(&asks[1]));
    asks[0].wait().await;
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    serves.ensure_design_serve(PROJECT, "task-2").wait().await;
    assert_eq!(deps.spawns(), 2);
    let builds = serves.served_builds();
    let tasks: Vec<&str> = builds.iter().map(|build| build.task_id.as_str()).collect();
    assert_eq!(tasks, [TASK, "task-2"]);
}

#[tokio::test]
async fn starts_nothing_for_a_task_with_no_target_or_an_app_that_is_not_there() {
    let (serves, deps, _) = serves();
    deps.has_target.store(false, Ordering::SeqCst);
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    assert_eq!(deps.spawns(), 0);
    assert_eq!(serves.served_build_for(TASK), None);

    serves.set_deps(None);
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    assert!(!serves.has_serve_command(PROJECT_PATH));
    assert_eq!(
        serves
            .design_serve_line_for(Some("/projects/other"), TASK)
            .await,
        None
    );
}

#[tokio::test]
async fn fails_at_once_when_the_command_exits_before_it_listens() {
    let (serves, deps, _) = serves();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.is_polling().await;
    let session_id = deps.session(0);
    serves.note_serve_output(&session_id, "npm ERR! code 3");
    serves.note_serve_output("another-session", "not mine\n");
    serves.note_serve_exit(&session_id, Some(3));
    deps.tick();
    start.wait().await;
    let failure = ServeFailure {
        exit_code: Some(3),
        output_tail: "npm ERR! code 3".to_owned(),
        after_ready: false,
    };
    assert_eq!(failure_of(&serves), failure);
    assert_eq!(serves.served_builds(), []);
    // It ended by itself, so there is nothing to end, and its output is no longer listened to.
    assert_eq!(deps.ended(), Vec::<String>::new());
    assert_eq!(deps.sleeping.load(Ordering::SeqCst), 0);
    assert_eq!(deps.subscribed.load(Ordering::SeqCst), 1);
    assert_eq!(deps.unsubscribed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn starts_again_after_a_failure() {
    let (serves, deps, _) = serves();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.is_polling().await;
    serves.note_serve_exit(&deps.session(0), Some(3));
    deps.tick();
    start.wait().await;

    // The start takes the failed build away, and waits for that stop. Neither may wait for the other.
    deps.listens(true);
    let again = serves.ensure_design_serve(PROJECT, TASK);
    assert_eq!(serves.served_build_for(TASK), None);
    tokio::time::timeout(Duration::from_secs(20), again.wait())
        .await
        .unwrap();
    assert_eq!(deps.spawns(), 2);
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Ready));
    assert_eq!(deps.released(), [TASK]);
}

#[tokio::test]
async fn closes_the_page_when_the_server_exits_after_it_served() {
    let (serves, deps, session_id) = serving().await;
    serves.note_serve_exit(&session_id, Some(1));
    assert_eq!(
        deps.closed_browsers(),
        [(TASK.to_owned(), URL.to_owned(), 0)]
    );
    let failure = ServeFailure {
        exit_code: Some(1),
        output_tail: "The serve command exited with no output.".to_owned(),
        after_ready: true,
    };
    assert_eq!(failure_of(&serves), failure);
}

#[tokio::test]
async fn gives_up_at_the_bound_and_ends_the_session() {
    let (serves, deps, _) = serves();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.is_polling().await;
    deps.clock.fetch_add(
        i64::try_from(SERVE_LISTEN_TIMEOUT.as_millis()).unwrap(),
        Ordering::SeqCst,
    );
    deps.tick();
    start.wait().await;
    let reason = "The serve command did not listen on port 7123 within 5 minutes.";
    assert_eq!(failure_of(&serves).output_tail, reason);
    assert_eq!(deps.ended(), [deps.session(0)]);
}

#[tokio::test]
async fn stops_when_the_task_leaves_its_column_and_not_on_a_move_within_it() {
    let (serves, deps, session_id) = serving().await;
    serves.stop_design_serve_if_left_column(TASK, LANE).await;
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Ready));
    serves
        .stop_design_serve_if_left_column("task-2", "lane-review")
        .await;
    assert_eq!(deps.ended(), Vec::<String>::new());

    serves
        .stop_design_serve_if_left_column(TASK, "lane-review")
        .await;
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.ended(), [session_id]);
}

#[tokio::test]
async fn shows_no_failed_build_for_the_exit_a_stop_causes() {
    let (serves, deps, session_id) = serving().await;
    deps.end_gate.close();
    let stop = serves.stop_design_serve(TASK);
    // At once, before the stop has run at all.
    assert_eq!(serves.served_build_for(TASK), None);
    deps.end_gate.is_reached(1).await;
    serves.note_serve_exit(&session_id, Some(1));
    assert_eq!(serves.served_build_for(TASK), None);
    deps.end_gate.open();
    stop.wait().await;
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.ended(), [session_id]);
    // Once, and before the session was ended.
    assert_eq!(
        deps.closed_browsers(),
        [(TASK.to_owned(), URL.to_owned(), 0)]
    );
}

#[tokio::test]
async fn a_stop_of_a_task_with_no_server_does_nothing() {
    let (serves, deps, _) = serves();
    serves.stop_design_serve(TASK).wait().await;
    assert_eq!(deps.closed_browsers(), []);
    assert_eq!(deps.released(), Vec::<String>::new());
}

#[tokio::test]
async fn stops_every_build_of_a_project_and_none_of_another() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    serves.ensure_design_serve(PROJECT, "task-a").wait().await;
    serves
        .ensure_design_serve("project-2", "task-b")
        .wait()
        .await;
    serves.ensure_design_serve(PROJECT, "task-c").wait().await;
    serves.stop_design_serves_of_project(PROJECT).await;
    let builds = serves.served_builds();
    assert_eq!(builds.len(), 1);
    assert_eq!(builds[0].task_id, "task-b");
    let mut ended = deps.ended();
    ended.sort();
    let mut expected = [deps.session(0), deps.session(2)];
    expected.sort();
    assert_eq!(ended, expected);
    assert_eq!(deps.released(), ["task-a", "task-c"]);
}

#[tokio::test]
async fn a_move_calls_off_a_start_that_still_reads_its_build() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    deps.build_gate.close();
    let kept = serves.ensure_design_serve(PROJECT, TASK);
    deps.build_gate.is_reached(1).await;
    serves.stop_design_serve_if_left_column(TASK, LANE).await;
    deps.build_gate.open();
    kept.wait().await;
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Ready));
    serves.stop_design_serve(TASK).wait().await;

    deps.build_gate.close();
    let cancelled = serves.ensure_design_serve(PROJECT, TASK);
    deps.build_gate.is_reached(2).await;
    let moved = serves.stop_design_serve_if_left_column(TASK, "lane-review");
    let opened = async {
        until(|| serves.state().starts[TASK].cancelled.is_cancelled()).await;
        deps.build_gate.open();
    };
    tokio::join!(moved, opened, cancelled.wait());
    assert_eq!(deps.spawns(), 1);
    assert_eq!(serves.served_build_for(TASK), None);
    // The stop's, and the start's that was called off.
    assert_eq!(deps.released(), [TASK, TASK]);
}

#[tokio::test]
async fn a_move_right_after_the_ask_finds_the_column_the_start_was_made_in() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    let start = serves.ensure_design_serve(PROJECT, TASK);
    // The move is written down first, and nothing of the start has run since the ask.
    *deps.lane.lock().unwrap() = "lane-review";
    serves
        .stop_design_serve_if_left_column(TASK, "lane-review")
        .await;
    start.wait().await;
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.spawns(), 0);
    assert_eq!(deps.released(), [TASK]);
}

/// A server that failed at its start.
async fn failed_start() -> (DesignServes, Arc<FakeDeps>) {
    let (serves, deps, _) = serves();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.is_polling().await;
    serves.note_serve_exit(&deps.session(0), Some(3));
    deps.tick();
    start.wait().await;
    deps.listens(true);
    (serves, deps)
}

#[tokio::test]
async fn a_move_right_after_a_second_ask_finds_the_column_too() {
    let (serves, deps) = failed_start().await;
    let again = serves.ensure_design_serve(PROJECT, TASK);
    *deps.lane.lock().unwrap() = "lane-review";
    serves
        .stop_design_serve_if_left_column(TASK, "lane-review")
        .await;
    again.wait().await;
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.spawns(), 1);
}

/// The original waits there, so whoever waits for the start knows that the old server is gone.
#[tokio::test]
async fn a_second_start_that_is_called_off_still_waits_for_the_stop_it_made() {
    let (serves, deps) = failed_start().await;
    deps.release_gate.close();
    let again = serves.ensure_design_serve(PROJECT, TASK);
    let stop = serves.stop_design_serve(TASK);
    deps.release_gate.is_reached(1).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!again.0.is_cancelled() && !stop.0.is_cancelled());
    deps.release_gate.open();
    again.wait().await;
    stop.wait().await;
    assert_eq!(deps.released(), [TASK]);
    assert_eq!(deps.spawns(), 1);
}

#[tokio::test]
async fn ends_a_session_that_was_stopped_while_it_started() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    deps.spawn_gate.close();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.spawn_gate.is_reached(1).await;
    let stop = serves.stop_design_serve(TASK);
    deps.end_gate.is_reached(1).await;
    deps.spawn_gate.open();
    start.wait().await;
    stop.wait().await;
    // The stop asked before there was a session to end, so the start asks again.
    let session_id = deps.session(0);
    assert_eq!(deps.ended(), [session_id.clone(), session_id]);
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.released(), [TASK]);
}

#[tokio::test]
async fn a_server_that_exits_while_it_is_looked_for_is_not_ready() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    deps.listen_gate.close();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.listen_gate.is_reached(1).await;
    serves.note_serve_exit(&deps.session(0), Some(4));
    deps.listen_gate.open();
    start.wait().await;
    let failure = failure_of(&serves);
    assert_eq!((failure.exit_code, failure.after_ready), (Some(4), false));
}

/// The original publishes that failure although the start was called off, and the stop then takes it away.
#[tokio::test]
async fn a_stop_takes_a_failure_away_that_comes_after_it() {
    let (serves, deps, _) = serves();
    *deps.build.lock().unwrap() = Err(Arc::new(PlainError::new("unreadable")));
    deps.build_gate.close();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.build_gate.is_reached(1).await;
    let stop = serves.stop_design_serve(TASK);
    deps.build_gate.open();
    start.wait().await;
    stop.wait().await;
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(
        deps.closed_browsers(),
        [(TASK.to_owned(), URL.to_owned(), 0)]
    );
    assert_eq!(deps.released(), [TASK]);
    assert_eq!(deps.spawns(), 0);
}

#[tokio::test]
async fn frees_the_port_of_a_start_that_is_stopped_while_it_reserves_one() {
    for (port, released) in [(Some(7123), vec![TASK]), (None, Vec::new())] {
        let (serves, deps, _) = serves_with(FakeDeps {
            port,
            ..FakeDeps::default()
        });
        deps.port_gate.close();
        let start = serves.ensure_design_serve(PROJECT, TASK);
        deps.port_gate.is_reached(1).await;
        let stop = serves.stop_design_serve(TASK);
        deps.port_gate.open();
        start.wait().await;
        stop.wait().await;
        assert_eq!(deps.released(), released);
        assert_eq!(deps.spawns(), 0);
        assert_eq!(serves.served_build_for(TASK), None);
    }
}

#[tokio::test]
async fn runs_nothing_when_it_is_stopped_while_the_shell_is_looked_up() {
    let (serves, deps, _) = serves();
    deps.shell_gate.close();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    deps.shell_gate.is_reached(1).await;
    let stop = serves.stop_design_serve(TASK);
    deps.end_gate.is_reached(1).await;
    deps.shell_gate.open();
    start.wait().await;
    stop.wait().await;
    assert_eq!(deps.spawns(), 0);
    assert_eq!(deps.released(), [TASK]);
}

#[tokio::test]
async fn frees_the_port_once_and_only_after_the_session_ended() {
    let (serves, deps, _) = serving().await;
    deps.end_gate.close();
    let column_exit = serves.stop_design_serve_if_left_column(TASK, "lane-done");
    let agent_end = async {
        deps.end_gate.is_reached(1).await;
        let second = serves.stop_design_serve(TASK);
        tokio::time::sleep(Duration::from_millis(20)).await;
        // The second stop is held until the first one is over.
        assert!(!second.0.is_cancelled());
        assert_eq!(deps.released(), Vec::<String>::new());
        deps.end_gate.open();
        second.wait().await;
    };
    tokio::join!(column_exit, agent_end);
    assert_eq!(deps.released(), [TASK]);
}

#[tokio::test]
async fn a_second_stop_calls_off_a_start_made_while_the_first_still_ran() {
    let (serves, deps, _) = serving().await;
    deps.end_gate.close();
    let first_stop = serves.stop_design_serve(TASK);
    let second_start = serves.ensure_design_serve(PROJECT, TASK);
    let second_stop = serves.stop_design_serve(TASK);
    deps.end_gate.open();
    for settled in [first_stop, second_start, second_stop] {
        settled.wait().await;
    }
    assert_eq!(deps.spawns(), 1);
    assert_eq!(serves.served_build_for(TASK), None);
}

#[tokio::test]
async fn ends_the_session_of_a_start_that_failed_and_ignores_its_exit() {
    let (serves, deps, reports) = serves();
    *deps.on_spawn.lock().unwrap() = Some(Box::new(|_| {
        Err(Arc::new(PlainError::new("pty host went away")))
    }));
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    let session_id = deps.session(0);
    assert_eq!(deps.ended(), [session_id.as_str()]);
    assert_eq!(deps.unsubscribed.load(Ordering::SeqCst), 1);
    let failure = ServeFailure {
        exit_code: None,
        output_tail: "The serve command could not be started.".to_owned(),
        after_ready: false,
    };
    assert_eq!(failure_of(&serves), failure);
    serves.note_serve_exit(&session_id, Some(9));
    assert_eq!(failure_of(&serves), failure);
    assert_eq!(reports.all().len(), 1);
}

#[tokio::test]
async fn answers_once_there_is_a_build_and_not_only_when_it_listens() {
    let (serves, deps, _) = serves();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    let line = serves.design_serve_line_for(Some(PROJECT_PATH), TASK).await;
    assert!(line.unwrap().contains("It is still starting"));
    assert!(!start.0.is_cancelled());
    let stop = serves.stop_design_serve(TASK);
    deps.is_polling().await;
    deps.tick();
    start.wait().await;
    stop.wait().await;
}

#[tokio::test]
async fn says_so_when_a_project_names_no_serve_command() {
    let (serves, deps, reports) = serves();
    assert!(!serves.has_serve_command("/projects/other"));
    assert!(serves.has_serve_command(PROJECT_PATH));
    let line = serves
        .design_serve_line_for(Some("/projects/other"), TASK)
        .await;
    assert_eq!(line.as_deref(), Some(NO_SERVE_LINE));
    let expected = "This project names no serve command, so Kangentic serves no page to capture. \
                    Draw Current from a screenshot of the app, added with kangentic_artifact_original and path, \
                    and the options as wireframes beside it.";
    assert_eq!(NO_SERVE_LINE, expected);
    // It names one, and nothing was started.
    assert_eq!(
        serves.design_serve_line_for(Some(PROJECT_PATH), TASK).await,
        None
    );
    assert_eq!(serves.design_serve_line_for(Some(""), TASK).await, None);
    assert_eq!(serves.design_serve_line_for(None, TASK).await, None);

    // Settings that cannot be read count as none.
    deps.cannot_read_config.store(true, Ordering::SeqCst);
    assert!(!serves.has_serve_command(PROJECT_PATH));
    assert_eq!(reports.all().len(), 1);
}

#[tokio::test]
async fn forgets_every_server_and_ends_none_when_the_app_lets_go() {
    let (serves, deps, session_id) = serving().await;
    serves.set_deps(None);
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.unsubscribed.load(Ordering::SeqCst), 1);
    serves.note_serve_exit(&session_id, Some(1));
    assert_eq!(serves.served_build_for(TASK), None);
    assert_eq!(deps.ended(), Vec::<String>::new());
}

/// A server that failed while the stop of the one before it still waits for its session to end.
async fn failed_beside_a_stop() -> (DesignServes, Arc<FakeDeps>, Arc<Reports>, Settled) {
    let (serves, deps, reports) = serves();
    deps.listens(true);
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    deps.end_gate.close();
    let stop = serves.stop_design_serve(TASK);
    deps.end_gate.is_reached(1).await;
    *deps.build.lock().unwrap() = Err(Arc::new(PlainError::new("not a repository")));
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Failed));
    *deps.build.lock().unwrap() = Ok(WorktreeBuild {
        commit: COMMIT.to_owned(),
        dirty: false,
        diff_hash: None,
    });
    (serves, deps, reports, stop)
}

#[tokio::test]
async fn a_server_asked_for_again_starts_once_the_old_one_is_stopped() {
    let (serves, deps, _, stop) = failed_beside_a_stop().await;
    let again = serves.ensure_design_serve(PROJECT, TASK);
    deps.end_gate.open();
    again.wait().await;
    stop.wait().await;
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Ready));
    assert_eq!(deps.spawns(), 2);
}

#[tokio::test]
async fn a_server_whose_task_cannot_be_read_after_the_stop_is_reported_and_not_started() {
    let (serves, deps, reports, stop) = failed_beside_a_stop().await;
    let before = reports.all().len();
    let again = serves.ensure_design_serve(PROJECT, TASK);
    deps.cannot_read_config.store(true, Ordering::SeqCst);
    deps.end_gate.open();
    again.wait().await;
    stop.wait().await;
    assert_eq!(deps.spawns(), 1);
    assert_eq!(
        reports.all()[before..],
        ["stage=start source=design_serve error_name=Error error"]
    );
}

#[tokio::test]
async fn whoever_waits_for_a_start_is_answered_when_the_app_lets_go() {
    let (serves, deps, _) = serves();
    deps.listens(true);
    deps.build_gate.close();
    let start = serves.ensure_design_serve(PROJECT, TASK);
    let let_go = async {
        deps.build_gate.is_reached(1).await;
        serves.set_deps(None);
    };
    let line = serves.design_serve_line_for(Some(PROJECT_PATH), TASK);
    let both = async { tokio::join!(line, let_go) };
    let (line, ()) = tokio::time::timeout(Duration::from_secs(30), both)
        .await
        .unwrap();
    // Kept from 0.74.0: with nothing to ask, the project counts as one with no serve command.
    assert_eq!(line.as_deref(), Some(NO_SERVE_LINE));
    deps.build_gate.open();
    start.wait().await;
}

#[tokio::test]
async fn a_session_that_ends_before_its_output_is_listened_to_is_let_go_of() {
    let (serves, deps, _) = serves();
    let exits = serves.clone();
    *deps.on_subscribe.lock().unwrap() = Some(Box::new(move |session_id| {
        exits.note_serve_exit(session_id, Some(1));
        Ok(())
    }));
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    assert_eq!(deps.unsubscribed.load(Ordering::SeqCst), 1);
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Failed));
}

#[tokio::test]
async fn a_session_that_cannot_be_ended_is_reported() {
    let (serves, deps, reports) = serves_with(FakeDeps {
        slept_ms: i64::try_from(SERVE_LISTEN_TIMEOUT.as_millis()).unwrap(),
        ..FakeDeps::default()
    });
    deps.cannot_end.store(true, Ordering::SeqCst);
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    assert_eq!(state_of(&serves, TASK), Some(ServeState::Failed));
    assert_eq!(
        reports.all(),
        ["stage=stop source=design_serve error_name=Error error"]
    );
}
