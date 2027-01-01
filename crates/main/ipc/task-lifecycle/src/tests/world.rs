//! The app around the port, made of answers that each recording gives. Whatever is asked of it is written down under
//! a name, and `fixtures/record/world.ts` has the same for the original.

use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_database::{project_in_memory, project_in_memory_of_0_74_0};
use kangentic_db_repositories::{AttachmentFiles, FailureLog, RepositoryError, SoftAccess};
use kangentic_shared_types::{
    AutoCommandResultNotice, ConversationExpiredNotice, LeftoverProcessReport, Project, Session,
    SpawnWarningKind, StoredCliTarget,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases, Projects};
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::bench::{Bench, hold};
use crate::app::{
    AppState, Failure, FixedTags, MainWindow, OpenProject, Reports, SessionPathContext, Sessions,
};
use crate::cleanup::task_cleanup::outside::ReapRequest;
use crate::projects::project_repos::ProjectRepos;

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Open {
    id: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize)]
struct ProjectOf {
    id: String,
    name: Option<String>,
    path: String,
    /// The other columns that are not as in `project`.
    #[serde(flatten)]
    more: Map<String, Value>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct World {
    open: Open,
    projects: Vec<ProjectOf>,
    window_gone: bool,
    sql: IndexMap<String, Vec<String>>,
    /// The recording is of a version that made a home board, which took an id of its own.
    has_boards: bool,
    answers: Map<String, Value>,
}

pub(super) struct FakeApp {
    pub(super) bench: Rc<Bench>,
    open: RefCell<Open>,
    projects: Vec<ProjectOf>,
    window_gone: bool,
    databases: IndexMap<String, Rc<Connection>>,
    /// The projects that were removed.
    closed: RefCell<Vec<String>>,
    answers: RefCell<Map<String, Value>>,
    /// What the last look for leftovers was asked with.
    pub(super) reaped: RefCell<Option<ReapRequest>>,
}

pub(super) fn project(id: &str, path: &str) -> Project {
    let project = json!({
        "id": id, "name": "Project", "path": path, "github_url": null, "default_agent": "claude", "default_model": null,
        "default_effort": null, "group_id": null, "position": 0, "last_opened": "t", "created_at": "t",
    });
    serde_json::from_value(project).unwrap()
}

/// The answer that counts now.
fn find(answer: &mut Value, first: &Value) -> Value {
    if let Some(Value::Object(by)) = answer.get_mut("$by") {
        let key = first.as_str().unwrap_or("null");
        return by
            .get_mut(key)
            .map_or(Value::Null, |answer| find(answer, first));
    }
    if let Some(Value::Array(each)) = answer.get_mut("$each") {
        return if each.len() > 1 {
            find(&mut each.remove(0), first)
        } else {
            find(&mut each[0], first)
        };
    }
    answer.clone()
}

fn told(answer: Value) -> Result<Value, Failure> {
    match answer.get("$throws").and_then(Value::as_str) {
        Some(message) => Err(message.into()),
        None => Ok(answer),
    }
}

/// Says of a run of 1000 `x` or more how long it is, as `spawns.ts` does.
pub(super) fn short(value: Value) -> Value {
    match value {
        Value::String(text) if text.len() >= 1000 => {
            let runs = regex::Regex::new("x{1000,}").unwrap();
            let length = |run: &regex::Captures<'_>| format!("x*{}", run[0].len());
            json!(runs.replace_all(&text, length))
        }
        Value::Array(items) => items.into_iter().map(short).collect(),
        Value::Object(members) => {
            let members = members
                .into_iter()
                .map(|(key, member)| (key, short(member)));
            Value::Object(members.collect())
        }
        other => other,
    }
}

impl FakeApp {
    pub(super) fn new(bench: &Rc<Bench>, world: World) -> Rc<Self> {
        let mut databases = IndexMap::new();
        for (project, statements) in world.sql {
            let open = if world.has_boards {
                project_in_memory
            } else {
                project_in_memory_of_0_74_0
            };
            let database = open(&**bench).unwrap();
            for statement in statements {
                database.execute_batch(&statement).unwrap();
            }
            databases.insert(project, Rc::new(database));
        }
        let empty = Connection::open_in_memory().unwrap();
        databases.insert("nowhere".to_owned(), Rc::new(empty));
        Rc::new(Self {
            bench: bench.clone(),
            open: RefCell::new(world.open),
            projects: world.projects,
            window_gone: world.window_gone,
            databases,
            closed: RefCell::default(),
            answers: RefCell::new(world.answers),
            reaped: RefCell::default(),
        })
    }

    fn answer(&self, name: &str, first: &Value) -> Value {
        let mut answers = self.answers.borrow_mut();
        answers
            .get_mut(name)
            .map_or(Value::Null, |answer| find(answer, first))
    }

    fn note(&self, name: &str, values: Value) -> Value {
        let Value::Array(values) = values else {
            panic!("the values of {name} are no list");
        };
        let first = values.first().cloned().unwrap_or_default();
        let event = std::iter::once(json!(name)).chain(values);
        self.bench.log(short(event.collect()));
        first
    }

    /// Writes a question down, and answers it. `values` is a list.
    pub(super) fn ask(&self, name: &str, values: Value) -> Result<Value, Failure> {
        let first = self.note(name, values);
        told(self.answer(name, &first))
    }

    /// For what cannot fail.
    pub(super) fn tell<Answer: DeserializeOwned>(&self, name: &str, values: Value) -> Answer {
        serde_json::from_value(self.ask(name, values).unwrap()).unwrap()
    }

    /// Answers without writing it down.
    pub(super) fn quiet<Answer: DeserializeOwned>(
        &self,
        name: &str,
        first: &str,
    ) -> Option<Answer> {
        serde_json::from_value(self.answer(name, &json!(first))).unwrap()
    }

    /// The same for what can fail.
    pub(super) fn look(&self, name: &str, first: &str) -> Result<Value, Failure> {
        told(self.answer(name, &json!(first)))
    }

    /// From here on the app answers this.
    pub(super) fn now_answers(&self, name: &str, answer: Value) {
        self.answers.borrow_mut().insert(name.to_owned(), answer);
    }

    pub(super) fn later(
        &self,
        name: &str,
        values: Value,
    ) -> LocalBoxFuture<'static, Result<Value, Failure>> {
        let first = self.note(name, values);
        let answer = self.answer(name, &first);
        let wait = answer
            .get("$after")
            .and_then(Value::as_u64)
            .map(|milliseconds| {
                let (over, wait) = oneshot::channel();
                self.bench
                    .timers
                    .after(Duration::from_millis(milliseconds), move || {
                        let _ = over.send(());
                    });
                wait
            });
        Box::pin(async move {
            match wait {
                Some(wait) => {
                    wait.await?;
                    told(answer.get("$value").cloned().unwrap_or_default())
                }
                None => told(answer),
            }
        })
    }

    pub(super) fn repos(self: &Rc<Self>) -> ProjectRepos {
        ProjectRepos {
            open: self.clone(),
            projects: self.clone(),
            databases: self.clone(),
            stamps: self.bench.clone(),
            failure_log: self.clone(),
            attachment_files: self.clone(),
        }
    }

    /// The rows a query finds, by their columns' names.
    pub(super) fn rows(&self, project: &str, query: &str) -> Value {
        let database = &self.databases[project];
        let mut statement = database.prepare(query).unwrap();
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let rows = statement.query_map([], |row| {
            let value = |index: usize| -> rusqlite::Result<Value> {
                Ok(match row.get(index)? {
                    rusqlite::types::Value::Null => Value::Null,
                    rusqlite::types::Value::Integer(number) => json!(number),
                    rusqlite::types::Value::Real(number) => json!(number),
                    rusqlite::types::Value::Text(text) => json!(text),
                    rusqlite::types::Value::Blob(bytes) => json!(bytes),
                })
            };
            let members = columns.iter().enumerate();
            members
                .map(|(index, name)| Ok((name.clone(), value(index)?)))
                .collect::<rusqlite::Result<Map<_, _>>>()
        });
        rows.unwrap()
            .map(|row| Value::Object(row.unwrap()))
            .collect()
    }

    pub(super) fn execute(&self, project: &str, statement: &str) {
        self.databases[project].execute_batch(statement).unwrap();
    }

    /// Removes a project, which closes its database.
    pub(super) fn close(&self, project: &str) {
        self.closed.borrow_mut().push(project.to_owned());
    }

    fn is_closed(&self, project: &str) -> bool {
        self.closed.borrow().iter().any(|closed| closed == project)
    }
}

impl Reports for FakeApp {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) {
        let members = |tags: FixedTags<'_>| -> Map<String, Value> {
            let members = tags
                .iter()
                .map(|(name, value)| ((*name).to_owned(), json!(value)));
            members.collect()
        };
        let event = json!([
            "report",
            source,
            error.to_string(),
            members(tags),
            members(detail_tags)
        ]);
        self.bench.log(event);
    }
}

impl AppState for FakeApp {
    fn is_shutting_down(&self) -> bool {
        self.quiet("shutting-down", "").unwrap_or_default()
    }
}

impl OpenProject for FakeApp {
    fn id(&self) -> Option<String> {
        self.open.borrow().id.clone()
    }

    fn path(&self) -> Option<String> {
        self.open.borrow().path.clone()
    }

    fn close(&self) {
        self.open.take();
    }
}

impl MainWindow for FakeApp {
    fn is_destroyed(&self) -> bool {
        self.window_gone
    }

    fn page_id(&self) -> u32 {
        1
    }

    fn project_list_changed(&self) {
        self.tell("send", json!(["project:listChanged"]))
    }

    fn task_changed_in_other_window(&self, project_id: &str) -> Result<(), Failure> {
        self.ask("send", json!(["task:changedInOtherWindow", project_id]))?;
        Ok(())
    }

    fn leftover_processes(&self, report: &LeftoverProcessReport) -> Result<(), Failure> {
        if !self.window_gone {
            self.ask("send", json!(["leftoverProcesses:report", report]))?;
        }
        Ok(())
    }

    fn auto_command_result(&self, notice: &AutoCommandResultNotice) -> Result<(), Failure> {
        self.ask("send", json!(["task:autoCommandResult", notice]))
            .map(drop)
    }

    fn close_browser_panes(&self, project_id: &str, owner_keys: &[String]) -> Result<(), Failure> {
        let asked = json!(["browser:paneCloseRequest", project_id, owner_keys]);
        self.ask("broadcast", asked).map(drop)
    }

    fn spawn_blocked(&self, task_id: &str, title: &str, reason: &str, project_id: Option<&str>) {
        self.tell(
            "send",
            json!(["task:spawnBlocked", task_id, title, reason, project_id]),
        )
    }

    fn spawn_warning(
        &self,
        task_id: &str,
        message: &str,
        project_id: Option<&str>,
        kind: SpawnWarningKind,
    ) {
        self.tell(
            "send",
            json!(["task:spawnWarning", task_id, message, project_id, kind]),
        )
    }

    fn conversation_expired(&self, notice: &ConversationExpiredNotice) {
        self.tell("send", json!(["task:conversationExpired", notice]))
    }
}

impl Sessions for FakeApp {
    fn list(&self) -> Vec<Session> {
        self.quiet("sessions", "").unwrap_or_default()
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        let mut sessions = Sessions::list(self).into_iter();
        sessions.find(|session| session.id == session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.quiet("agent-name", session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.quiet("cli-target", session_id)
    }

    fn home_account_id(&self, session_id: &str) -> Option<String> {
        self.quiet("home-account", session_id)
    }

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        let context: Value = self.quiet("path-context", session_id)?;
        let text = |name: &str| context[name].as_str().unwrap().to_owned();
        Some(SessionPathContext {
            project_id: text("projectId"),
            command_folder: text("commandCwd"),
            shell: text("shell"),
            cli_target: None,
        })
    }

    fn reported_plan_mode(&self, session_id: &str) -> Option<bool> {
        self.quiet("plan-mode", session_id)
    }

    fn end_command_terminal(&self, session_id: &str) {
        self.tell("end-command-terminal", json!([session_id]))
    }

    fn end_shell_pane(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ended = self.later("end-shell-pane", json!([session_id]));
        Box::pin(async move { ended.await.map(drop) })
    }
}

impl Projects for FakeApp {
    fn list(&self) -> Result<Vec<Project>, WorkflowError> {
        let projects = self.projects.iter();
        let projects = projects.map(|known| {
            let mut project = project(&known.id, &known.path);
            project.name = known.name.clone().unwrap_or(project.name);
            let mut row = json!(project);
            row.as_object_mut().unwrap().extend(known.more.clone());
            serde_json::from_value(row).unwrap()
        });
        Ok(projects.collect())
    }

    fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        let paths: Vec<String> = self.quiet("hidden", "").unwrap_or_default();
        Ok(paths.iter().map(|path| project(path, path)).collect())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>, WorkflowError> {
        if project_id == "broken" {
            return Err(WorkflowError::App("The projects cannot be read".into()));
        }
        if project_id == "refused" {
            let refused = RepositoryError::Refused("The projects are closed".to_owned());
            return Err(WorkflowError::Repository(refused));
        }
        let mut projects = Projects::list(self)?.into_iter();
        Ok(projects.find(|project| project.id == project_id))
    }

    fn is_hidden(&self, _: &str) -> Result<bool, WorkflowError> {
        Ok(false)
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        Projects::list(self)
    }

    fn context_path(&self, project_id: &str) -> Result<Option<String>, WorkflowError> {
        Ok(Projects::get(self, project_id)?.map(|project| project.path))
    }
}

impl Databases for FakeApp {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        assert!(
            !self.is_closed(project_id),
            "the removed project {project_id} would get a new database"
        );
        self.open(project_id).ok_or(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        let database = self.databases.get(project_id);
        database.filter(|_| !self.is_closed(project_id)).map(hold)
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*Databases::get(self, project_id)?)
    }
}

impl FailureLog for FakeApp {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        panic!("{stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        panic!("{error}");
    }
}

/// No recording has a file of an attachment.
impl AttachmentFiles for FakeApp {
    fn create_folder(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }

    fn write(&self, _: &str, _: &[u8]) -> io::Result<()> {
        unreachable!()
    }

    fn read(&self, _: &str) -> io::Result<Vec<u8>> {
        unreachable!()
    }

    fn size(&self, _: &str) -> io::Result<u64> {
        unreachable!()
    }

    fn remove_file(&self, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn remove_folder(&self, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn windows_paths(&self) -> bool {
        false
    }
}
