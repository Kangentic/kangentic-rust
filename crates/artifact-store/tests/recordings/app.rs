//! The parts of the app that artifacts are sent and published through, as fakes a test fills in.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::board_prompts::PasteFailure;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_artifact_store::error::{ArtifactError, Result};
use kangentic_artifact_store::outside::{AgentPaste, AgentTerminals, ViewWindows};
use kangentic_artifact_store::service::LocalArtifacts;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_diagnostics::artifacts::ArtifactError as DesignError;
use kangentic_diagnostics::artifacts::domain_report::MessageReports;
use kangentic_diagnostics::artifacts::outside::{ProjectDatabases, Sessions};
use kangentic_remote_hosts::host_transfer::ProjectHosts;
use kangentic_shared_types::Session;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::local::local_disk;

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
            let columns = SwimlaneRepository::new(connection, &SystemStamps).list().unwrap();
            let column = columns.into_iter().find(|column| column.role.is_none()).unwrap();
            let input = json!({ "title": title, "description": "", "swimlane_id": column.id });
            let tasks = TaskRepository::new(connection, &SystemStamps);
            tasks.create(serde_json::from_value(input).unwrap()).unwrap().id
        })
    }
}

impl ProjectDatabases for FakeDatabases {
    fn with_existing(&self, project_id: &str, work: &mut dyn FnMut(&Connection)) -> Result<(), DesignError> {
        self.with_project(project_id, work)
    }

    fn with_project(&self, _project_id: &str, work: &mut dyn FnMut(&Connection)) -> Result<(), DesignError> {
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

    async fn raw_scrollback(&self, _session_id: &str, _tail: Option<usize>) -> Result<String, DesignError> {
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
    pub failure: Option<PasteFailure<ArtifactError>>,
}

/// Terminals that take every paste, except for the ends a test lines up.
#[derive(Default)]
pub struct FakeTerminals {
    pub pastes: Mutex<Vec<Pasted>>,
    pub ends: Mutex<VecDeque<PasteEnd>>,
}

#[async_trait]
impl AgentTerminals for FakeTerminals {
    async fn paste(&self, paste: AgentPaste) -> Result<(), PasteFailure<ArtifactError>> {
        self.pastes.lock().unwrap().push(Pasted {
            session_id: paste.session_id,
            text: paste.text,
            source: paste.source,
            is_from_person: paste.is_from_person,
        });
        tokio::task::yield_now().await;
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
        self.errors.lock().unwrap().push(details.tags["stage"].clone());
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
