//! The parts of the app the artifacts ask, as fakes a test fills in.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_diagnostics::artifacts::ArtifactError;
use kangentic_diagnostics::artifacts::domain_report::MessageReports;
use kangentic_diagnostics::artifacts::outside::{
    Agents, Announcements, ArtifactAgent, DesignerSessions, ProjectDatabases, Projects, Sessions, Settings,
};
use kangentic_shared_types::{
    AppConfig, ArtifactsConfig, Number, Project, Session, SessionStatus, SessionUsage,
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

/// One project's database, and projects that have none or whose database does not open.
pub struct FakeDatabases {
    connection: Mutex<Connection>,
    broken: Mutex<HashMap<String, ArtifactError>>,
}

impl FakeDatabases {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            connection: Mutex::new(project_in_memory(&SystemStamps).unwrap()),
            broken: Mutex::default(),
        })
    }

    pub fn break_project(&self, project_id: &str, error: ArtifactError) {
        self.broken.lock().unwrap().insert(project_id.to_owned(), error);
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
            let columns = SwimlaneRepository::new(connection, &SystemStamps).list().unwrap();
            let column = columns.into_iter().find(|column| column.role.is_none()).unwrap();
            let input = json!({ "title": "Task", "description": "", "swimlane_id": column.id });
            let tasks = TaskRepository::new(connection, &SystemStamps);
            tasks.create(serde_json::from_value(input).unwrap()).unwrap().id
        })
    }
}

impl ProjectDatabases for FakeDatabases {
    fn with_existing(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ArtifactError> {
        if let Some(error) = self.broken.lock().unwrap().get(project_id) {
            return Err(error.clone());
        }
        if project_id == PROJECT {
            work(&self.connection.lock().unwrap());
        }
        Ok(())
    }

    fn with_project(&self, project_id: &str, work: &mut dyn FnMut(&Connection)) -> Result<(), ArtifactError> {
        self.with_existing(project_id, work)
    }
}

/// The sessions, what each answers, and what was asked.
#[derive(Default)]
pub struct FakeSessions {
    pub rows: Mutex<HashMap<String, Session>>,
    pub tasks: Mutex<HashMap<String, String>>,
    pub agents: Mutex<HashMap<String, String>>,
    /// `None` cannot be read.
    pub scrollback: Mutex<Option<String>>,
    pub scrollback_reads: Mutex<Vec<Option<usize>>>,
    pub project_questions: Mutex<u32>,
    pub usage: Mutex<HashMap<String, SessionUsage>>,
    pub tool_calls: Mutex<u32>,
}

impl FakeSessions {
    pub fn add(&self, id: &str, change: impl FnOnce(&mut Session)) {
        let mut row = session(id, PROJECT);
        change(&mut row);
        self.rows.lock().unwrap().insert(id.to_owned(), row);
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
    ) -> Result<String, ArtifactError> {
        self.scrollback_reads.lock().unwrap().push(tail_characters);
        let text = self.scrollback.lock().unwrap().clone();
        text.ok_or_else(|| Caught::named("Error", "output gone").into())
    }
}

impl DesignerSessions for FakeSessions {
    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.usage.lock().unwrap().get(session_id).cloned()
    }

    fn tool_call_count(&self, _session_id: &str) -> Number {
        (*self.tool_calls.lock().unwrap()).into()
    }

    fn compaction_count(&self, _session_id: &str) -> Number {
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

    fn broadcast(&self, channel: &str) {
        self.send_to_renderer(channel, &[]);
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
}

impl Projects for FakeProjects {
    fn get(&self, _project_id: &str) -> Result<Option<Project>, ArtifactError> {
        Ok(None)
    }

    fn has_any(&self) -> Result<bool, ArtifactError> {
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
        self.asked.lock().unwrap().push(project_path.map(str::to_owned));
        self.load()
    }

    fn save_artifacts(&self, artifacts: ArtifactsConfig) -> bool {
        self.saved.lock().unwrap().push(json!({ "artifacts": artifacts }));
        self.persists.load(Ordering::Relaxed)
    }
}

/// Does something as an agent is looked for, and says whether it is there.
pub type Detect = Box<dyn Fn() -> Result<bool, ArtifactError> + Send + Sync>;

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

    async fn is_installed(&self, override_path: Option<&str>) -> Result<bool, ArtifactError> {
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
