//! The parts of the app the artifacts ask, as fakes a test fills in.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{BoxFuture, ready};
use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_app_traits::{
    Announcements, PartError, ProjectDatabases, Projects, Sessions, Settings,
};
use kangentic_artifacts::artifacts::domain_report::MessageReports;
use kangentic_artifacts::artifacts::outside::{Agents, ArtifactAgent, DesignerSessions};
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_shared_types::{
    ActivityState, AppConfig, ArtifactsConfig, Number, Project, ProjectRemote, Session,
    SessionStatus, SessionUsage, SpawnSessionInput, StoredCliTarget,
};
use rusqlite::Connection;
use serde_json::{Value, json};

pub const PROJECT: &str = "project-1";

/// A session with nothing set but who it belongs to.
pub fn session(id: &str, project_id: &str) -> Session {
    serde_json::from_value(json!({
        "id": id,
        "taskId": "",
        "projectId": project_id,
        "pid": null,
        "status": SessionStatus::Running,
        "shell": "",
        "cwd": "/repos/app",
        "startedAt": "2026-11-24T23:30:05.007Z",
        "exitCode": null,
        "resuming": false,
        "agentSessionId": null,
    }))
    .unwrap()
}

/// Makes the error of a call. Each call has one of its own, because a reporter marks the one it was handed.
type MakeError = Box<dyn Fn() -> PartError + Send + Sync>;

/// The database of every project whose id starts as [`PROJECT`]'s does, and projects that have none or whose
/// database does not open.
pub struct FakeDatabases {
    connection: Mutex<Connection>,
    broken: Mutex<HashMap<String, MakeError>>,
}

impl FakeDatabases {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            connection: Mutex::new(project_in_memory(&SystemStamps).unwrap()),
            broken: Mutex::default(),
        })
    }

    pub fn break_project(
        &self,
        project_id: &str,
        error: impl Fn() -> PartError + Send + Sync + 'static,
    ) {
        let mut broken = self.broken.lock().unwrap();
        broken.insert(project_id.to_owned(), Box::new(error));
    }

    pub fn tasks<T>(&self, work: impl FnOnce(&TaskRepository<'_>) -> T) -> T {
        self.connection(|connection| work(&TaskRepository::new(connection, &SystemStamps)))
    }

    pub fn connection<T>(&self, work: impl FnOnce(&Connection) -> T) -> T {
        work(&self.connection.lock().unwrap())
    }

    /// Makes a task in the first column that is no role's, and says its id.
    pub fn add_task(&self) -> String {
        self.connection(|connection| {
            let columns = SwimlaneRepository::new(connection, &SystemStamps)
                .list_home()
                .unwrap();
            let column = columns
                .into_iter()
                .find(|column| column.role.is_none())
                .unwrap();
            let input = json!({ "title": "Task", "description": "", "swimlane_id": column.id });
            let tasks = TaskRepository::new(connection, &SystemStamps);
            tasks
                .create(serde_json::from_value(input).unwrap())
                .unwrap()
                .id
        })
    }
}

impl ProjectDatabases for FakeDatabases {
    fn with_existing(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), PartError> {
        if let Some(error) = self.broken.lock().unwrap().get(project_id) {
            return Err(error());
        }
        if project_id.starts_with("project-") {
            work(&self.connection.lock().unwrap());
        }
        Ok(())
    }

    fn with_project(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), PartError> {
        self.with_existing(project_id, work)
    }
}

type Always<T> = Box<dyn Fn(&FakeSessions, &str) -> T + Send + Sync>;

/// What a session answers to one question: first each answer that was lined up, then always the same.
#[derive(Default)]
pub struct Answers<T> {
    once: Mutex<VecDeque<BoxFuture<'static, T>>>,
    always: Mutex<Option<Always<T>>>,
}

impl<T: Send + 'static> Answers<T> {
    pub fn once(&self, answer: impl Future<Output = T> + Send + 'static) {
        self.once.lock().unwrap().push_back(Box::pin(answer));
    }

    pub fn always(&self, answer: impl Fn(&FakeSessions, &str) -> T + Send + Sync + 'static) {
        *self.always.lock().unwrap() = Some(Box::new(answer));
    }

    fn next(
        &self,
        sessions: &FakeSessions,
        session_id: &str,
        otherwise: T,
    ) -> BoxFuture<'static, T> {
        if let Some(answer) = self.once.lock().unwrap().pop_front() {
            return answer;
        }
        let always = self.always.lock().unwrap();
        let answer = always.as_ref().map(|answer| answer(sessions, session_id));
        Box::pin(ready(answer.unwrap_or(otherwise)))
    }
}

/// What is done as a session is killed.
type OnKill = Arc<dyn Fn(&str) + Send + Sync>;

/// The sessions, what each answers, and what was asked.
#[derive(Default)]
pub struct FakeSessions {
    pub rows: Mutex<IndexMap<String, Session>>,
    pub tasks: Mutex<HashMap<String, String>>,
    pub agents: Mutex<HashMap<String, String>>,
    /// `None` cannot be read.
    pub scrollback: Mutex<Option<String>>,
    pub scrollback_reads: Mutex<Vec<Option<usize>>>,
    pub project_questions: Mutex<u32>,
    pub usage: Mutex<HashMap<String, SessionUsage>>,
    /// Databases that nobody may hold while a session is asked what it used.
    pub asked_without: Mutex<Option<Arc<FakeDatabases>>>,
    pub tool_calls: Mutex<u32>,
    /// What was done to the sessions, and each wait for an agent, in order.
    pub calls: Mutex<Vec<String>>,
    pub spawned: Mutex<Vec<SpawnSessionInput>>,
    /// How a session comes out of its spawn, when not running.
    pub spawn_status: Mutex<Option<SessionStatus>>,
    /// Why a spawn fails.
    pub spawn_error: Mutex<Option<&'static str>>,
    pub agent_ready: Answers<bool>,
    pub input_ready: Answers<bool>,
    pub startup_drawn: Answers<()>,
    pub agent_left: Answers<bool>,
    pub is_line_pending: AtomicBool,
    pub late_line: Answers<bool>,
    pub exits: Answers<()>,
    pub on_kill: Mutex<Option<OnKill>>,
    /// What is done as it is asked whether the task of a session is open.
    pub on_is_open: Mutex<Option<OnKill>>,
    pub activities: Mutex<HashMap<String, ActivityState>>,
    pub draft: Mutex<Option<String>>,
    pub is_open: AtomicBool,
    pub runs_in_background: AtomicBool,
    pub cli_target: Mutex<Option<StoredCliTarget>>,
}

impl FakeSessions {
    pub fn add(&self, id: &str, change: impl FnOnce(&mut Session)) {
        let mut row = session(id, PROJECT);
        change(&mut row);
        self.rows.lock().unwrap().insert(id.to_owned(), row);
    }

    fn assert_no_database_held(&self) {
        if let Some(databases) = &*self.asked_without.lock().unwrap() {
            assert!(
                databases.connection.try_lock().is_ok(),
                "a database is held"
            );
        }
    }

    fn log(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    /// The calls that start like this, without their start.
    pub fn called(&self, start: &str) -> Vec<String> {
        let calls = self.calls.lock().unwrap();
        let rest = calls
            .iter()
            .filter_map(|call| call.strip_prefix(start)?.strip_prefix(' '));
        rest.map(str::to_owned).collect()
    }

    pub fn change(&self, id: &str, change: impl FnOnce(&mut Session)) {
        change(self.rows.lock().unwrap().get_mut(id).unwrap());
    }

    pub fn work_on(&self, id: &str, task_id: &str) {
        self.tasks
            .lock()
            .unwrap()
            .insert(id.to_owned(), task_id.to_owned());
    }
}

#[async_trait]
impl Sessions for FakeSessions {
    fn get(&self, session_id: &str) -> Option<Session> {
        self.rows.lock().unwrap().get(session_id).cloned()
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.assert_no_database_held();
        self.agents.lock().unwrap().get(session_id).cloned()
    }

    fn project_id(&self, session_id: &str) -> Option<String> {
        *self.project_questions.lock().unwrap() += 1;
        Some(self.get(session_id)?.project_id)
    }

    fn task_id(&self, session_id: &str) -> Option<String> {
        self.tasks.lock().unwrap().get(session_id).cloned()
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.get(session_id)?.design_agent_for.flatten()
    }

    async fn raw_scrollback(
        &self,
        _session_id: &str,
        tail_characters: Option<usize>,
    ) -> Result<String, PartError> {
        self.scrollback_reads.lock().unwrap().push(tail_characters);
        let text = self.scrollback.lock().unwrap().clone();
        text.ok_or_else(|| Caught::named("Error", "output gone").into())
    }
}

#[async_trait]
impl DesignerSessions for FakeSessions {
    fn list(&self) -> Vec<Session> {
        self.log("list".to_owned());
        self.rows.lock().unwrap().values().cloned().collect()
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.activities.lock().unwrap().get(session_id).copied()
    }

    fn pending_draft(&self, _session_id: &str) -> Option<String> {
        self.draft.lock().unwrap().clone()
    }

    fn has_background_shells(&self, _session_id: &str) -> bool {
        self.runs_in_background.load(Ordering::Relaxed)
    }

    fn is_task_open(&self, session_id: &str) -> bool {
        let on_is_open = self.on_is_open.lock().unwrap().clone();
        if let Some(on_is_open) = on_is_open {
            on_is_open(session_id);
        }
        self.is_open.load(Ordering::Relaxed)
    }

    fn cli_target(&self, _session_id: &str) -> Option<StoredCliTarget> {
        self.cli_target.lock().unwrap().clone()
    }

    async fn has_agent_left(&self, session_id: &str) -> bool {
        self.log(format!("agent_left {session_id}"));
        self.agent_left.next(self, session_id, false).await
    }

    fn is_launch_line_pending(&self, _session_id: &str) -> bool {
        self.is_line_pending.load(Ordering::Relaxed)
    }

    async fn await_late_launch_line(&self, session_id: &str) -> bool {
        self.log(format!("late_line {session_id}"));
        self.late_line.next(self, session_id, true).await
    }

    async fn await_agent_ready(&self, session_id: &str, ceiling: Duration) -> bool {
        self.log(format!("agent_ready {session_id} {}", ceiling.as_millis()));
        self.agent_ready.next(self, session_id, true).await
    }

    async fn await_input_ready(&self, session_id: &str, wait: Duration) -> bool {
        self.log(format!("input_ready {session_id} {}", wait.as_millis()));
        self.input_ready.next(self, session_id, true).await
    }

    async fn await_startup_drawn(&self, session_id: &str) {
        self.log(format!("startup_drawn {session_id}"));
        self.startup_drawn.next(self, session_id, ()).await;
    }

    fn set_start_stalled(&self, session_id: &str, is_stalled: bool) {
        self.log(format!("stalled {session_id} {is_stalled}"));
        self.change(session_id, |session| {
            session.start_stalled = Some(is_stalled)
        });
    }

    fn mark_idle_authoritative(&self, session_id: &str) {
        self.log(format!("idle_authoritative {session_id}"));
    }

    fn note_exited_at_start(&self, session_id: &str, is_unwatched: bool) {
        let is_held = self.get(session_id).is_some();
        self.log(format!(
            "exited_at_start {session_id} {is_unwatched} {is_held}"
        ));
    }

    fn note_stalled_at_start(&self, session_id: &str, is_unwatched: bool) {
        self.log(format!("stalled_at_start {session_id} {is_unwatched}"));
    }

    async fn shell(&self) -> String {
        "bash".to_owned()
    }

    async fn spawn(&self, input: SpawnSessionInput) -> Result<Session, PartError> {
        if let Some(error) = *self.spawn_error.lock().unwrap() {
            return Err(Caught::named("Error", error).into());
        }
        let id = input.id.clone().unwrap();
        let mut row = session(&id, &input.project_id);
        row.task_id = input.task_id.clone();
        row.status = self
            .spawn_status
            .lock()
            .unwrap()
            .unwrap_or(SessionStatus::Running);
        row.cwd = input.cwd.clone();
        row.design_agent_for = input.design_agent_for.clone();
        row.agent_session_id = input.agent_session_id.clone().flatten();
        row.account_id = input.account_id.clone().flatten();
        row.has_user_input = input.has_user_input;
        row.design_agent_last_turn_ms = input.design_agent_last_turn_ms.flatten();
        let name = input.agent_name.clone().unwrap();
        self.agents.lock().unwrap().insert(id.clone(), name);
        self.rows.lock().unwrap().insert(id, row.clone());
        self.spawned.lock().unwrap().push(input);
        Ok(row)
    }

    fn kill(&self, session_id: &str) {
        self.log(format!("kill {session_id}"));
        let on_kill = self.on_kill.lock().unwrap().clone();
        if let Some(on_kill) = on_kill {
            on_kill(session_id);
        }
    }

    fn await_exit(&self, session_id: &str) -> BoxFuture<'static, ()> {
        self.log(format!("await_exit {session_id}"));
        self.exits.next(self, session_id, ())
    }

    fn remove(&self, session_id: &str) {
        self.log(format!("remove {session_id}"));
        self.rows.lock().unwrap().shift_remove(session_id);
    }

    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.assert_no_database_held();
        self.usage.lock().unwrap().get(session_id).cloned()
    }

    fn tool_call_count(&self, _session_id: &str) -> Number {
        self.assert_no_database_held();
        (*self.tool_calls.lock().unwrap()).into()
    }

    fn compaction_count(&self, _session_id: &str) -> Number {
        self.assert_no_database_held();
        1.into()
    }
}

/// What the windows and the followers of the board were told.
#[derive(Default)]
pub struct FakeAnnouncements(Mutex<Vec<Value>>);

impl FakeAnnouncements {
    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Announcements for FakeAnnouncements {
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]) {
        let mut sent = vec![json!(channel)];
        sent.extend_from_slice(arguments);
        self.0.lock().unwrap().push(sent.into());
    }

    fn broadcast(&self, channel: &str, arguments: &[Value]) {
        self.send_to_renderer(channel, arguments);
    }

    fn board_changed(&self, event: BoardChanged) {
        let BoardChanged {
            project_id,
            change,
            ids,
        } = event;
        let event = json!({ "projectId": project_id, "change": change, "ids": ids });
        self.0.lock().unwrap().push(event);
    }
}

#[derive(Default)]
pub struct FakeProjects {
    pub any: bool,
    pub current: Option<String>,
    /// The folder of every project whose id starts as [`PROJECT`]'s does. With none there is no project.
    pub path: Option<String>,
    pub remote: Option<ProjectRemote>,
    /// The projects cannot be read.
    pub is_broken: AtomicBool,
    /// How often a project is still answered for, before it is gone.
    pub answers_left: Mutex<Option<u32>>,
}

impl Projects for FakeProjects {
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError> {
        if self.is_broken.load(Ordering::Relaxed) {
            return Err(Caught::named("Error", "the list of projects is gone").into());
        }
        if let Some(left) = self.answers_left.lock().unwrap().as_mut() {
            match left.checked_sub(1) {
                Some(rest) => *left = rest,
                None => return Ok(None),
            }
        }
        let path = self
            .path
            .as_ref()
            .filter(|_| project_id.starts_with("project-"));
        Ok(path.map(|path| Project {
            id: project_id.to_owned(),
            name: "App".to_owned(),
            path: path.clone(),
            github_url: None,
            default_agent: "claude".to_owned(),
            default_model: None,
            default_effort: None,
            group_id: None,
            position: 0.into(),
            remote: Some(self.remote.clone()),
            last_opened: String::new(),
            created_at: String::new(),
        }))
    }

    fn has_any(&self) -> Result<bool, PartError> {
        Ok(self.any)
    }

    fn current(&self) -> Option<String> {
        self.current.clone()
    }
}

/// The settings, each save, and the projects whose settings were asked for.
pub struct FakeSettings {
    pub config: Mutex<AppConfig>,
    pub saved: Mutex<Vec<Value>>,
    pub asked: Mutex<Vec<Option<String>>>,
    pub persists: AtomicBool,
}

impl FakeSettings {
    pub fn new(artifacts: Option<ArtifactsConfig>) -> Arc<Self> {
        Arc::new(Self {
            config: Mutex::new(AppConfig {
                artifacts,
                ..AppConfig::default()
            }),
            saved: Mutex::default(),
            asked: Mutex::default(),
            persists: AtomicBool::new(true),
        })
    }
}

impl Settings for FakeSettings {
    fn load(&self) -> AppConfig {
        self.config.lock().unwrap().clone()
    }

    fn effective(&self, project_path: Option<&str>) -> AppConfig {
        self.asked
            .lock()
            .unwrap()
            .push(project_path.map(str::to_owned));
        self.load()
    }

    fn save_artifacts(&self, artifacts: ArtifactsConfig) -> bool {
        self.saved
            .lock()
            .unwrap()
            .push(json!({ "artifacts": artifacts }));
        self.persists.load(Ordering::Relaxed)
    }
}

/// Does something as an agent is looked for, and says whether it is there.
pub type Detect = Box<dyn Fn() -> Result<bool, PartError> + Send + Sync>;

pub struct FakeAgent {
    pub session_type: &'static str,
    pub reads_transcripts: bool,
    pub publishes: bool,
    pub remote_cli_name: Option<&'static str>,
    pub detect: Detect,
    pub looked_for: Mutex<Vec<Option<String>>>,
}

impl Default for FakeAgent {
    fn default() -> Self {
        Self {
            session_type: "agent",
            reads_transcripts: false,
            publishes: false,
            remote_cli_name: None,
            detect: Box::new(|| Ok(true)),
            looked_for: Mutex::default(),
        }
    }
}

#[async_trait]
impl ArtifactAgent for FakeAgent {
    fn session_type(&self) -> String {
        self.session_type.to_owned()
    }

    fn reads_transcripts(&self) -> bool {
        self.reads_transcripts
    }

    fn publishes_artifacts(&self) -> bool {
        self.publishes
    }

    fn remote_cli_name(&self) -> Option<String> {
        self.remote_cli_name.map(str::to_owned)
    }

    async fn is_installed(&self, override_path: Option<&str>) -> Result<bool, PartError> {
        self.looked_for
            .lock()
            .unwrap()
            .push(override_path.map(str::to_owned));
        (self.detect)()
    }
}

#[derive(Default)]
pub struct FakeAgents(Mutex<Vec<(String, Arc<FakeAgent>)>>);

impl FakeAgents {
    pub fn add(&self, name: &str, agent: FakeAgent) -> Arc<FakeAgent> {
        let agent = Arc::new(agent);
        let mut agents = self.0.lock().unwrap();
        agents.retain(|(known, _)| known != name);
        agents.push((name.to_owned(), Arc::clone(&agent)));
        agent
    }
}

impl Agents for FakeAgents {
    fn get(&self, name: &str) -> Option<Arc<dyn ArtifactAgent>> {
        let agents = self.0.lock().unwrap();
        let (_, agent) = agents.iter().find(|(known, _)| known == name)?;
        Some(agent.clone())
    }

    fn names(&self) -> Vec<String> {
        let agents = self.0.lock().unwrap();
        agents.iter().map(|(name, _)| name.clone()).collect()
    }
}

/// What was reported.
#[derive(Default)]
pub struct Reports {
    pub errors: Mutex<Vec<(Caught, ReportDetails)>>,
    pub messages: Mutex<Vec<Value>>,
    pub is_quitting: AtomicBool,
    pub is_silent: AtomicBool,
}

impl Reports {
    /// The stage of each error, in order.
    pub fn stages(&self) -> Vec<String> {
        let errors = self.errors.lock().unwrap();
        errors
            .iter()
            .map(|(_, details)| details.tags["stage"].clone())
            .collect()
    }

    pub fn take_messages(&self) -> Vec<Value> {
        std::mem::take(&mut self.messages.lock().unwrap())
    }
}

impl ErrorReports for Reports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.errors.lock().unwrap().push((error.clone(), details));
        true
    }

    fn is_shutting_down(&self) -> bool {
        self.is_quitting.load(Ordering::Relaxed)
    }
}

impl MessageReports for Reports {
    fn is_active(&self) -> bool {
        !self.is_silent.load(Ordering::Relaxed)
    }

    fn report_message(&self, message: &str, tags: Tags, fingerprint: Vec<String>) -> bool {
        let is_sent = self.is_active();
        if is_sent {
            let mut messages = self.messages.lock().unwrap();
            messages.push(json!([message, tags, fingerprint]));
        }
        is_sent
    }
}
