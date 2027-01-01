//! The parts of the app that artifacts are sent and published through, as fakes a test fills in.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::board_prompts::{PasteFailure, TaskSendTarget};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_app_traits::{PartError as DesignError, PartError, ProjectDatabases, Sessions};
use kangentic_artifacts::artifacts::domain_report::MessageReports;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::outside::{AgentPaste, AgentTerminals, TaskAgents, ViewWindows};
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_types::{BoardPromptSendResultOutcome, Session};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::local::local_disk;

/// One database for every project.
pub struct FakeDatabases(Mutex<Connection>);

impl FakeDatabases {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(project_in_memory(&SystemStamps).unwrap())))
    }

    pub fn connection<T>(&self, work: impl FnOnce(&Connection) -> T) -> T {
        work(&self.0.lock().unwrap())
    }

    /// Makes a task, and says its id.
    pub fn add_task(&self, title: &str) -> String {
        self.connection(|connection| {
            let columns = SwimlaneRepository::new(connection, &SystemStamps)
                .list_home()
                .unwrap();
            let column = columns
                .into_iter()
                .find(|column| column.role.is_none())
                .unwrap();
            let input = json!({ "title": title, "description": "", "swimlane_id": column.id });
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
    ) -> Result<(), DesignError> {
        self.with_project(project_id, work)
    }

    fn with_project(
        &self,
        _project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), DesignError> {
        self.connection(work);
        Ok(())
    }
}

/// The sessions, by id, with the agent each runs.
#[derive(Default)]
pub struct FakeSessions(pub Mutex<HashMap<String, (Session, String)>>);

impl FakeSessions {
    pub fn add(&self, id: &str, task_id: &str, agent: &str, change: impl FnOnce(&mut Session)) {
        let mut session: Session = serde_json::from_value(json!({
            "id": id, "taskId": task_id, "projectId": "project-1", "pid": null, "status": "running",
            "shell": "", "cwd": "/repos/app", "startedAt": "2026-11-24T23:30:05.007Z", "exitCode": null,
            "resuming": false, "agentSessionId": null,
        }))
        .unwrap();
        change(&mut session);
        let row = (session, agent.to_owned());
        self.0.lock().unwrap().insert(id.to_owned(), row);
    }
}

#[async_trait]
impl Sessions for FakeSessions {
    fn get(&self, session_id: &str) -> Option<Session> {
        Some(self.0.lock().unwrap().get(session_id)?.0.clone())
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        Some(self.0.lock().unwrap().get(session_id)?.1.clone())
    }

    fn project_id(&self, session_id: &str) -> Option<String> {
        Some(self.get(session_id)?.project_id)
    }

    fn task_id(&self, session_id: &str) -> Option<String> {
        Some(self.get(session_id)?.task_id)
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.get(session_id)?.design_agent_for.flatten()
    }

    async fn raw_scrollback(
        &self,
        _session_id: &str,
        _tail: Option<usize>,
    ) -> Result<String, DesignError> {
        Ok(String::new())
    }
}

/// A paste as a test looks at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pasted {
    pub session_id: String,
    pub text: String,
    pub source: &'static str,
    pub is_from_person: bool,
}

/// How a paste comes out: whether its Enter went in, and the failure after that.
pub struct PasteEnd {
    pub is_entered: bool,
    pub failure: Option<PasteFailure<PartError>>,
}

/// What runs while a paste is on its way.
type AtPaste = Box<dyn Fn(&Pasted) + Send + Sync>;

/// Terminals that take every paste, except for the ends a test lines up.
#[derive(Default)]
pub struct FakeTerminals {
    pub at_paste: Mutex<Option<AtPaste>>,
    /// Each paste waits for the next of these, while there is one.
    pub holds: Mutex<VecDeque<oneshot::Receiver<()>>>,
    pub pastes: Mutex<Vec<Pasted>>,
    pub ends: Mutex<VecDeque<PasteEnd>>,
}

#[async_trait]
impl AgentTerminals for FakeTerminals {
    async fn paste(&self, paste: AgentPaste) -> Result<(), PasteFailure<PartError>> {
        let pasted = Pasted {
            session_id: paste.session_id,
            text: paste.text,
            source: paste.source,
            is_from_person: paste.is_from_person,
        };
        if let Some(at_paste) = &*self.at_paste.lock().unwrap() {
            at_paste(&pasted);
        }
        self.pastes.lock().unwrap().push(pasted);
        let hold = self.holds.lock().unwrap().pop_front();
        match hold {
            Some(hold) => hold.await.unwrap(),
            None => tokio::task::yield_now().await,
        }
        let end = self.ends.lock().unwrap().pop_front();
        let end = end.unwrap_or(PasteEnd {
            is_entered: true,
            failure: None,
        });
        if let Some(entered) = paste.on_entered.filter(|_| end.is_entered) {
            entered();
        }
        end.failure.map_or(Ok(()), Err)
    }
}

/// The agent of a task, as its terminal says it is.
#[derive(Debug, Clone, Default)]
pub struct AgentState {
    /// The live session of every task.
    pub live: Option<&'static str>,
    pub is_writable: bool,
    pub is_starting: bool,
    pub has_left: bool,
    /// Its shell may still run the line that starts it.
    pub is_line_pending: bool,
    /// It runs that line as somebody looks whether the agent left.
    pub runs_line_in_look: bool,
    /// Its terminal stays open when it is retired.
    pub stays_writable: bool,
    pub reports_compaction: bool,
    pub runs_calls_in_order: bool,
    pub takes_paste_at_tool_result: bool,
    pub retired: Vec<String>,
}

/// The agents, which are all in one state.
#[derive(Default)]
pub struct FakeAgents(Mutex<AgentState>);

impl FakeAgents {
    pub fn set(&self, change: impl FnOnce(&mut AgentState)) {
        change(&mut self.0.lock().unwrap());
    }

    pub fn state(&self) -> AgentState {
        self.0.lock().unwrap().clone()
    }
}

#[async_trait]
impl TaskAgents for FakeAgents {
    fn live_session(&self, _task_id: &str) -> Option<String> {
        self.state().live.map(str::to_owned)
    }

    fn is_writable(&self, _session_id: &str) -> bool {
        self.state().is_writable
    }

    async fn has_agent_left(&self, _session_id: &str) -> bool {
        self.set(|state| state.is_line_pending &= !state.runs_line_in_look);
        self.state().has_left
    }

    fn is_launch_line_pending(&self, _session_id: &str) -> bool {
        self.state().is_line_pending
    }

    fn retire(&self, session_id: &str) {
        self.set(|state| {
            state.retired.push(session_id.to_owned());
            state.live = None;
            state.is_writable = state.stays_writable;
        });
    }

    fn send_target(&self, task_id: &str) -> TaskSendTarget {
        let state = self.state();
        let session_id = self.live_session(task_id);
        match session_id {
            Some(session_id) if state.is_writable && !state.is_starting => {
                TaskSendTarget::Paste { session_id }
            }
            session_id => TaskSendTarget::Hold {
                session_id,
                outcome: if state.is_writable {
                    BoardPromptSendResultOutcome::Sent
                } else {
                    BoardPromptSendResultOutcome::Held
                },
            },
        }
    }

    fn command_folder(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn takes_paste_at_tool_result(&self, _session_id: &str) -> bool {
        self.state().takes_paste_at_tool_result
    }

    fn reports_compaction(&self, _session_id: &str) -> bool {
        self.state().reports_compaction
    }

    fn runs_calls_in_order(&self, _session_id: &str) -> bool {
        self.state().runs_calls_in_order
    }
}

/// The windows a person can see, and what all of them were told.
#[derive(Default)]
pub struct FakeWindows {
    pub on_screen: Vec<u32>,
    pub told: Mutex<Vec<(String, Value)>>,
}

impl ViewWindows for FakeWindows {
    fn broadcast(&self, channel: &str, event: Value) {
        self.told.lock().unwrap().push((channel.to_owned(), event));
    }

    fn is_on_screen(&self, window_id: u32) -> bool {
        self.on_screen.contains(&window_id)
    }
}

/// Each error by its stage, and each message.
#[derive(Default)]
pub struct FakeReports {
    pub errors: Mutex<Vec<String>>,
    pub messages: Mutex<Vec<(String, Tags, Vec<String>)>>,
    /// Whether each message goes out. It does when nothing is lined up.
    pub sends: Mutex<VecDeque<bool>>,
}

impl ErrorReports for FakeReports {
    fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
        self.errors
            .lock()
            .unwrap()
            .push(details.tags["stage"].clone());
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl MessageReports for FakeReports {
    fn is_active(&self) -> bool {
        true
    }

    fn report_message(&self, message: &str, tags: Tags, fingerprint: Vec<String>) -> bool {
        let report = (message.to_owned(), tags, fingerprint);
        self.messages.lock().unwrap().push(report);
        self.sends.lock().unwrap().pop_front().unwrap_or(true)
    }
}

/// The artifacts of projects that are all on this computer.
pub fn local_artifacts(reports: Arc<FakeReports>) -> LocalArtifacts {
    let hosts = ProjectHosts {
        platform: Platform::current(),
        remote_of_project: Arc::new(|_| Ok(None)),
        access: Arc::new(|_| None),
    };
    LocalArtifacts::new(hosts, local_disk(), reports)
}
