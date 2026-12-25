//! The made-up app of `fixtures/record/app.ts`: what the script says is there, and a list of what was asked of it.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_app_services::app::{ColumnSlots, QueuedStart};
use kangentic_app_services::column_run_groups::RunGroups;
use kangentic_automations::app::FixedTags;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, ArchivedTasksPreview, BacklogTask, GitDiffFilesInput,
    GitDiffFilesResult, GitFileContentInput, GitFileContentResult, PRChecks, PrChecksSendResult, Project,
    ProjectGroup, QueueSnapshot, Session, SessionSummary, Swimlane, Task, Workflow, WorkflowSummary,
};
use kangentic_transitions::column_capacity::ColumnHolder;
use kangentic_transitions::spawn_progress::SpawnProgress;
use kangentic_workflow_core::WorkflowError;
use kangentic_workflow_core::app::Projects;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::app::{Asked, ChecksFailure, PhoneBoards, PhoneDiffs, PhonePullRequests, PhoneWorkflows};
use crate::phone_sessions::PhoneSessions;
use crate::report::{PhoneReports, caught_error};
use crate::testing::{Log, PlainFacts};

type Known<T> = Result<T, WorkflowError>;
/// Its number, the folder and who hears.
type Watch = (u64, String, Rc<dyn Fn()>);
type Given = Result<Value, ChecksFailure>;

pub(super) struct World {
    /// As the script wrote it.
    facts: RefCell<Value>,
    pub(super) log: Arc<Log>,
    pub(super) words: Rc<SpawnProgress>,
    /// What a later step answers.
    waiting: RefCell<VecDeque<oneshot::Sender<Given>>>,
    watched: RefCell<Vec<Watch>>,
    this: std::rc::Weak<Self>,
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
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

fn or_gone(value: Value) -> Asked<Value> {
    if value == "gone" {
        return Err(Caught::named("TypeError", "the database is gone").into());
    }
    Ok(value)
}

impl World {
    pub(super) fn new(facts: Value, log: Arc<Log>, words: Rc<SpawnProgress>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            facts: RefCell::new(facts),
            log,
            words,
            waiting: RefCell::default(),
            watched: RefCell::default(),
            this: this.clone(),
        })
    }

    /// The fact at a path of keys, `Null` when the script has none.
    fn fact(&self, path: &[&str]) -> Value {
        let facts = self.facts.borrow();
        let found = path.iter().try_fold(&*facts, |fact, key| fact.get(key));
        found.cloned().unwrap_or(Value::Null)
    }

    fn list<T: DeserializeOwned>(&self, path: &[&str]) -> Asked<Vec<T>> {
        let rows = or_gone(self.fact(path))?;
        Ok(if rows.is_null() { Vec::new() } else { read(&rows) })
    }

    pub(super) fn change(&self, changes: &Value) {
        let mut facts = self.facts.borrow_mut();
        for (key, value) in changes.as_object().unwrap() {
            facts[key] = value.clone();
        }
    }

    pub(super) fn answer(&self, given: Given) {
        let waiting = self.waiting.borrow_mut().pop_front();
        waiting.expect("somebody waits").send(given).ok();
    }

    fn later<T: DeserializeOwned>(&self) -> LocalBoxFuture<'static, Result<T, ChecksFailure>> {
        let (sender, answer) = oneshot::channel();
        self.waiting.borrow_mut().push_back(sender);
        async { answer.await.unwrap().map(|given| read(&given)) }.boxed_local()
    }

    pub(super) fn files_change(&self, folder: &str) {
        let watched = self.watched.borrow();
        let of_folder = watched.iter().filter(|(_, watched, _)| watched == folder);
        let listeners: Vec<_> = of_folder.map(|(_, _, listener)| Rc::clone(listener)).collect();
        drop(watched);
        for listener in listeners {
            listener();
        }
    }
}

impl Projects for World {
    fn list(&self) -> Known<Vec<Project>> {
        Ok(Self::list(self, &["projects"]).unwrap())
    }

    fn list_hidden(&self) -> Known<Vec<Project>> {
        Ok(Vec::new())
    }

    fn get(&self, project_id: &str) -> Known<Option<Project>> {
        let projects = Projects::list(self)?;
        Ok(projects.into_iter().find(|project| project.id == project_id))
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

    fn columns(&self, project_id: &str) -> Asked<Vec<Swimlane>> {
        self.list(&["columns", project_id])
    }

    fn tasks(&self, project_id: &str) -> Asked<Vec<Task>> {
        let mut tasks: Vec<Task> = self.list(&["tasks", project_id])?;
        tasks.retain(|task| task.archived_at.is_none());
        Ok(tasks)
    }

    fn task(&self, project_id: &str, task_id: &str) -> Asked<Option<Task>> {
        let tasks: Vec<Task> = self.list(&["tasks", project_id])?;
        Ok(tasks.into_iter().find(|task| task.id == task_id))
    }

    fn archived_tasks(&self, project_id: &str, limit: u64, offset: u64) -> Asked<ArchivedTasksPreview> {
        let mut tasks: Vec<Task> = self.list(&["tasks", project_id])?;
        tasks.retain(|task| task.archived_at.is_some());
        self.log.note(json!({ "archivedPage": [limit, offset] }));
        let total = tasks.len();
        let (limit, offset) = (usize::try_from(limit).unwrap(), usize::try_from(offset).unwrap());
        Ok(ArchivedTasksPreview {
            total_count: u32::try_from(total).unwrap().into(),
            tasks: tasks.into_iter().skip(offset).take(limit).collect(),
        })
    }

    fn session_summary(&self, project_id: &str, task_id: &str) -> Asked<Option<SessionSummary>> {
        or_gone(self.fact(&["tasks", project_id]))?;
        Ok(read(&self.fact(&["summaries", task_id])))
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

impl PhoneSessions for World {
    fn session(&self, session_id: &str) -> Option<Session> {
        let sessions = PhoneSessions::list(self);
        sessions.into_iter().find(|session| session.id == session_id)
    }

    fn list(&self) -> Vec<Session> {
        Self::list(self, &["sessions"]).unwrap()
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        read(&self.fact(&["activity", session_id]))
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        read(&self.fact(&["reasons", session_id]))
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

    fn is_task_stopped(&self, task: &Task, column: &Swimlane) -> bool {
        let stopped: Vec<String> = Self::list(self, &["stopped"]).unwrap();
        stopped.contains(&format!("{} in {}", task.id, column.id))
    }
}

impl PhoneDiffs for World {
    fn files(
        &self,
        git_directory: &str,
        input: GitDiffFilesInput,
    ) -> LocalBoxFuture<'static, Asked<GitDiffFilesResult>> {
        self.log.note(json!({ "filesIn": git_directory, "input": input }));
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
        async { Ok(read(&or_gone(content)?)) }.boxed_local()
    }

    fn watch(&self, git_directory: &str, on_change: Rc<dyn Fn()>) -> Box<dyn FnOnce()> {
        self.log.note(json!({ "watches": git_directory }));
        let mut watched = self.watched.borrow_mut();
        let number = watched.last().map_or(0, |(number, _, _)| number + 1);
        watched.push((number, git_directory.to_owned(), on_change));
        let (this, folder) = (self.this.upgrade().unwrap(), git_directory.to_owned());
        Box::new(move || {
            this.log.note(json!({ "watchesNoMore": folder }));
            this.watched.borrow_mut().retain(|(other, _, _)| *other != number);
        })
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
        let name = caught_error(error, &PlainFacts).error().name.clone();
        let tags: Value = tags.iter().copied().collect();
        self.log.note(json!({ "report": name, "tags": tags }));
    }
}
