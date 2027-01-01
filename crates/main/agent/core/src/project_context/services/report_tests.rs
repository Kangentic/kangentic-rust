//! A report a tool asks for, read by the app's own reports from a database in memory and an index made of answers.

use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_config::outside::Later;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{FailureLog, LocalAttachmentFiles, SoftAccess};
use kangentic_ipc_task_lifecycle::app::{FixedTags, OpenProject, Reports};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_shared_types::{AppConfig, Project, ResolvedExecutionTarget};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use kangentic_workflows::app::{Database, Databases, Projects};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::task::LocalSet;

use super::*;

/// The questions the index got.
#[derive(Default)]
struct Index(Mutex<Vec<(&'static str, Value)>>);

impl RetrievalCalls for Index {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        _: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        self.0.lock().unwrap().push((method, params));
        let answer = match method {
            "task.knowledge" => json!({}),
            _ => Value::Null,
        };
        Box::pin(std::future::ready(Ok(answer)))
    }

    fn notify_running(&self, method: &'static str, _: Value) {
        panic!("{method} wants an answer")
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

/// The project `p1`, which is not the open one.
struct App(Rc<Connection>);

impl Databases for App {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        assert_eq!(project_id, "p1");
        Ok(Database::new(Rc::clone(&self.0), || {
            Err(WorkflowError::DatabaseClosed)
        }))
    }

    fn existing(&self, _: &str) -> Result<Option<Database>, WorkflowError> {
        unreachable!()
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        Databases::get(self, project_id).ok()
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

impl Projects for App {
    fn list(&self) -> Result<Vec<Project>, WorkflowError> {
        unreachable!()
    }

    fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        unreachable!()
    }

    fn get(&self, _: &str) -> Result<Option<Project>, WorkflowError> {
        unreachable!()
    }

    fn is_hidden(&self, _: &str) -> Result<bool, WorkflowError> {
        unreachable!()
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        unreachable!()
    }

    fn context_path(&self, _: &str) -> Result<Option<String>, WorkflowError> {
        unreachable!()
    }
}

impl OpenProject for App {
    fn id(&self) -> Option<String> {
        None
    }

    fn path(&self) -> Option<String> {
        None
    }

    fn close(&self) {
        unreachable!()
    }
}

impl Settings for App {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        unreachable!()
    }

    fn global(&self) -> Rc<AppConfig> {
        let mut config = AppConfig::default();
        let graph = config.knowledge_graph.get_or_insert_with(Default::default);
        graph.indexing_enabled = Some(true);
        Rc::new(config)
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

impl FailureLog for App {
    fn report(&self, error: &(dyn Error + 'static), _: &'static str) {
        panic!("{error}")
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        panic!("{error}")
    }
}

impl Reports for App {
    fn report(
        &self,
        _: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{error}")
    }
}

impl RemoteExecutionAgents for App {
    fn names(&self) -> Vec<String> {
        unreachable!()
    }

    fn known_targets(&self, _: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        unreachable!()
    }

    fn adopt_targets(&self, _: &str, _: Vec<(String, ResolvedExecutionTarget)>) {
        unreachable!()
    }
}

impl Background for App {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(work);
    }
}

#[tokio::test]
async fn a_report_is_read_as_the_command_asks() {
    let database = Rc::new(project_in_memory(&SystemStamps).unwrap());
    let app = Rc::new(App(Rc::clone(&database)));
    let index = Arc::new(Index::default());
    let reports = AppTaskReports {
        repos: ProjectRepos {
            open: app.clone(),
            projects: app.clone(),
            databases: app.clone(),
            stamps: Rc::new(SystemStamps),
            failure_log: app.clone(),
            attachment_files: Rc::new(LocalAttachmentFiles),
        },
        settings: app.clone(),
        retrieval: index.clone(),
        remote_agents: app.clone(),
        reports: app.clone(),
        timers: Rc::new(Timers::new(Rc::new(SystemClock::default()))),
        background: app,
    };
    let options = TaskReportOptions {
        commit_limit: Some(100),
        without_ledger: true,
        without_index: false,
    };

    let tasks = LocalSet::new();
    let read = tasks.run_until(read_report(&reports, "p1", "t1", options));
    read.await.unwrap();

    let asked = index.0.lock().unwrap().clone();
    let methods: Vec<&str> = asked.iter().map(|(method, _)| *method).collect();
    assert_eq!(methods, ["task.knowledge", "summary.forTask"]);
    let knowledge = &asked[0].1;
    assert_eq!(knowledge["projectId"], "p1");
    assert_eq!(knowledge["taskIds"], json!(["t1"]));
    assert_eq!(knowledge["limits"]["commits"].as_f64(), Some(100.0));

    database
        .execute("DROP TABLE session_activity_intervals", [])
        .unwrap();
    let read = tasks.run_until(read_report(&reports, "p1", "t1", options));
    let refused = read.await.unwrap_err().to_string();
    assert!(refused.contains("session_activity_intervals"), "{refused}");
}
