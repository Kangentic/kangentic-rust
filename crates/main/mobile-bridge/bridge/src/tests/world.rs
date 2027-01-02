//! The made-up app of `fixtures/record/app.ts`: what the script says is there, and a list of what was asked of it.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::OpenToolCall;
use kangentic_agent_core::project_context::LiveAgents;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::FixedTags;
use kangentic_config::outside::Later;
use kangentic_ipc_task_lifecycle::agents::column_run_groups::RunGroups;
use kangentic_ipc_task_lifecycle::app::{ColumnSlots, QueuedStart};
use kangentic_mobile_bridge_relay::push::notifier::PushActivitySnapshot;
use kangentic_protocol::events::payloads::PermissionWaitKind;
use kangentic_pty_host::protocol::SeedFrame;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_sessions::events::{Events, ManagerEvent, TurnEnded};
use kangentic_pty_sessions::manager::{CommandTerminalEnd, MobileTerminals};
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, ArchivedTasksPreview, BacklogTask, GitDiffFilesInput,
    GitDiffFilesResult, GitFileContentInput, GitFileContentResult, PRChecks, PrChecksSendResult,
    Project, ProjectBoard, ProjectGroup, PtyResizeOrigin, QueueSnapshot, ResolvedExecutionTarget,
    Session, SessionSummary, SessionUsage, StoredCliTarget, Swimlane, Task, TaskMoveRecordOrigin,
    Workflow, WorkflowSummary,
};
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::app::{
    Asked, ChecksFailure, PhoneBoards, PhoneDiffs, PhonePullRequests, PhoneWorkflows,
};
use crate::phone_sessions::{OpenPrompt, PhoneSessions};
use crate::report::{PhoneReports, caught_error};
use crate::testing::{Log, PlainFacts};

/// Says that a move or a pause is certain now.
type Certain = Box<dyn FnOnce()>;
type Known<T> = Result<T, WorkflowError>;
/// Its number, the folder and who hears.
type Watch = (u64, String, Rc<dyn Fn()>);
type Given = Result<Value, ChecksFailure>;
/// What a later step answers, whoever asked.
type Waiting = Arc<Mutex<VecDeque<oneshot::Sender<Given>>>>;

pub(super) struct World {
    /// As the script wrote it.
    facts: RefCell<Value>,
    pub(super) log: Arc<Log>,
    pub(super) words: Rc<SpawnProgress>,
    waiting: Waiting,
    certain: RefCell<VecDeque<Certain>>,
    worker: Arc<Worker>,
    events: Events,
    watched: RefCell<Vec<Watch>>,
    /// What the phone link gave the terminals.
    pub(super) terminals: RefCell<Option<Rc<dyn MobileTerminals>>>,
    this: std::rc::Weak<Self>,
}

pub(super) fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{error}: {value}"))
}

/// A recorded value over the defaults.
fn merge(into: &mut Value, over: &Value) {
    match (into, over) {
        (Value::Object(into), Value::Object(over)) => {
            for (key, value) in over {
                merge(into.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (into, over) => *into = over.clone(),
    }
}

pub(super) fn or_gone(value: Value) -> Asked<Value> {
    if value == "gone" {
        return Err(Caught::named("TypeError", "the database is gone").into());
    }
    Ok(value)
}

fn wait_for(waiting: &Waiting) -> oneshot::Receiver<Given> {
    let (sender, answer) = oneshot::channel();
    waiting.lock().unwrap().push_back(sender);
    answer
}

fn failure(given: ChecksFailure) -> kangentic_automations::app::Failure {
    match given {
        ChecksFailure::Other(caught) => caught.into(),
        given => panic!("no handler is given {given:?} here"),
    }
}

/// `textOf` of the recorder.
fn text_of(text: &Value) -> String {
    if let Some(text) = text.as_str() {
        return text.to_owned();
    }
    let count = |key: &str| usize::try_from(text[key].as_u64().unwrap()).unwrap();
    if let Some(part) = text["repeat"].as_str() {
        return part.repeat(count("times"));
    }
    let mut state = 1_u32;
    let characters = (0..count("noise")).map(|_| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        char::from(48 + u8::try_from((state >> 16) % 64).unwrap())
    });
    characters.collect()
}

/// The search worker and the agents.
pub(super) struct Worker {
    facts: Mutex<Value>,
    pub(super) log: Arc<Log>,
    waiting: Waiting,
}

impl Worker {
    pub(super) fn fact(&self, key: &str) -> Value {
        self.facts.lock().unwrap()[key].clone()
    }

    /// Waits for a later step.
    pub(super) async fn given(&self) {
        wait_for(&self.waiting).await.unwrap().unwrap();
    }
}

impl RetrievalCalls for Worker {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        _: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        self.log.note(json!({ "worker": method, "asked": params }));
        let failed = |name: &str, message: &str| {
            CallError::Failed(WorkerFailure {
                message: message.to_owned(),
                name: Some(name.to_owned()),
                code: None,
            })
        };
        let reply = self.facts.lock().unwrap()["replies"][method].clone();
        if reply == "gone" {
            return Box::pin(async move { Err(failed("TypeError", "the database is gone")) });
        }
        if !reply.is_null() {
            return Box::pin(async { Ok(reply) });
        }
        let answer = wait_for(&self.waiting);
        Box::pin(async move {
            answer.await.unwrap().map_err(|given| match given {
                ChecksFailure::Other(caught) => failed(
                    caught.error().name.as_deref().unwrap_or("Error"),
                    &caught.error().message,
                ),
                given => panic!("the worker is given {given:?}"),
            })
        })
    }

    fn notify_running(&self, method: &'static str, params: Value) {
        self.log
            .note(json!({ "workerHears": method, "asked": params }));
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

impl RemoteExecutionAgents for Worker {
    fn names(&self) -> Vec<String> {
        vec!["near".to_owned(), "far".to_owned()]
    }

    fn known_targets(&self, agent: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        let targets = self.facts.lock().unwrap()["remoteTargets"].clone();
        if agent == "near" || targets.is_null() {
            return Vec::new();
        }
        read(&targets)
    }

    fn adopt_targets(&self, _: &str, _: Vec<(String, ResolvedExecutionTarget)>) {}
}

impl LiveAgents for Worker {
    fn session_type(&self, agent: &str) -> Option<String> {
        self.names()
            .contains(&agent.to_owned())
            .then(|| format!("{agent}_agent"))
    }
}

/// Tells the log when it is dropped.
struct Tapped(Arc<Log>, String);

impl Drop for Tapped {
    fn drop(&mut self) {
        self.0.note(json!({ "tapsNoMore": self.1 }));
    }
}

/// An event of the session manager, from the values the original emits it with.
pub(super) fn manager_event(name: &str, values: &[Value]) -> ManagerEvent {
    if name == "turn-ended" {
        let turn = &values[0];
        return ManagerEvent::TurnEnded(Box::new(TurnEnded {
            session_id: read(&turn["sessionId"]),
            task_id: read(&turn["taskId"]),
            project_id: read(&turn["projectId"]),
            agent_session_id: read(&turn["agentSessionId"]),
            isolated_swimlane_id: read(&turn["isolatedSwimlaneId"]),
            turn_started_at: read(&turn["turnStartedAt"]),
            work_serial: read(&turn["workSerial"]),
            transcript_anchor: None,
            held_reported: false,
        }));
    }
    let session_id = values[0].as_str().unwrap().to_owned();
    let grid = || Grid {
        cols: read(&values[1]),
        rows: read(&values[2]),
    };
    match name {
        "data-tap" => ManagerEvent::DataTap {
            session_id,
            data: read(&values[1]),
            end_offset: read(&values[2]),
        },
        "pty-resize" => ManagerEvent::PtyResize {
            session_id,
            grid: grid(),
            origin: PtyResizeOrigin::Desktop,
        },
        "activity" => ManagerEvent::Activity {
            session_id,
            activity: read(&values[1]),
            reason: read(&values[2]),
        },
        "activity-reason" => ManagerEvent::ActivityReason {
            session_id,
            activity: read(&values[1]),
            reason: read(&values[2]),
        },
        "usage" => ManagerEvent::Usage {
            session_id,
            usage: read(&values[1]),
        },
        "event" => ManagerEvent::Event {
            session_id,
            event: read(&values[1]),
        },
        "exit" => ManagerEvent::Exit {
            session_id,
            exit_code: read(&values[1]),
            intentional: values.get(2).is_some_and(|value| value == true),
        },
        "plan-exit" => ManagerEvent::PlanExit { session_id },
        "session-changed" => ManagerEvent::SessionChanged {
            session_id,
            session: read(&values[1]),
        },
        "session-removed" => ManagerEvent::SessionRemoved {
            session_id,
            session: read(&values[1]),
        },
        other => panic!("no event is called {other}"),
    }
}

impl World {
    pub(super) fn new(facts: Value, log: Arc<Log>, words: Rc<SpawnProgress>) -> Rc<Self> {
        let waiting = Waiting::default();
        let worker = Arc::new(Worker {
            facts: Mutex::new(facts.clone()),
            log: Arc::clone(&log),
            waiting: Arc::clone(&waiting),
        });
        Rc::new_cyclic(|this| Self {
            facts: RefCell::new(facts),
            log,
            words,
            waiting,
            certain: RefCell::default(),
            worker,
            events: Events::default(),
            watched: RefCell::default(),
            terminals: RefCell::default(),
            this: this.clone(),
        })
    }

    /// The fact at a path of keys, `Null` when the script has none.
    pub(super) fn fact(&self, path: &[&str]) -> Value {
        let facts = self.facts.borrow();
        let found = path.iter().try_fold(&*facts, |fact, key| fact.get(key));
        found.cloned().unwrap_or(Value::Null)
    }

    pub(super) fn list<T: DeserializeOwned>(&self, path: &[&str]) -> Asked<Vec<T>> {
        let rows = or_gone(self.fact(path))?;
        Ok(if rows.is_null() {
            Vec::new()
        } else {
            read(&rows)
        })
    }

    pub(super) fn change(&self, changes: &Value) {
        let mut facts = self.facts.borrow_mut();
        for (key, value) in changes.as_object().unwrap() {
            facts[key] = value.clone();
        }
        *self.worker.facts.lock().unwrap() = facts.clone();
    }

    pub(super) fn answer(&self, given: Given) {
        let waiting = self.waiting.lock().unwrap().pop_front();
        waiting.expect("somebody waits").send(given).ok();
    }

    fn later<T: DeserializeOwned>(&self) -> LocalBoxFuture<'static, Result<T, ChecksFailure>> {
        let answer = wait_for(&self.waiting);
        async { answer.await.unwrap().map(|given| read(&given)) }.boxed_local()
    }

    /// What the script has at the path, or what a later step answers.
    pub(super) fn now_or_later(&self, path: &[&str]) -> LocalBoxFuture<'static, Asked<Value>> {
        let fact = self.fact(path);
        if !fact.is_null() {
            return async { or_gone(fact) }.boxed_local();
        }
        self.given()
    }

    /// What a later step answers.
    pub(super) fn given(&self) -> LocalBoxFuture<'static, Asked<Value>> {
        let answer = wait_for(&self.waiting);
        async { answer.await.unwrap().map_err(failure) }.boxed_local()
    }

    /// `untilCertain` of the recorder.
    pub(super) fn until_certain(
        &self,
        becomes_certain: Certain,
    ) -> LocalBoxFuture<'static, Asked<Value>> {
        let how = self.fact(&["atOnce"]);
        if how.is_null() {
            self.certain.borrow_mut().push_back(becomes_certain);
            return self.given();
        }
        becomes_certain();
        let ended = if how == "fails" {
            Err(Caught::named("TypeError", "it broke").into())
        } else {
            Ok(Value::Null)
        };
        async { ended }.boxed_local()
    }

    pub(super) fn is_certain(&self) {
        let certain = self.certain.borrow_mut().pop_front();
        if let Some(certain) = certain {
            certain();
        }
    }

    pub(super) fn this(&self) -> Rc<Self> {
        self.this.upgrade().unwrap()
    }

    pub(super) fn worker(&self) -> Arc<Worker> {
        Arc::clone(&self.worker)
    }

    pub(super) fn names(&self, list: &str, id: &str) -> bool {
        let names: Vec<String> = self.list(&[list]).unwrap();
        names.iter().any(|name| name == id)
    }

    pub(super) fn files_change(&self, folder: &str) {
        let watched = self.watched.borrow();
        let of_folder = watched.iter().filter(|(_, watched, _)| watched == folder);
        let listeners: Vec<_> = of_folder
            .map(|(_, _, listener)| Rc::clone(listener))
            .collect();
        drop(watched);
        for listener in listeners {
            listener();
        }
    }
}

impl Projects for World {
    fn list(&self) -> Known<Vec<Project>> {
        Self::list(self, &["projects"]).map_err(WorkflowError::App)
    }

    fn list_hidden(&self) -> Known<Vec<Project>> {
        Ok(Vec::new())
    }

    fn get(&self, project_id: &str) -> Known<Option<Project>> {
        let projects = Projects::list(self)?;
        Ok(projects
            .into_iter()
            .find(|project| project.id == project_id))
    }

    fn is_hidden(&self, _project_id: &str) -> Known<bool> {
        Ok(false)
    }

    fn list_including_hidden(&self) -> Known<Vec<Project>> {
        Projects::list(self)
    }

    fn context_path(&self, project_id: &str) -> Known<Option<String>> {
        Ok(self.get(project_id)?.map(|project| project.path))
    }
}

impl PhoneBoards for World {
    fn projects(&self) -> &dyn Projects {
        self
    }

    fn project_groups(&self) -> Asked<Vec<ProjectGroup>> {
        self.list(&["groups"])
    }

    fn boards(&self, project_id: &str) -> Asked<Vec<ProjectBoard>> {
        self.list(&["boards", project_id])
    }

    fn columns(&self, project_id: &str) -> Asked<Vec<Swimlane>> {
        self.list(&["columns", project_id])
    }

    fn tasks(&self, project_id: &str, column_id: Option<&str>) -> Asked<Vec<Task>> {
        let mut tasks: Vec<Task> = self.list(&["tasks", project_id])?;
        let column_id = column_id.filter(|id| !id.is_empty());
        tasks.retain(|task| {
            task.archived_at.is_none()
                && column_id.is_none_or(|column_id| task.swimlane_id == column_id)
        });
        Ok(tasks)
    }

    fn task(&self, project_id: &str, task_id: &str) -> Asked<Option<Task>> {
        let tasks: Vec<Task> = self.list(&["tasks", project_id])?;
        Ok(tasks.into_iter().find(|task| task.id == task_id))
    }

    fn last_move_origin(
        &self,
        project_id: &str,
        task_id: &str,
        swimlane_id: &str,
    ) -> Asked<Option<TaskMoveRecordOrigin>> {
        or_gone(self.fact(&["tasks", project_id]))?;
        Ok(read(
            &self.fact(&["visits", &format!("{task_id} in {swimlane_id}")]),
        ))
    }

    fn archived_tasks(
        &self,
        project_id: &str,
        limit: u64,
        offset: u64,
    ) -> Asked<ArchivedTasksPreview> {
        let mut tasks: Vec<Task> = self.list(&["tasks", project_id])?;
        tasks.retain(|task| task.archived_at.is_some());
        self.log.note(json!({ "archivedPage": [limit, offset] }));
        let total = tasks.len();
        let (limit, offset) = (
            usize::try_from(limit).unwrap(),
            usize::try_from(offset).unwrap(),
        );
        Ok(ArchivedTasksPreview {
            total_count: u32::try_from(total).unwrap().into(),
            tasks: tasks.into_iter().skip(offset).take(limit).collect(),
        })
    }

    fn session_summary(&self, project_id: &str, task_id: &str) -> Asked<Option<SessionSummary>> {
        or_gone(self.fact(&["tasks", project_id]))?;
        Ok(read(&self.fact(&["summaries", task_id])))
    }

    fn has_session(&self, project_id: &str, session_id: &str) -> Asked<bool> {
        let ran: Vec<String> = self.list(&["ran", project_id])?;
        Ok(ran.iter().any(|id| id == session_id))
    }

    fn backlog(&self, project_id: &str) -> Asked<Vec<BacklogTask>> {
        self.list(&["backlog", project_id])
    }

    fn queue(&self) -> Asked<QueueSnapshot> {
        let queue = self.fact(&["queue"]);
        Ok(if queue.is_null() {
            QueueSnapshot {
                columns: Vec::new(),
                global: Vec::new(),
            }
        } else {
            read(&queue)
        })
    }

    fn run_groups(&self, project_id: &str) -> RunGroups {
        RunGroups::read(self, &self.words, project_id)
    }

    fn spawn_progress(&self) -> IndexMap<String, String> {
        self.words.in_flight()
    }

    fn settings(&self, project_path: &str) -> AppConfig {
        let path = if project_path.is_empty() {
            "none"
        } else {
            project_path
        };
        let mut settings = serde_json::to_value(AppConfig::default()).unwrap();
        let own = self.fact(&["settings", path]);
        if !own.is_null() {
            merge(&mut settings, &own);
        }
        read(&settings)
    }

    fn default_base_branch(&self, project_path: &str) -> String {
        let branch = self.fact(&["baseBranches", project_path]);
        branch.as_str().unwrap_or("main").to_owned()
    }
}

impl ColumnSlots for World {
    fn blocks(&self, _project_id: &str, _task_id: &str) -> bool {
        false
    }

    fn holders(&self) -> Vec<ColumnHolder> {
        let holders: Vec<Value> = self.list(&["holders"]).unwrap();
        let text = |holder: &Value, key: &str| holder[key].as_str().unwrap().to_owned();
        let holders = holders.iter().map(|holder| ColumnHolder {
            project_id: text(holder, "projectId"),
            task_id: text(holder, "taskId"),
            session_id: None,
        });
        holders.collect()
    }

    fn claims(&self, project_id: &str) -> HashSet<String> {
        let claims: Vec<String> = self.list(&["claims", project_id]).unwrap();
        claims.into_iter().collect()
    }

    fn queued(&self) -> Vec<QueuedStart> {
        Vec::new()
    }
}

fn size_of(size: &Value) -> Option<Grid> {
    (!size.is_null()).then(|| Grid {
        cols: read(&size["cols"]),
        rows: read(&size["rows"]),
    })
}

impl PhoneSessions for World {
    fn session(&self, session_id: &str) -> Option<Session> {
        let sessions = PhoneSessions::list(self);
        sessions
            .into_iter()
            .find(|session| session.id == session_id)
    }

    fn list(&self) -> Vec<Session> {
        Self::list(self, &["sessions"]).unwrap()
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        read(&self.fact(&["agentNames", session_id]))
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        read(&self.fact(&["cliTargets", session_id]))
    }

    fn transcript_path(&self, session_id: &str) -> Option<String> {
        read(&self.fact(&["transcriptPaths", session_id]))
    }

    fn activities(&self) -> IndexMap<String, ActivityState> {
        let activity = self.fact(&["activity"]);
        if activity.is_null() {
            IndexMap::new()
        } else {
            read(&activity)
        }
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        read(&self.fact(&["reasons", session_id]))
    }

    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        read(&self.fact(&["usage", session_id]))
    }

    fn activity_snapshot(&self, session_id: &str) -> Option<PushActivitySnapshot> {
        let snapshot = self.fact(&["snapshots", session_id]);
        let kind = snapshot["permissionWaitKind"].as_str();
        Some(PushActivitySnapshot {
            activity: read(snapshot.get("activity")?),
            permission_pending: snapshot["permissionPending"] == true,
            permission_wait_kind: kind.and_then(PermissionWaitKind::from_wire),
        })
    }

    fn set_mobile_terminals(&self, terminals: Rc<dyn MobileTerminals>) {
        self.terminals.replace(Some(terminals));
    }

    fn open_prompt(&self, session_id: &str) -> Option<OpenPrompt> {
        let facts = self.facts.borrow();
        let awaited = facts.get("prompts")?.get(session_id)?;
        Some(OpenPrompt {
            awaited_tool_id: read(awaited),
        })
    }

    fn open_tool_call(&self, session_id: &str, tool_id: &str) -> Option<OpenToolCall> {
        let calls: Vec<OpenToolCall> = Self::list(self, &["calls", session_id]).unwrap();
        // The recorder's clock begins at a million.
        let call = calls
            .into_iter()
            .find(|call| call.id.as_deref() == Some(tool_id))?;
        Some(OpenToolCall {
            since: (call.since.get() - 1_000_000.0).into(),
            ..call
        })
    }

    fn last_user_input_at(&self, session_id: &str) -> Option<f64> {
        let typed_at: Option<f64> = read(&self.fact(&["typedAt", session_id]));
        typed_at.map(|at| at - 1_000_000.0)
    }

    fn is_ending(&self, session_id: &str) -> bool {
        self.names("ending", session_id)
    }

    fn end_command_terminal(&self, session_id: &str) -> CommandTerminalEnd {
        self.log.note(json!({ "endsTerminal": session_id }));
        match self.fact(&["ends", session_id]).as_str() {
            Some("ended") => CommandTerminalEnd::Ended,
            Some("not-command-terminal") => CommandTerminalEnd::NotCommandTerminal,
            _ => CommandTerminalEnd::NotFound,
        }
    }

    fn is_writable(&self, session_id: &str) -> bool {
        self.names("writable", session_id)
    }

    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.names("starting", session_id)
    }

    fn write(&self, session_id: &str, data: &str) {
        self.log
            .note(json!({ "writes": data, "to": session_id, "as": "user" }));
    }

    fn size(&self, session_id: &str) -> Option<Grid> {
        size_of(&self.fact(&["sizes", session_id]))
    }

    fn desktop_size(&self, session_id: &str) -> Option<Grid> {
        size_of(&self.fact(&["desktopSizes", session_id]))
    }

    fn resize(&self, session_id: &str, size: Grid, origin: PtyResizeOrigin) -> bool {
        self.log.note(json!({
            "resizes": session_id, "cols": size.cols, "rows": size.rows, "as": origin,
        }));
        self.fact(&["colsChange"]) == true
    }

    fn park_size(&self, session_id: &str) {
        self.log.note(json!({ "parks": session_id }));
    }

    fn reconsider_size(&self, session_id: &str) {
        self.log.note(json!({ "reconsiders": session_id }));
    }

    fn tap_output(&self, session_id: &str) -> Box<dyn Any> {
        self.log.note(json!({ "taps": session_id }));
        Box::new(Tapped(Arc::clone(&self.log), session_id.to_owned()))
    }

    fn seed_frame(
        &self,
        session_id: &str,
        history: Option<u32>,
    ) -> LocalBoxFuture<'static, Asked<SeedFrame>> {
        self.log
            .note(json!({ "seedOf": session_id, "history": history }));
        let key = history.map_or_else(
            || session_id.to_owned(),
            |history| format!("{session_id}:{history}"),
        );
        let seed = self.now_or_later(&["seeds", &key]);
        async {
            // The terminal host never answers at once.
            tokio::task::yield_now().await;
            let seed = seed.await?;
            Ok(SeedFrame {
                frame: text_of(&seed["text"]),
                barrier_offset: read(&seed["barrier"]),
                settle_ms: 3.0.into(),
                serialize_ms: 1.5.into(),
            })
        }
        .boxed_local()
    }

    fn screen(&self, session_id: &str) -> LocalBoxFuture<'static, Asked<String>> {
        self.log.note(json!({ "screenOf": session_id }));
        let screen = self.now_or_later(&["screens", session_id]);
        async { Ok(text_of(&screen.await?)) }.boxed_local()
    }

    fn events(&self) -> &Events {
        &self.events
    }
}

impl PhoneWorkflows for World {
    fn summaries(&self, home_project_id: &str) -> Asked<Vec<WorkflowSummary>> {
        self.log.note(json!({ "summariesOf": home_project_id }));
        self.list(&["workflows", home_project_id])
    }

    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Asked<Option<Workflow>> {
        let workflow_id = task.workflow_id.as_deref().unwrap();
        self.log
            .note(json!({ "workflowOf": workflow_id, "in": project_id }));
        Ok(read(&or_gone(self.fact(&["finished", workflow_id]))?))
    }

    fn is_running_step_task(&self, project_id: &str, task_id: &str) -> bool {
        self.names("runningSteps", &format!("{project_id}/{task_id}"))
    }

    fn is_task_stopped(&self, task: &Task, column: &Swimlane) -> bool {
        let stopped: Vec<String> = Self::list(self, &["stopped"]).unwrap();
        stopped.contains(&format!("{} in {}", task.id, column.id))
    }

    fn refuses_move(&self, _project_id: &str, task: &Task, to_swimlane_id: &str) -> Asked<bool> {
        Ok(self.names("locked", &format!("{} to {to_swimlane_id}", task.id)))
    }
}

impl PhoneDiffs for World {
    fn files(
        &self,
        git_directory: &str,
        input: GitDiffFilesInput,
    ) -> LocalBoxFuture<'static, Asked<GitDiffFilesResult>> {
        self.log
            .note(json!({ "filesIn": git_directory, "input": input }));
        let mut files = self.fact(&["diffs", git_directory]);
        if files.is_null() {
            files = json!({ "files": [], "totalInsertions": 0, "totalDeletions": 0 });
        }
        async { Ok(read(&or_gone(files)?)) }.boxed_local()
    }

    fn file_content(
        &self,
        git_directory: &str,
        input: GitFileContentInput,
    ) -> LocalBoxFuture<'static, Asked<GitFileContentResult>> {
        self.log
            .note(json!({ "contentIn": git_directory, "input": input }));
        let mut content = self.fact(&["contents", &input.file_path]);
        if content.is_null() {
            content = json!("gone");
        }
        async {
            let mut content = or_gone(content)?;
            for side in ["original", "modified"] {
                content[side] = text_of(&content[side]).into();
            }
            Ok(read(&content))
        }
        .boxed_local()
    }

    fn watch(&self, git_directory: &str, on_change: Rc<dyn Fn()>) -> Box<dyn FnOnce()> {
        self.log.note(json!({ "watches": git_directory }));
        let mut watched = self.watched.borrow_mut();
        let number = watched.last().map_or(0, |(number, _, _)| number + 1);
        watched.push((number, git_directory.to_owned(), on_change));
        let (this, folder) = (self.this(), git_directory.to_owned());
        Box::new(move || {
            this.log.note(json!({ "watchesNoMore": folder }));
            this.watched
                .borrow_mut()
                .retain(|(other, _, _)| *other != number);
        })
    }

    fn release_under(&self, path_prefix: &str) {
        self.log.note(json!({ "releasesUnder": path_prefix }));
    }

    fn close_all(&self) {
        self.log.note(json!({ "watches": "nothing more" }));
    }
}

impl PhonePullRequests for World {
    fn list_checks(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<PRChecks>, ChecksFailure>> {
        self.log
            .note(json!({ "listsChecksOf": task_id, "in": project_id }));
        self.later()
    }

    fn send_failed_checks(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<PrChecksSendResult, ChecksFailure>> {
        self.log
            .note(json!({ "sendsChecksOf": task_id, "in": project_id }));
        self.later()
    }
}

impl PhoneReports for World {
    fn failed(&self, error: &(dyn std::error::Error + 'static), tags: FixedTags<'_>) {
        let caught = caught_error(error, &PlainFacts);
        // The real one sends no refusal.
        if caught.facts().is_user_configuration {
            return;
        }
        let name = caught.error().name.clone();
        let tags: Value = tags.iter().copied().collect();
        self.log.note(json!({ "report": name, "tags": tags }));
    }
}
