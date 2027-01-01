//! `fixtures/record/sessions.ts`

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_automations::AbortController;
use kangentic_automations::app::ErrorFacts;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases as AppDatabases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::Stamps;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ActivityState, PtyResizeOrigin, Session, SessionRecord, SuspendedBy, Task,
};
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::messages::turn_completion::{
    ActivityListener, SessionListener, TurnSessions,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, NOW, Values, replay};
use super::world::FakeApp;
use crate::app::{
    Background, Failure, Held, MainThread, PauseOutcome, SessionManager, Sessions, TaskSessions,
};
use crate::metrics_snapshot_timer::{
    METRICS_SNAPSHOT_INTERVAL, MetricsSnapshotParts, MetricsSnapshots, SnapshotReports,
    UsageCaptures,
};
use crate::projects::project_paused_tasks::{PausedTaskMessages, PausedTaskParts};
use crate::sessions::launches::TokenOf;
use crate::sessions::own_call_turn_wait::{OwnCall, OwnCalls, OwnTurns};
use crate::sessions::session_grid_persistence::{TerminalGridParts, TerminalGrids};
use crate::sessions::session_pause::{PauseOptions, SessionPauses};
use crate::sessions::session_resume_controllers::{ResumeInFlight, ResumesInFlight};
use crate::sessions::session_transcript_path::TranscriptPaths;
use crate::task_move::task_move_controllers::{MoveInFlight, MovesInFlight};

impl SessionManager for FakeApp {
    fn project_id_of(&self, session_id: &str) -> Option<String> {
        let session = Sessions::get(self, session_id);
        session
            .map(|session| session.project_id)
            .or_else(|| self.quiet("project-of", session_id))
    }

    fn suspend(
        &self,
        session_id: &str,
        suspended_by: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ended = self.later("suspend", json!([session_id, suspended_by]));
        Box::pin(async move { ended.await.map(drop) })
    }

    fn kill(&self, session_id: &str) -> Result<(), Failure> {
        self.ask("kill", json!([session_id])).map(drop)
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ended = self.later("exit", json!([session_id]));
        Box::pin(async move { ended.await.map(drop) })
    }

    /// 0.74.0 has no such shell, so a recording is silent about it.
    fn end_ready_shells(&self, project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        if self.quiet::<bool>("ready-shell", project_id) != Some(true) {
            return Box::pin(async { Ok(()) });
        }
        let ended = self.later("end-ready-shells", json!([project_id]));
        Box::pin(async move { ended.await.map(drop) })
    }
}

/// Each task's work that can be called off, by its name in the recording.
#[derive(Default)]
pub(super) struct Signals(RefCell<IndexMap<String, AbortController>>);

impl Signals {
    pub(super) fn start(&self, name: &str) -> AbortController {
        let controller = AbortController::new();
        self.0
            .borrow_mut()
            .insert(name.to_owned(), controller.clone());
        controller
    }

    pub(super) fn are_called_off(&self) -> Value {
        let controllers = self.0.borrow();
        let called_off = controllers
            .iter()
            .filter(|(_, controller)| controller.signal().is_aborted());
        called_off.map(|(name, _)| json!(name)).collect()
    }
}

/// The lock and the rows of a task's session.
pub(super) struct FakeTasks {
    pub(super) fake: Rc<FakeApp>,
    pub(super) signals: Rc<Signals>,
}

/// Says that the lock is over.
struct Locked(Rc<FakeApp>, String);

impl Drop for Locked {
    fn drop(&mut self) {
        self.0.bench.log(json!(["unlock", self.1]));
    }
}

impl TaskSessions for FakeTasks {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, Held> {
        let free = self
            .fake
            .later("lock", json!([task_id, self.signals.are_called_off()]));
        let lock = Locked(self.fake.clone(), task_id.to_owned());
        Box::pin(async move {
            free.await.unwrap();
            Box::new(lock) as Held
        })
    }

    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure> {
        let known = self.fake.ask("reconcile", json!([project_id, task_id]))?;
        let session = known.get("liveSession").cloned().unwrap_or_default();
        Ok((
            serde_json::from_value(known["task"].clone())?,
            serde_json::from_value(session)?,
        ))
    }

    fn write_suspend(
        &self,
        project_id: &str,
        task_id: &str,
        suspended_by: SuspendedBy,
    ) -> Result<(), Failure> {
        let asked = json!([project_id, task_id, suspended_by]);
        self.fake.ask("write-suspend", asked).map(drop)
    }
}

/// What listens to the session manager.
#[derive(Default)]
pub(super) struct Listeners {
    count: u32,
    activity: IndexMap<u32, ActivityListener>,
    output: IndexMap<u32, SessionListener>,
    exit: IndexMap<u32, SessionListener>,
}

pub(super) struct FakeTurns {
    pub(super) fake: Rc<FakeApp>,
    pub(super) listeners: Rc<RefCell<Listeners>>,
}

struct StopsListening(Rc<RefCell<Listeners>>, u32);

impl Drop for StopsListening {
    fn drop(&mut self) {
        let mut listeners = self.0.borrow_mut();
        listeners.activity.shift_remove(&self.1);
        listeners.output.shift_remove(&self.1);
        listeners.exit.shift_remove(&self.1);
    }
}

impl FakeTurns {
    fn listen(&self, add: impl FnOnce(&mut Listeners, u32)) -> Listening {
        let mut listeners = self.listeners.borrow_mut();
        listeners.count += 1;
        let number = listeners.count;
        add(&mut listeners, number);
        Box::new(StopsListening(self.listeners.clone(), number))
    }
}

impl TurnSessions for FakeTurns {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        let known: Value = self.fake.quiet("activity", "")?;
        serde_json::from_value(known[session_id].clone()).unwrap()
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }

    fn on_activity(&self, listener: ActivityListener) -> Listening {
        self.listen(|listeners, number| {
            listeners.activity.insert(number, listener);
        })
    }

    fn on_output_seen(&self, listener: SessionListener) -> Listening {
        self.listen(|listeners, number| {
            listeners.output.insert(number, listener);
        })
    }

    fn on_exit(&self, listener: SessionListener) -> Listening {
        self.listen(|listeners, number| {
            listeners.exit.insert(number, listener);
        })
    }
}

/// The databases, where some of a recording cannot be opened.
struct FailingDatabases(Rc<FakeApp>);

impl Databases for FailingDatabases {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        match self.0.quiet::<String>("database-fails", project_id) {
            Some(code) => Err(WorkflowError::App(code.into())),
            None => Databases::get(&*self.0, project_id),
        }
    }

    fn existing(&self, _: &str) -> Result<Option<Database>, WorkflowError> {
        unreachable!()
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        Databases::open(&*self.0, project_id)
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

impl UsageCaptures for FakeApp {
    fn workflow_agent(&self, _: &Connection, session: &Session) -> Result<(), Failure> {
        self.ask("capture-workflow-agent", json!([session.id]))
            .map(drop)
    }

    fn design_agent(&self, _: &Connection, session: &Session) {
        self.tell("capture-design-agent", json!([session.id]))
    }

    fn session(
        &self,
        _: &Connection,
        session_id: &str,
        record: &SessionRecord,
    ) -> Result<(), Failure> {
        let asked = json!([
            session_id,
            record.id,
            record.started_at,
            record.session_type
        ]);
        self.ask("capture", asked).map(drop)
    }
}

/// An error whose message is a code has that code.
impl ErrorFacts for FakeApp {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        let message = error.to_string();
        let is_code = message.starts_with("SQLITE_") || message == "EPERM";
        let error = CaughtError {
            name: Some("Error".to_owned()),
            code: is_code.then(|| serde_json::from_value(json!(message)).unwrap()),
            message,
            ..CaughtError::default()
        };
        Caught::new(
            Facts {
                error,
                ..Facts::default()
            },
            None,
        )
    }
}

impl SnapshotReports for FakeApp {
    fn report(&self, error: &Caught, stage: &'static str, level: ReportLevel) {
        let level = if level == ReportLevel::Warning {
            "warning"
        } else {
            "error"
        };
        let message = &error.error().message;
        self.bench
            .log(json!(["report", "metrics_snapshot", message, { "stage": stage }, level]));
    }
}

/// Ids that count up, as the recorder's do.
#[derive(Default)]
struct CountedIds(AtomicU32);

impl Stamps for CountedIds {
    fn now(&self) -> String {
        NOW.to_owned()
    }

    fn new_id(&self) -> String {
        let number = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        format!("00000000-0000-4000-8000-{number:012}")
    }
}

struct App {
    fake: Rc<FakeApp>,
    signals: Rc<Signals>,
    listeners: Rc<RefCell<Listeners>>,
    own_calls: OwnCalls,
    marks: RefCell<Vec<Option<OwnCall>>>,
    own_turns: OwnTurns,
    resumes: ResumesInFlight,
    resuming: RefCell<IndexMap<String, ResumeInFlight>>,
    moves: MovesInFlight,
    /// With what cancels the move's signal here.
    moving: RefCell<IndexMap<String, MoveInFlight>>,
    grids: TerminalGrids,
    snapshots: MetricsSnapshots,
    transcripts: TranscriptPaths,
    pauses: SessionPauses,
    paused_tasks: PausedTaskMessages,
    /// The databases of the paused tasks, which are files.
    files: Arc<AppDatabases>,
    ids: Arc<CountedIds>,
    has_files: Cell<bool>,
    _folder: tempfile::TempDir,
}

fn app(bench: &Rc<Bench>, world: Value) -> App {
    let fake = FakeApp::new(bench, serde_json::from_value(world).unwrap());
    let signals = Rc::new(Signals::default());
    let listeners = Rc::<RefCell<Listeners>>::default();
    let resumes = ResumesInFlight::default();
    let folder = tempfile::tempdir().unwrap();
    let in_folder = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(in_folder("data")),
        app_data: Some(in_folder("settings")),
        home: in_folder("home"),
    });
    let ids = Arc::new(CountedIds::default());
    let files = Arc::new(AppDatabases::new(
        paths.unwrap(),
        Arc::new(LocalDisk),
        Arc::<CountedIds>::clone(&ids),
        ProjectAccess::Owner,
    ));
    let mut failing = fake.repos();
    failing.databases = Rc::new(FailingDatabases(fake.clone()));
    let (spawner, recorded, window) = (bench.clone(), fake.clone(), fake.clone());
    App {
        own_calls: OwnCalls::default(),
        marks: RefCell::default(),
        own_turns: OwnTurns {
            main: MainThread {
                timers: bench.timers.clone(),
                spawn: Rc::new(move |work| spawner.spawn(work)),
            },
            sessions: fake.clone(),
            turns: Rc::new(FakeTurns {
                fake: fake.clone(),
                listeners: listeners.clone(),
            }),
        },
        resuming: RefCell::default(),
        moves: MovesInFlight::default(),
        moving: RefCell::default(),
        grids: TerminalGrids::new(TerminalGridParts {
            app: fake.clone(),
            sessions: fake.clone(),
            repos: fake.repos(),
            record_command_terminal: Rc::new(move |session_id, grid| {
                let grid = json!({ "cols": grid.cols, "rows": grid.rows });
                recorded.tell("record-grid", json!([session_id, grid]))
            }),
            reports: fake.clone(),
            facts: fake.clone(),
            background: bench.clone(),
            timers: bench.timers.clone(),
        }),
        snapshots: MetricsSnapshots::new(MetricsSnapshotParts {
            timers: bench.timers.clone(),
            sessions: fake.clone(),
            repos: failing,
            captures: fake.clone(),
            lag: Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default()))),
            reports: fake.clone(),
            facts: fake.clone(),
        }),
        transcripts: TranscriptPaths::new(fake.clone(), fake.clone(), fake.repos(), fake.clone()),
        pauses: SessionPauses {
            open: fake.clone(),
            sessions: fake.clone(),
            tasks: Rc::new(FakeTasks {
                fake: fake.clone(),
                signals: signals.clone(),
            }),
            resumes: resumes.clone(),
            reports: fake.clone(),
        },
        paused_tasks: PausedTaskMessages::new(PausedTaskParts {
            databases: files.clone(),
            sessions: fake.clone(),
            window: fake.clone(),
            send: Rc::new(move |paused| {
                window.tell("send", json!(["project:pausedTasksChanged", paused]))
            }),
            timers: bench.timers.clone(),
            reports: fake.clone(),
        }),
        resumes,
        signals,
        listeners,
        fake,
        files,
        ids,
        has_files: Cell::new(false),
        _folder: folder,
    }
}

/// With the rows of the recording in files too.
fn app_with_files(bench: &Rc<Bench>, world: Value) -> App {
    let rows: IndexMap<String, Vec<String>> = serde_json::from_value(world["sql"].clone()).unwrap();
    let app = app(bench, world);
    for (project, statements) in rows {
        let database = app.files.project(&project).unwrap();
        // 0.74.0 made no home board, so the next project's columns have the ids after this one's.
        app.ids.0.fetch_sub(1, Ordering::Relaxed);
        database.execute_batch(&statements.join(";")).unwrap();
    }
    app.has_files.set(true);
    app
}

fn task_of(name: &str) -> &str {
    name.split(' ').next().unwrap()
}

fn grid<T: DeserializeOwned>(grid: &Value, index: usize) -> T {
    serde_json::from_value(grid[index].clone()).unwrap()
}

fn event(app: &App, values: &Values<'_>) {
    let event = values.text(0);
    if matches!(
        event.as_str(),
        "session-changed" | "session-removed" | "exit"
    ) {
        app.paused_tasks.sessions_changed();
    }
    if !matches!(event.as_str(), "activity" | "output-seen" | "exit") {
        return;
    }
    let session_id = values.text(1);
    if event == "activity" {
        let listeners: Vec<_> = app.listeners.borrow().activity.values().cloned().collect();
        for listener in listeners {
            listener(&session_id, values.get(2));
        }
        return;
    }
    let listeners = app.listeners.borrow();
    let of_event = if event == "exit" {
        &listeners.exit
    } else {
        &listeners.output
    };
    let told: Vec<_> = of_event.values().cloned().collect();
    drop(listeners);
    for listener in told {
        listener(&session_id);
    }
}

fn pause(app: &App, values: &Values<'_>) -> Answer {
    let (task_id, asked): (String, Value) = (values.text(0), values.get(1));
    let (pauses, fake) = (app.pauses.clone(), app.fake.clone());
    let (tells, asks) = (fake.clone(), fake);
    Answer::later(async move {
        let options = PauseOptions {
            project_id: asked["project"].as_str(),
            on_accepted: (asked["accepts"] == true)
                .then(|| Box::new(move || tells.ask("accepted", json!([])).map(drop)) as _),
            suspended_by: serde_json::from_value(asked["by"].clone()).unwrap(),
            still_eligible: asked["eligible"].as_bool().map(|eligible| {
                Box::new(move |session: &Session| {
                    asks.tell::<()>("eligible", json!([session.id]));
                    eligible
                }) as _
            }),
        };
        Ok(match pauses.pause(&task_id, options).await? {
            PauseOutcome::Paused => json!("paused"),
            PauseOutcome::NotLive => json!("not-live"),
            PauseOutcome::Declined => json!("declined"),
        })
    })
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let now = |answer: Value| Answer::Now(Ok(answer));
    match method {
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "execute" => {
            let (project, statement) = (values.text(0), values.text(1));
            app.fake.execute(&project, &statement);
            if app.has_files.get() {
                let database = app.files.project(&project).unwrap();
                database.execute_batch(&statement).unwrap();
            }
        }
        "rows" => return now(app.fake.rows(&values.text(0), &values.text(1))),
        "mark" => app
            .marks
            .borrow_mut()
            .push(Some(app.own_calls.mark(&values.text(0)))),
        "release" => drop(app.marks.borrow_mut()[values.get::<usize>(0)].take()),
        "in-own-call" => return now(json!(app.own_calls.is_in_own_call(&values.text(0)))),
        "own-turn" => {
            let signal: Option<String> = values.get(1);
            let stop = signal.map(|name| {
                let known = app.signals.0.borrow().get(&name).cloned();
                TokenOf::from(known.unwrap_or_else(|| app.signals.start(&name)).signal())
            });
            let token = stop.as_ref().map(|stop| stop.token.clone());
            let turn = app.own_turns.wait(&values.text(0), "moved its task", token);
            return Answer::later(async move {
                let _stop = stop;
                turn.await;
                Ok(Value::Null)
            });
        }
        "event" => event(app, values),
        "resume" => {
            let name = values.text(0);
            let resume = app
                .resumes
                .register(task_of(&name), app.signals.start(&name));
            app.resuming.borrow_mut().insert(name, resume);
        }
        "resume-over" => drop(app.resuming.borrow_mut().swap_remove(&values.text(0))),
        "stop-resumes" => {
            app.resumes.abort(&values.text(0));
            return now(app.signals.are_called_off());
        }
        "resuming" => return now(json!(app.resumes.is_in_flight(&values.text(0)))),
        "move" => {
            let name = values.text(0);
            let running = app.moves.register(task_of(&name), app.signals.start(&name));
            app.moving.borrow_mut().insert(name, running);
        }
        "move-over" => drop(app.moving.borrow_mut().swap_remove(&values.text(0))),
        "stop-move" => {
            app.moves.abort(&values.text(0));
            return now(app.signals.are_called_off());
        }
        "moving" => return now(json!(app.moves.is_in_flight(&values.text(0)))),
        "call-off" => app.signals.0.borrow()[&values.text(0)].abort(),
        "grids" => {
            for asked in (0..)
                .map(|index| values.get::<Value>(index))
                .take_while(|asked| !asked.is_null())
            {
                let size = json!({ "cols": asked[1], "rows": asked[2] });
                let origin: PtyResizeOrigin = grid(&asked, 3);
                app.grids.persist(
                    asked[0].as_str().unwrap(),
                    serde_json::from_value(size).unwrap(),
                    origin,
                );
            }
        }
        "start" => app.snapshots.start(),
        "stop" => app.snapshots.stop(),
        "usage" => {
            let path: Option<String> = values.get(1);
            app.transcripts.persist(&values.text(0), path.as_deref());
        }
        "hook" => app
            .transcripts
            .persist_from_hook(&values.text(0), &values.text(1)),
        "forget" => app.transcripts.forget(&values.text(0)),
        "pause" => return pause(app, values),
        "paused-tasks" => return now(json!(app.paused_tasks.paused_tasks())),
        "board-changed" => app.paused_tasks.board_changed(),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn waits_for_the_turn_that_ends_its_own_session() {
    replay("own-calls", app, call);
}

#[test]
fn calls_off_the_work_of_one_task() {
    replay("work-in-flight", app, call);
}

#[test]
fn keeps_the_size_of_a_terminal() {
    replay("terminal-grids", app, call);
}

#[test]
fn writes_what_running_sessions_have_used() {
    replay("metrics-snapshots", app, call);
}

/// A full disk passes, and the next snapshot has the same figures. Wrong SQL fails every time, so somebody has to mend it.
#[test]
fn a_snapshot_with_wrong_sql_is_an_error_and_one_the_disk_refused_a_warning() {
    let running = |id: &str, project_id: &str| {
        json!({
            "id": id, "taskId": "t", "projectId": project_id, "pid": null, "status": "running", "shell": "sh",
            "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
        })
    };
    let bench = Bench::new();
    let world = json!({ "answers": {
        "sessions": [running("a", "full"), running("b", "wrong")],
        "database-fails": { "$by": { "full": "SQLITE_FULL", "wrong": "SQLITE_ERROR" } },
    } });
    let app = app(&bench, world);
    app.snapshots.start();
    bench.tick(METRICS_SNAPSHOT_INTERVAL.as_secs_f64() * 1000.0);
    let report = |message: &str, level: &str| json!(["report", "metrics_snapshot", message, { "stage": "batch" }, level]);
    let expected = [
        report("SQLITE_FULL", "warning"),
        report("SQLITE_ERROR", "error"),
    ];
    let events = bench.events().into_iter();
    let reports: Vec<_> = events.filter(|event| event[0] == "report").collect();
    assert_eq!(reports, expected);
}

#[test]
fn keeps_where_a_conversation_is_written() {
    replay("transcript-paths", app, call);
}

#[test]
fn pauses_a_task_under_its_lock() {
    replay("session-pauses", app, call);
}

#[test]
fn tells_the_window_which_cards_are_paused() {
    replay("paused-tasks", app_with_files, call);
}
