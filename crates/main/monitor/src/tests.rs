//! Compares the monitor with the original. The databases and the sessions answer from the recorded input.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, Project, SessionEvent, SessionRecord, SessionUsage,
    Swimlane, Task, TaskDetailBundleShortcut, Workflow,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::*;
use crate::js_date::parse_date;
use crate::testing::FixedClock;

const NOW: &str = "2026-11-17T12:00:00.000Z";

fn typed<T: DeserializeOwned>(value: &Value) -> Option<T> {
    (!value.is_null()).then(|| serde_json::from_value(value.clone()).unwrap())
}

/// `projects` of a recorded input. Counts what is read of each.
struct RecordedProjects {
    projects: Value,
    reads: Mutex<Vec<String>>,
}

impl RecordedProjects {
    fn of(projects: &Value) -> Self {
        Self {
            projects: projects.clone(),
            reads: Mutex::default(),
        }
    }

    fn row<T: DeserializeOwned>(
        &self,
        project: &str,
        kind: &str,
        id: &str,
    ) -> Result<Option<T>, BoardError> {
        let row = &self.projects[project][kind][id];
        self.reads
            .lock()
            .unwrap()
            .push(format!("{project} {kind} {id}"));
        if self.projects[project]["broken"] == true || row["unreadable"] == true {
            return Err(BoardError::Other("the row is broken".to_owned()));
        }
        Ok(typed(row))
    }

    fn times_read(&self, read: &str) -> usize {
        let reads = self.reads.lock().unwrap();
        reads.iter().filter(|known| *known == read).count()
    }
}

impl MonitorProjects for RecordedProjects {
    fn project(&self, project_id: &str) -> Result<Option<Project>, BoardError> {
        Ok(typed(&self.projects[project_id]["row"]))
    }

    fn columns(&self, project_id: &str) -> Result<Vec<Swimlane>, BoardError> {
        self.reads
            .lock()
            .unwrap()
            .push(format!("{project_id} columns"));
        if self.projects[project_id]["broken"] == true {
            return Err(BoardError::Other("the database is broken".to_owned()));
        }
        Ok(typed(&self.projects[project_id]["columns"]).unwrap_or_default())
    }

    fn boards(&self, project_id: &str) -> Result<Vec<BoardName>, BoardError> {
        Ok(typed(&self.projects[project_id]["boards"]).unwrap_or_default())
    }

    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, BoardError> {
        self.row(project_id, "tasks", task_id)
    }

    fn session_record(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<Option<SessionRecord>, BoardError> {
        self.row(project_id, "records", session_id)
    }

    fn workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<Workflow>, BoardError> {
        self.row(project_id, "workflows", workflow_id)
    }
}

struct RecordedSessions(Value);

impl RecordedSessions {
    fn of<T: DeserializeOwned>(&self, kind: &str, session_id: &str) -> Option<T> {
        typed(&self.0[kind][session_id])
    }
}

#[async_trait]
impl MonitorSessions for RecordedSessions {
    fn list(&self) -> Vec<ManagedSession> {
        typed(&self.0["sessions"]).unwrap()
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.of("activity", session_id)
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.of("reasons", session_id)
    }

    fn last_event(&self, session_id: &str) -> Option<SessionEvent> {
        self.of::<Vec<SessionEvent>>("events", session_id)?.pop()
    }

    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.of("usage", session_id)
    }

    async fn output_peek(&self, session_id: &str) -> Result<Vec<String>, BoardError> {
        self.of("peeks", session_id)
            .ok_or_else(|| BoardError::Other("no screen".to_owned()))
    }

    fn signals(&self) -> UnboundedReceiver<SessionSignal> {
        unbounded_channel().1
    }
}

/// Keeps each event of the log as one text: its message and its fields.
struct Lines(Arc<Mutex<Vec<String>>>);

struct Fields(String);

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!("{field}={value:?};"));
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// Plays `work` and gives the lines of the log. The rows are read on a thread of the runtime, so each of its threads listens.
fn logged(work: impl Future<Output = ()>) -> Vec<String> {
    let lines = Arc::new(Mutex::new(Vec::new()));
    kangentic_port_fixtures::keep_every_line();
    let heard = lines.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(move || {
            // It listens for as long as its thread lives.
            std::mem::forget(tracing::subscriber::set_default(Lines(heard.clone())));
        })
        .build()
        .unwrap();
    runtime.block_on(work);
    drop(runtime);
    let mut lines = lines.lock().unwrap();
    std::mem::take(&mut *lines)
}

#[test]
fn makes_the_rows_of_the_original() {
    let lines = logged(rows_of_the_original());
    // What is left out of the list is told in the log.
    for told in ["failed to resolve a project", "failed to read a workflow"] {
        let line = lines.iter().find(|line| line.contains(told));
        assert!(line.is_some_and(|line| line.contains("error=")), "{told}");
    }
}

/// A session whose shell is slow to run the agent's command is marked, and its card says that it starts.
#[tokio::test]
async fn a_row_says_whether_its_agent_is_slow_to_start() {
    let clock = FixedClock(parse_date(NOW, &TimeZone::UTC).unwrap());
    for case in load(env!("CARGO_MANIFEST_DIR"), "newer/monitor-slow-starts") {
        let world = case.raw_argument(0).unwrap();
        let projects = Arc::new(RecordedProjects::of(&world["projects"]));
        let sessions = Arc::new(RecordedSessions(world.clone()));
        let snapshot = build_monitor_snapshot(projects, sessions, HashSet::new(), &clock);
        case.assert_returns(&snapshot.await.unwrap());
    }
}

/// The snapshot without the mark of a slow start, which 0.74.0 does not know.
fn without_slow_starts(snapshot: &impl serde::Serialize) -> Value {
    let mut snapshot = serde_json::to_value(snapshot).unwrap();
    for row in snapshot["rows"].as_array_mut().unwrap() {
        assert_eq!(
            row.as_object_mut().unwrap().shift_remove("startSlow"),
            Some(json!(false))
        );
    }
    snapshot
}

async fn rows_of_the_original() {
    let clock = FixedClock(parse_date(NOW, &TimeZone::UTC).unwrap());
    let recorded = ["monitor-snapshot", "newer/monitor-snapshot-on-boards"];
    let recorded = recorded.map(|name| (name, load(env!("CARGO_MANIFEST_DIR"), name)));
    for (name, case) in recorded
        .iter()
        .flat_map(|(name, cases)| cases.iter().map(move |case| (*name, case)))
    {
        let world = case.raw_argument(0).unwrap();
        let projects = Arc::new(RecordedProjects::of(&world["projects"]));
        let sessions = Arc::new(RecordedSessions(world.clone()));
        let browser_owners: HashSet<String> = typed(&world["browserOwners"]).unwrap_or_default();
        let snapshot = build_monitor_snapshot(projects.clone(), sessions, browser_owners, &clock);
        let snapshot = snapshot.await.unwrap();
        if name.starts_with("newer/") {
            case.assert_returns(&snapshot);
        } else {
            case.assert_returns(&without_slow_starts(&snapshot));
        }
        // A project and a workflow are read once for all their sessions, also when that fails.
        for read in ["broken columns", "home workflows w", "home workflows bad"] {
            assert!(projects.times_read(read) <= 1, "{read}");
        }
    }
}

/// One row that cannot be read leaves that session out, and the others stay.
#[test]
fn leaves_out_a_session_whose_task_cannot_be_read() {
    let lines = logged(a_session_without_its_task());
    let told = "failed to build a session's row";
    let line = lines.iter().find(|line| line.contains(told)).unwrap();
    assert!(line.contains("broken"), "{line}");
}

async fn a_session_without_its_task() {
    let session = |id: &str| json!({ "id": id, "taskId": id, "projectId": "a", "status": "running", "startedAt": NOW, "transient": id == "terminal" });
    let cases = load(env!("CARGO_MANIFEST_DIR"), "monitor-snapshot");
    let worlds = cases.iter().map(|case| case.raw_argument(0).unwrap());
    let project = worlds
        .map(|world| world["projects"]["a"].clone())
        .find(|project| project["row"].is_object() && project["tasks"].is_object())
        .unwrap();
    let mut projects = json!({ "a": project });
    projects["a"]["tasks"]["broken"] = json!({ "unreadable": true });
    let sessions = json!({ "sessions": [session("broken"), session("terminal")] });
    let clock = FixedClock(parse_date(NOW, &TimeZone::UTC).unwrap());
    let snapshot = build_monitor_snapshot(
        Arc::new(RecordedProjects::of(&projects)),
        Arc::new(RecordedSessions(sessions)),
        HashSet::new(),
        &clock,
    )
    .await
    .unwrap();
    let snapshot = serde_json::to_value(&snapshot).unwrap();
    let rows = snapshot["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["sessionId"], "terminal");
}

struct RecordedSettings {
    settings: Value,
    project_path: String,
}

impl ProjectSettings for RecordedSettings {
    fn effective_config(&self, project_path: &str) -> AppConfig {
        assert_eq!(project_path, self.project_path);
        let mut config = serde_json::to_value(AppConfig::default()).unwrap();
        for (section, values) in self.settings["config"].as_object().unwrap() {
            if config[section].is_null() {
                config[section] = json!({});
            }
            let section = config[section].as_object_mut().unwrap();
            section.extend(values.as_object().unwrap().clone());
        }
        serde_json::from_value(config).unwrap()
    }

    fn shortcuts(&self, project_path: &str) -> Vec<TaskDetailBundleShortcut> {
        assert_eq!(project_path, self.project_path);
        typed(&self.settings["shortcuts"]).unwrap()
    }

    fn default_base_branch(&self, project_path: &str) -> Option<String> {
        assert_eq!(project_path, self.project_path);
        typed(&self.settings["teamBranch"])
    }
}

#[test]
fn bundles_what_a_tasks_details_need() {
    let recorded = ["task-detail-bundle", "newer/task-detail-bundle-on-boards"];
    let recorded = recorded.map(|name| (name, load(env!("CARGO_MANIFEST_DIR"), name)));
    for (name, case) in recorded
        .iter()
        .flat_map(|(name, cases)| cases.iter().map(move |case| (*name, case)))
    {
        let projects = RecordedProjects::of(case.raw_argument(0).unwrap());
        let (project_id, task_id) = (case.argument::<String>(2), case.argument::<String>(3));
        let path = &projects.projects[&project_id]["row"]["path"];
        let settings = RecordedSettings {
            settings: case.raw_argument(1).unwrap().clone(),
            project_path: path.as_str().unwrap_or_default().to_owned(),
        };
        let bundle = build_task_detail_bundle(&projects, &settings, &project_id, &task_id);
        if project_id == "broken" {
            // The original passes on whatever the database said.
            assert!(bundle.is_err());
        } else {
            let mut bundle = json!(bundle.unwrap());
            // 0.74.0 names no boards.
            if let Some(bundle) = bundle.as_object_mut()
                && !name.starts_with("newer/")
            {
                assert_eq!(bundle.shift_remove("boards"), Some(json!([])));
            }
            case.assert_returns(&bundle);
        }
    }
}

/// Sessions with a screen each, and everyone who listens to them.
#[derive(Default)]
struct FakeSessions {
    ids: Mutex<Vec<&'static str>>,
    screens: Mutex<HashMap<String, Vec<String>>>,
    /// How often a screen was read.
    reads: AtomicUsize,
    listeners: Mutex<Vec<UnboundedSender<SessionSignal>>>,
}

#[async_trait]
impl MonitorSessions for FakeSessions {
    fn list(&self) -> Vec<ManagedSession> {
        let session = |id: &&str| {
            let session = json!({
                "id": id, "taskId": "t", "projectId": "a", "status": "running", "startedAt": NOW, "transient": false,
            });
            serde_json::from_value(session).unwrap()
        };
        self.ids.lock().unwrap().iter().map(session).collect()
    }

    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }

    fn activity_reason(&self, _session_id: &str) -> Option<ActivityReason> {
        None
    }

    fn last_event(&self, _session_id: &str) -> Option<SessionEvent> {
        None
    }

    fn usage(&self, _session_id: &str) -> Option<SessionUsage> {
        None
    }

    async fn output_peek(&self, session_id: &str) -> Result<Vec<String>, BoardError> {
        let lines = self.screens.lock().unwrap().get(session_id).cloned();
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(lines.unwrap_or_default())
    }

    fn signals(&self) -> UnboundedReceiver<SessionSignal> {
        let (listener, signals) = unbounded_channel();
        self.listeners.lock().unwrap().push(listener);
        signals
    }
}

/// The cases of `monitor-peek-tracker.test.ts`.
struct Rig {
    sessions: Arc<FakeSessions>,
    sent: Arc<Mutex<Vec<Value>>>,
    tracker: MonitorPeekTracker,
}

impl Rig {
    fn new(ids: impl IntoIterator<Item = &'static str>) -> Self {
        let sessions = Arc::new(FakeSessions::default());
        sessions.ids.lock().unwrap().extend(ids);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let changes = sent.clone();
        let changed = move |peeks: IndexMap<String, Vec<String>>| {
            changes
                .lock()
                .unwrap()
                .push(serde_json::to_value(peeks).unwrap());
        };
        let tracker = MonitorPeekTracker::new(sessions.clone(), Box::new(changed));
        Self {
            sessions,
            sent,
            tracker,
        }
    }

    fn show(&self, session: &str, line: &str) {
        let lines = vec![line.to_owned()];
        self.sessions
            .screens
            .lock()
            .unwrap()
            .insert(session.to_owned(), lines);
    }

    fn signal(&self, signal: &SessionSignal) {
        let mut listeners = self.sessions.listeners.lock().unwrap();
        listeners.retain(|listener| listener.send(signal.clone()).is_ok());
    }

    fn print(&self, session: &str) {
        self.signal(&SessionSignal::OutputSeen(session.to_owned()));
    }

    /// How many listen. Whoever stopped has to run once more to let go.
    async fn listeners(&self) -> usize {
        self.settle().await;
        let listeners = self.sessions.listeners.lock().unwrap();
        listeners
            .iter()
            .filter(|listener| !listener.is_closed())
            .count()
    }

    async fn settle(&self) {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    async fn subscribe(&self, window: u64, wanted: Option<&[&str]>) {
        let wanted = wanted.map(|wanted| wanted.iter().map(|id| (*id).to_owned()).collect());
        self.tracker.subscribe(window, wanted);
        self.settle().await;
    }

    /// `PEEK_SAMPLE_INTERVAL_MS` of the original is 500.
    async fn wait(&self, intervals: u64) {
        self.wait_ms(500 * intervals + 1).await;
    }

    async fn wait_ms(&self, milliseconds: u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
        self.settle().await;
    }

    fn sent(&self) -> Vec<Value> {
        std::mem::take(&mut self.sent.lock().unwrap())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lines_never_overtake_newer_ones() {
    let sessions = Arc::new(FakeSessions::default());
    sessions.ids.lock().unwrap().push("a");
    let show = |line: &str| {
        let mut screens = sessions.screens.lock().unwrap();
        screens.insert("a".to_owned(), vec![line.to_owned()]);
    };
    let (entered, has_entered) = std::sync::mpsc::channel();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (changes, reader) = (sent.clone(), sessions.clone());
    let changed = move |peeks: IndexMap<String, Vec<String>>| {
        let line = peeks["a"][0].clone();
        if line == "old" {
            entered.send(()).unwrap();
            // The newer line was read, so nothing but the lock keeps it from passing.
            let end = std::time::Instant::now() + Duration::from_secs(10);
            while reader.reads.load(Ordering::SeqCst) < 2 {
                assert!(std::time::Instant::now() < end, "nobody read the newer one");
                std::thread::sleep(Duration::from_millis(1));
            }
            // Long enough for it to pass, if it could.
            std::thread::sleep(Duration::from_millis(100));
        }
        changes.lock().unwrap().push(line);
    };
    let tracker = MonitorPeekTracker::new(sessions.clone(), Box::new(changed));
    show("old");
    tracker.subscribe(1, None);
    has_entered.recv().unwrap();
    show("new");
    tracker.subscribe(2, None);
    let both = async {
        while sent.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), both)
        .await
        .unwrap();
    assert_eq!(*sent.lock().unwrap(), ["old", "new"]);
}

#[tokio::test(start_paused = true)]
async fn listens_only_while_a_window_wants_something() {
    let rig = Rig::new(["a"]);
    rig.show("a", "alpha");
    assert_eq!(rig.listeners().await, 0);
    rig.subscribe(1, None).await;
    rig.subscribe(1, None).await;
    rig.subscribe(2, None).await;
    assert_eq!(rig.listeners().await, 1);
    rig.tracker.unsubscribe(1);
    assert_eq!(rig.listeners().await, 1);
    rig.tracker.unsubscribe(2);
    assert_eq!(rig.listeners().await, 0);
    // No timer is left either.
    rig.sent();
    rig.show("a", "later");
    rig.print("a");
    rig.wait(3).await;
    assert!(rig.sent().is_empty());
    // Wanting nothing is the same as no window.
    rig.subscribe(1, Some(&[])).await;
    assert_eq!((rig.listeners().await, rig.sent().len()), (0, 0));
    rig.subscribe(1, Some(&["a"])).await;
    assert_eq!(
        (rig.listeners().await, rig.sent()),
        (1, vec![json!({ "a": ["later"] })])
    );
    rig.subscribe(1, Some(&[])).await;
    assert_eq!(rig.listeners().await, 0);
    rig.subscribe(1, None).await;
    rig.tracker.dispose();
    assert_eq!(rig.listeners().await, 0);
}

#[tokio::test(start_paused = true)]
async fn sends_a_new_window_what_it_does_not_have() {
    let rig = Rig::new(["a", "b"]);
    rig.show("a", "alpha");
    rig.show("b", "bravo");
    rig.subscribe(1, None).await;
    assert_eq!(rig.sent(), [json!({ "a": ["alpha"], "b": ["bravo"] })]);
    // Another window gets them too, though nothing changed.
    rig.subscribe(2, Some(&["a"])).await;
    assert_eq!(rig.sent(), [json!({ "a": ["alpha"] })]);
    rig.subscribe(2, Some(&["a"])).await;
    assert!(rig.sent().is_empty());
    rig.subscribe(2, Some(&["a", "b"])).await;
    assert_eq!(rig.sent(), [json!({ "b": ["bravo"] })]);
    // From all to some there is nothing new.
    rig.subscribe(1, Some(&["a"])).await;
    assert!(rig.sent().is_empty());
    // A session that is gone is not sent, and forgotten: if it prints once more, the same lines are new.
    rig.sessions.ids.lock().unwrap().clear();
    rig.subscribe(3, None).await;
    assert!(rig.sent().is_empty());
    rig.print("a");
    rig.wait(1).await;
    assert_eq!(rig.sent(), [json!({ "a": ["alpha"] })]);
}

#[tokio::test(start_paused = true)]
async fn sends_a_change_once_for_each_interval() {
    let rig = Rig::new(["a", "b"]);
    rig.show("a", "alpha");
    rig.show("b", "bravo");
    rig.subscribe(1, None).await;
    rig.sent();
    // Only a session that printed something is looked at.
    rig.show("a", "alpha 2");
    rig.show("b", "bravo 2");
    for _ in 0..50 {
        rig.print("a");
    }
    // Not before the half second is over.
    rig.wait_ms(490).await;
    assert!(rig.sent().is_empty());
    rig.wait_ms(11).await;
    assert_eq!(rig.sent(), [json!({ "a": ["alpha 2"] })]);
    // The same lines are not sent again.
    for _ in 0..5 {
        rig.print("a");
        rig.wait(1).await;
    }
    assert!(rig.sent().is_empty());
    // A session that ended is forgotten, so its lines count as new.
    rig.signal(&SessionSignal::Exited("a".to_owned()));
    rig.print("a");
    rig.wait(1).await;
    assert_eq!(rig.sent(), [json!({ "a": ["alpha 2"] })]);
    // An empty screen is not sent.
    rig.sessions.screens.lock().unwrap().clear();
    rig.print("a");
    rig.wait(2).await;
    assert!(rig.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn looks_at_what_any_window_wants() {
    let rig = Rig::new(["a", "b", "c"]);
    rig.subscribe(1, Some(&["a"])).await;
    rig.subscribe(2, Some(&["b"])).await;
    for (session, line) in [("a", "alpha"), ("b", "bravo"), ("c", "charlie")] {
        rig.show(session, line);
        rig.print(session);
    }
    rig.wait(1).await;
    assert_eq!(rig.sent(), [json!({ "a": ["alpha"], "b": ["bravo"] })]);
    rig.tracker.unsubscribe(1);
    rig.show("a", "alpha 2");
    rig.print("a");
    rig.wait(1).await;
    assert!(rig.sent().is_empty());
    // A window that wants all of them gets the others too.
    rig.subscribe(3, None).await;
    rig.sent();
    rig.show("c", "charlie 2");
    rig.print("c");
    rig.wait(1).await;
    assert_eq!(rig.sent(), [json!({ "c": ["charlie 2"] })]);
    // What was printed before a window closed is no longer looked at.
    rig.show("a", "alpha 3");
    rig.print("a");
    rig.settle().await;
    rig.tracker.unsubscribe(3);
    rig.wait(1).await;
    assert!(rig.sent().is_empty());
}

/// The channel of the sessions ends when the app lets go of them.
#[tokio::test(start_paused = true)]
async fn looking_ends_with_the_signals_of_the_sessions() {
    let rig = Rig::new(["a"]);
    rig.subscribe(1, None).await;
    rig.sessions.listeners.lock().unwrap().clear();
    rig.settle().await;
    let read = rig.sessions.reads.load(Ordering::SeqCst);
    rig.wait(3).await;
    assert_eq!(rig.sessions.reads.load(Ordering::SeqCst), read);
}

#[test]
fn a_session_says_what_it_is_for() {
    use kangentic_shared_domain::sessions::SessionOwner as _;

    let session: ManagedSession = serde_json::from_value(json!({
        "id": "a", "taskId": "t", "projectId": "a", "status": "running", "startedAt": NOW,
        "transient": true, "workflowId": "w",
    }))
    .unwrap();
    assert!(session.is_transient());
    assert_eq!(session.workflow_id(), Some("w"));
}
