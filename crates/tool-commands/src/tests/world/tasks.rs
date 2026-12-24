//! What the commands about tasks and the backlog ask of the app, and a disk in memory that behaves as the recorder's.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_db_repositories::{AttachmentFiles, TaskRepository, attachment_from_bytes};
use kangentic_remote_hosts::error::{HostError, Result as HostResult};
use kangentic_remote_link::protocol::messages::{HostCommandRequest, HostCommandResult};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    OrUnknown, PRMergeReadiness, PRState, PlanApproval, ResolveIssueLinkResult, Swimlane, Task,
    TaskMoveInput, Workflow,
};
use kangentic_workflow_core::TaskOnBoard;
use serde_json::{Value, json};

use super::{Said, World};
use crate::app::{
    BranchReadError, Branches, CommandReports, IssueLinks, MovedSettings, PullRequestLink, PullRequestLookup,
    PullRequests, TaskChanges, TaskMoveOptions, TaskWorkflows,
};
use crate::{CommandError, StagedAttachment};

/// The files with their bytes, and the folders that were made.
#[derive(Default)]
pub(super) struct Disk {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    folders: RefCell<BTreeSet<String>>,
}

impl Disk {
    /// A long file is a text that repeats, with an end.
    pub(super) fn new(files: BTreeMap<String, Value>) -> Self {
        let text = |file: &Value| match file {
            Value::String(text) => text.clone(),
            long => {
                let times = usize::try_from(long["times"].as_u64().unwrap()).unwrap();
                long["text"].as_str().unwrap().repeat(times) + long["end"].as_str().unwrap()
            }
        };
        let files = files
            .iter()
            .map(|(path, file)| (path.clone(), text(file).into_bytes()));
        Self {
            files: RefCell::new(files.collect()),
            folders: RefCell::default(),
        }
    }

    pub(super) fn contents(&self) -> Value {
        let files = self.files.borrow();
        let files: Vec<_> = files
            .iter()
            .map(|(path, bytes)| (path, STANDARD.encode(bytes)))
            .collect();
        json!([files, *self.folders.borrow()])
    }

    fn has_entries(&self, folder: &str) -> bool {
        let start = format!("{folder}/");
        let (files, folders) = (self.files.borrow(), self.folders.borrow());
        files
            .keys()
            .chain(folders.iter())
            .any(|path| path.starts_with(&start))
    }

    fn is_folder(&self, path: &str) -> bool {
        self.folders.borrow().contains(path) || self.has_entries(path)
    }
}

fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

fn missing() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl AttachmentFiles for Disk {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        self.folders.borrow_mut().insert(slashes(path));
        Ok(())
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.files.borrow_mut().insert(slashes(path), bytes.to_vec());
        Ok(())
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let key = slashes(path);
        if let Some(bytes) = self.files.borrow().get(&key) {
            return Ok(bytes.clone());
        }
        // Windows refuses to open a folder as a file.
        Err(if self.is_folder(&key) {
            io::ErrorKind::IsADirectory.into()
        } else {
            missing()
        })
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        let key = slashes(path);
        match self.files.borrow().get(&key) {
            Some(bytes) => Ok(bytes.len() as u64),
            None if self.is_folder(&key) => Ok(0),
            None => Err(missing()),
        }
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let removed = self.files.borrow_mut().remove(&slashes(path));
        removed.map(|_| ()).ok_or_else(missing)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        let key = slashes(path);
        if self.has_entries(&key) {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        if self.folders.borrow_mut().remove(&key) {
            Ok(())
        } else {
            Err(missing())
        }
    }

    fn windows_paths(&self) -> bool {
        true
    }
}

pub(super) fn staged_attachments(said: &Said) -> Rc<[StagedAttachment]> {
    let staged: Vec<Value> = said.part("staged");
    let staged = staged.iter().map(|staged| {
        let path = staged["path"].as_str().unwrap();
        let bytes = staged["text"].as_str().unwrap().as_bytes();
        StagedAttachment {
            file_path: path.to_owned(),
            file: attachment_from_bytes(bytes, path, staged["name"].as_str()),
        }
    });
    staged.collect()
}

/// The answer of the host's shell to the script that reads a file.
pub(super) async fn host_read(said: Said, request: HostCommandRequest) -> HostResult<HostCommandResult> {
    let args = &request.args;
    let mut asked = vec![json!("host-read")];
    asked.extend(args[3..].iter().map(|arg| json!(arg)));
    said.note_wait(Value::Array(asked)).await;
    let file = said
        .entry("host", "files")
        .and_then(|files| files.get(&args[3]).cloned());
    let file = file.unwrap_or_else(|| json!({ "lines": ["missing"] }));
    if let Some(error) = file["error"].as_str() {
        return Err(HostError::new(error));
    }
    let lines: Vec<String> = match &file {
        Value::String(text) => {
            let (offset, most): (usize, usize) = (args[4].parse().unwrap(), args[6].parse().unwrap());
            let content = if text.len() > most {
                "toobig".to_owned()
            } else {
                format!("out:{}", STANDARD.encode(&text.as_bytes()[offset..]))
            };
            vec![format!("size:{}", text.len()), content]
        }
        file => serde_json::from_value(file["lines"].clone()).unwrap(),
    };
    Ok(HostCommandResult {
        code: Some(0),
        stdout: lines.iter().map(|line| format!("KG:{line}\n")).collect(),
        stderr: String::new(),
        timed_out: false,
        error: None,
    })
}

fn seen_task(task: &Task) -> Value {
    let Task {
        id,
        title,
        swimlane_id,
        updated_at,
        attachment_count,
        ..
    } = task;
    json!([id, title, swimlane_id, updated_at, attachment_count])
}

/// What follows a change of a task of one project.
pub(super) struct ProjectTasks(pub(super) Rc<World>, pub(super) &'static str);

impl ProjectTasks {
    fn note(&self, event: Value) {
        self.0.waits(&event.to_string());
        self.0.note(event);
    }
}

impl TaskChanges for ProjectTasks {
    fn created(&self, task: &Task, column_name: &str, column_id: &str) {
        self.note(json!([
            "task-created",
            self.1,
            seen_task(task),
            column_name,
            column_id
        ]));
    }

    fn updated(&self, task: &Task) {
        self.note(json!(["task-updated", self.1, seen_task(task)]));
    }

    fn pull_request_changed(&self, task: &Task) {
        self.note(json!(["pr-link-changed", self.1, seen_task(task)]));
    }

    fn settings_changed(&self, task: &Task, moved: MovedSettings) {
        let moved = json!({ "model": moved.model, "effort": moved.effort });
        self.note(json!(["settings-changed", self.1, task.id, moved]));
    }

    fn deleted(&self, task: &Task, session_ids: &[String]) {
        self.note(json!(["task-deleted", self.1, seen_task(task), session_ids]));
    }

    fn reordered(&self, column: &Swimlane, task_ids: &[String]) {
        self.note(json!(["tasks-reordered", [column.id, column.name], task_ids]));
    }

    fn move_task(
        &self,
        input: TaskMoveInput,
        options: TaskMoveOptions,
    ) -> LocalBoxFuture<'static, Result<(), CommandError>> {
        let world = self.0.clone();
        Box::pin(async move {
            let event = json!([
                "move-task",
                input,
                options.message,
                options.mover_is_task_agent,
                options.mover_session_id,
                options.caller_session_id
            ]);
            world.note_wait(event).await;
            match world.part::<Option<String>>("moveError") {
                Some(error) => Err(CommandError::App(error.into())),
                None => Ok(()),
            }
        })
    }

    fn backlog_changed(&self) {
        self.note(json!(["backlog-changed"]));
    }

    fn label_colors_changed(&self, colors: &IndexMap<String, String>) {
        self.note(json!(["label-colors", colors]));
    }

    fn remove_artifacts(&self, project_path: &str, task_id: &str) -> LocalBoxFuture<'static, ()> {
        self.note(json!(["remove-artifacts", project_path, task_id]));
        Box::pin(async {})
    }
}

impl World {
    fn run_statements(&self, statements: &[String]) {
        for statement in statements {
            self.databases["a"].execute_batch(statement).unwrap();
        }
    }

    pub(super) fn task_now(&self, task_id: &str) -> Option<Task> {
        let tasks = TaskRepository::new(&self.databases["a"], &*self.stamps);
        tasks.get_by_id(task_id).unwrap()
    }

    /// What happens while a command waits.
    pub(super) fn during(&self) {
        self.run_statements(&self.part::<Vec<String>>("during"));
        self.set("during", json!([]));
    }

    fn text_of(&self, name: &str, id: &str) -> Option<String> {
        Some(self.entry(name, id)?.as_str().unwrap().to_owned())
    }
}

impl TaskWorkflows for World {
    fn hold_refusal(&self, task: &Task, _: &str) -> Option<String> {
        self.text_of("holdRefusals", &task.id)
    }

    fn move_refusal(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        mover_is_task_agent: bool,
    ) -> Option<String> {
        self.note(json!([
            "move-check",
            project_id,
            task.id,
            to_swimlane_id,
            mover_is_task_agent
        ]));
        self.text_of("moveRefusals", &task.id)
    }

    fn resolve(&self, _: &str, selector: &str) -> Result<Workflow, CommandError> {
        self.workflow_named(selector)
    }

    fn holds(&self, task: &Task, _: &str) -> bool {
        self.part::<Vec<String>>("inWorkflow").contains(&task.id)
    }

    fn set_plan_approval(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: TaskOnBoard<'_>,
        plan_approval: Option<PlanApproval>,
    ) -> Result<Task, CommandError> {
        self.waits("a plan approval");
        let TaskOnBoard { project_id, task_id } = task;
        self.note(json!([
            "plan-approval",
            home_project_id,
            workflow_id,
            project_id,
            task_id,
            plan_approval
        ]));
        if let Some(refusal) = self.part::<Option<String>>("planRefusal") {
            return Err(CommandError::Refused(refusal));
        }
        let tasks = TaskRepository::new(&self.databases["a"], &*self.stamps);
        tasks.set_plan_approval(task_id, plan_approval).unwrap();
        Ok(self.task_now(task_id).unwrap())
    }
}

impl Branches for World {
    fn checked_out_at<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, BranchReadError>> {
        Box::pin(async move {
            if self.part("noGit") {
                self.waits("a look at git");
                return Ok(None);
            }
            self.note_wait(json!(["branch", project_path, branch])).await;
            let failed: Value = self.part("branchError");
            match failed["message"].as_str().map(str::to_owned) {
                Some(message) if failed["host"] == json!(true) => {
                    Err(BranchReadError::HostUnavailable(message))
                }
                Some(message) => Err(BranchReadError::Failed(message)),
                None => Ok(self.text_of("holders", branch)),
            }
        })
    }
}

impl IssueLinks for World {
    fn ready_servers(&self) -> LocalBoxFuture<'_, IssueLinkServers> {
        Box::pin(async move {
            self.waits("the issue trackers");
            IssueLinkServers {
                gitlab: self.part("gitlab"),
            }
        })
    }

    fn resolve<'a>(
        &'a self,
        text: &'a str,
        project_path: &'a str,
        own_pull_request: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ResolveIssueLinkResult> {
        Box::pin(async move {
            self.note_wait(json!(["issue", text, project_path, own_pull_request]))
                .await;
            self.during();
            let known = self.entry("issues", text);
            let answer = known.unwrap_or_else(
                || json!({ "ok": false, "refusal": "not-an-issue", "message": format!("No issue {text}.") }),
            );
            serde_json::from_value(answer).unwrap()
        })
    }
}

impl PullRequests for World {
    fn link<'a>(
        &'a self,
        task_id: &'a str,
        lookup: PullRequestLookup,
        keep_on_not_found: bool,
        linked: &'a dyn Fn(&Task),
    ) -> LocalBoxFuture<'a, Result<PullRequestLink, CommandError>> {
        Box::pin(async move {
            let caller = match lookup {
                PullRequestLookup::Agent => "agent",
                PullRequestLookup::LinkPass => "link_pass",
            };
            self.note_wait(json!(["link-pr", task_id, caller, keep_on_not_found]))
                .await;
            let answer = self.entry("pullRequest", "status").map_or_else(
                || match self.entry("pullRequest", "error") {
                    Some(error) => json!({ "error": error }),
                    None => json!({ "status": "not-found" }),
                },
                |_| self.part("pullRequest"),
            );
            if let Some(error) = answer["error"].as_str() {
                return Err(CommandError::App(error.into()));
            }
            let sql: Option<Vec<String>> = serde_json::from_value(answer["sql"].clone()).unwrap();
            self.run_statements(sql.as_deref().unwrap_or_default());
            let found = self.task_now(task_id);
            if let (Some(_), Some(found)) = (&sql, &found) {
                linked(found);
            }
            Ok(PullRequestLink {
                status: serde_json::from_value(answer["status"].clone()).unwrap(),
                task: found.filter(|_| answer["noTask"] != json!(true)),
                message: answer["message"].as_str().map(str::to_owned),
            })
        })
    }

    fn is_pull_request_url(&self, url: &str) -> bool {
        ["/pull/", "/merge_requests/", "/pullrequest/", "/pull-requests/"]
            .iter()
            .any(|part| url.contains(part))
            && !url.contains("//a.dev/")
            && !url.contains("//git.a.dev/")
    }

    fn readiness_note(
        &self,
        state: Option<&OrUnknown<PRState>>,
        readiness: Option<&OrUnknown<PRMergeReadiness>>,
    ) -> String {
        let over = state.is_some_and(|state| ["merged", "closed"].contains(&state.as_str()));
        match readiness {
            Some(readiness) if !over => format!(", merge {}", readiness.as_str()),
            _ => String::new(),
        }
    }

    fn link_promoted<'a>(
        &'a self,
        task_id: &'a str,
        external_url: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, CommandError>> {
        Box::pin(async move {
            self.note_wait(json!(["link-promoted", task_id, external_url, project_path]))
                .await;
            if let Some(error) = self.text_of("promoted", "error") {
                return Err(CommandError::App(error.into()));
            }
            let Some(sql) = self.text_of("promoted", "sql") else {
                return Ok(None);
            };
            self.run_statements(&[sql]);
            Ok(self.task_now(task_id))
        })
    }
}

impl CommandReports for World {
    fn report(
        &self,
        error: &CommandError,
        command: &'static str,
        stage: Option<&'static str>,
        is_warning: bool,
    ) {
        self.note(json!(["reported", error.to_string(), command, stage, is_warning]));
    }
}
