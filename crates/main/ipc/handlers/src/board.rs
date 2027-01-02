//! `board.ts`: the messages about attachments, columns, automations and the files of a board.

use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use crate::attachment_open::OpenableAttachment;
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::board_prompts::{
    PromptFilesHost, RawPromptEntries, apply_project_board_prompt_change, read_project_prompt_files,
};
use kangentic_agent_launch::plan_approval::{PlanApprovalHost, PlanApprovalWriter};
use kangentic_config::config::{BoardConfigManager, BoardFile, Values};
use kangentic_db_repositories::{AUTOMATION_RUNS_LISTED, NewAttachment, SwimlanePlacement};
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, run_with_project_log};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_i18n::language;
use kangentic_ipc_task_lifecycle::automations::automation_run_again::AutomationsAgain;
use kangentic_ipc_task_lifecycle::projects::project_create::ProjectOverrides;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_content::board::prompts::is_board_prompt_change;
use kangentic_shared_types::{
    AttachmentsAddInput, AutomationRun, AutomationRunAgainResult, AutomationWriteInput,
    BoardConfigSetShortcutsTarget, BoardProfile, BoardProfileEntry, BoardPromptChangeResult,
    BoardPromptEntry, BoardPromptFiles, BoardPromptScope, ColumnAutomation, Is, Project,
    ShortcutConfig, Swimlane, SwimlaneCreateInput, SwimlaneUpdateInput, TaskAttachment, ipc,
};
use serde::Deserialize as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::app::{Failure, Windows};
use crate::attachments::{AttachmentOpener, refuse_too_large};
use crate::tasks::strategy_propagation::StrategyPropagation;

/// Why a board's file could not be read or written. It can go to the thread that asked.
pub type FileFailure = Box<dyn Error + Send + Sync>;

/// Work with a board's files that waits for the disk.
pub type FileWork = Box<dyn FnOnce(&dyn BoardFiles) + Send>;

/// `boardConfigManager`, for what the user edits of a board. Without a folder it is the open project that is meant.
pub trait BoardFiles {
    /// Does `work` on a thread that nobody else waits for, after all that was asked before it. The open project of `work` is
    /// the one that is open now. It is done without a wait for the answer too.
    fn apart(&self, work: FileWork) -> LocalBoxFuture<'static, ()>;

    /// `exists`
    fn exists(&self) -> bool;

    /// `exportFromDb`
    fn export(&self);

    /// `applyFileChange`: its warnings.
    ///
    /// # Errors
    /// When the board cannot be written.
    fn apply_file_change(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> Result<Vec<String>, FileFailure>;

    /// `getLastWarnings`
    fn last_warnings(&self, project_id: &str) -> Vec<String>;

    /// `getBoardProfiles`, as they are in the file.
    fn profiles(&self, project_path: Option<&str>) -> Vec<Values>;

    /// `setBoardProfiles`
    ///
    /// # Errors
    /// When the file cannot be read or written, as in what is below.
    fn set_profiles(
        &self,
        profiles: Vec<Values>,
        project_path: Option<&str>,
    ) -> Result<(), FileFailure>;

    /// `pruneDeletedColumnFromProfiles`, which reports its own failure.
    fn prune_deleted_column(&self, column: DeletedColumn);

    /// `removeLocalColumn`
    fn remove_local_column(&self, project_id: &str, project_path: &str, column_id: &str);

    /// `getShortcuts`
    fn shortcuts(&self) -> Vec<Values>;

    /// `setShortcuts`
    ///
    /// # Errors
    /// See [`BoardFiles::set_profiles`].
    fn set_shortcuts(
        &self,
        shortcuts: &[ShortcutConfig],
        target: BoardConfigSetShortcutsTarget,
    ) -> Result<(), FileFailure>;

    /// `getPromptEntriesForPath`
    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries;

    /// `setPrompts`
    ///
    /// # Errors
    /// See [`BoardFiles::set_profiles`].
    fn set_prompts(
        &self,
        entries: &[BoardPromptEntry],
        scope: BoardPromptScope,
        project_path: &str,
    ) -> Result<(), FileFailure>;

    /// `setDefaultBaseBranch`
    ///
    /// # Errors
    /// See [`BoardFiles::set_profiles`].
    fn set_default_base_branch(&self, branch: &str) -> Result<(), FileFailure>;

    /// `setStopScript`
    ///
    /// # Errors
    /// See [`BoardFiles::set_profiles`].
    fn set_stop_script(&self, project_path: &str, script: Option<&str>) -> Result<(), FileFailure>;

    /// `catchUpWithFiles`: takes over what a pull brought to the files of a project that is not open. It waits for its turn
    /// after all that was asked before it, and for a host.
    fn catch_up<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), FileFailure>>;

    /// `writeBack`: the open board goes to its file soon.
    fn write_back(&self);

    /// `writeBackForProject`, which reports its own failure.
    fn write_back_for_project(&self, project_id: &str, project_path: &str);
}

/// Work with a board's files ended without an answer, because it panicked or because the app quits.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("The work with the board's files ended without an answer.")]
struct NotDone;

/// [`BoardFiles::apart`] with an answer.
fn apart<T: Send + 'static, Work: FnOnce(&dyn BoardFiles) -> T + Send + 'static>(
    files: &dyn BoardFiles,
    work: Work,
) -> impl Future<Output = Result<T, Failure>> + use<T, Work> {
    let (sender, answer) = oneshot::channel();
    let done = files.apart(Box::new(move |files| {
        let _ = sender.send(work(files));
    }));
    async move {
        done.await;
        Ok(answer.await.map_err(|_| NotDone)?)
    }
}

/// [`apart`] for work that can fail.
async fn try_apart<T: Send + 'static>(
    files: &dyn BoardFiles,
    work: impl FnOnce(&dyn BoardFiles) -> Result<T, FileFailure> + Send + 'static,
) -> Result<T, Failure> {
    apart(files, work)
        .await?
        .map_err(|failure| failure as Failure)
}

impl BoardFiles for BoardConfigManager {
    fn apart(&self, work: FileWork) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.later(move |files| work(files)).map(drop))
    }

    fn exists(&self) -> bool {
        Self::exists(self)
    }

    fn export(&self) {
        self.export_from_database();
    }

    fn apply_file_change(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> Result<Vec<String>, FileFailure> {
        Ok(Self::apply_file_change(
            self,
            project_id,
            project_path.as_ref(),
        )?)
    }

    fn last_warnings(&self, project_id: &str) -> Vec<String> {
        Self::last_warnings(self, project_id)
    }

    fn profiles(&self, project_path: Option<&str>) -> Vec<Values> {
        self.board_profiles(project_path.map(str::as_ref))
    }

    fn set_profiles(
        &self,
        profiles: Vec<Values>,
        project_path: Option<&str>,
    ) -> Result<(), FileFailure> {
        Ok(self.set_board_profiles(profiles, project_path.map(str::as_ref))?)
    }

    fn prune_deleted_column(&self, column: DeletedColumn) {
        self.prune_deleted_columns(&[column], None);
    }

    fn remove_local_column(&self, project_id: &str, project_path: &str, column_id: &str) {
        self.remove_local_columns(
            project_id,
            project_path.as_ref(),
            vec![column_id.to_owned()],
        );
    }

    fn shortcuts(&self) -> Vec<Values> {
        Self::shortcuts(self)
    }

    fn set_shortcuts(
        &self,
        shortcuts: &[ShortcutConfig],
        target: BoardConfigSetShortcutsTarget,
    ) -> Result<(), FileFailure> {
        let file = match target {
            BoardConfigSetShortcutsTarget::Team => BoardFile::Team,
            BoardConfigSetShortcutsTarget::Local => BoardFile::Local,
        };
        Ok(Self::set_shortcuts(self, shortcuts, file)?)
    }

    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries {
        let lists = self.prompt_entries_for_path(project_path.as_ref());
        RawPromptEntries {
            team: json!(lists.team),
            local: json!(lists.local),
        }
    }

    fn set_prompts(
        &self,
        entries: &[BoardPromptEntry],
        scope: BoardPromptScope,
        project_path: &str,
    ) -> Result<(), FileFailure> {
        let file = match scope {
            BoardPromptScope::Team => BoardFile::Team,
            BoardPromptScope::Personal => BoardFile::Local,
        };
        let entries = entries
            .iter()
            .map(|entry| Values::deserialize(json!(entry)))
            .collect::<Result<_, _>>()?;
        Ok(Self::set_prompts(
            self,
            entries,
            file,
            project_path.as_ref(),
        )?)
    }

    fn set_default_base_branch(&self, branch: &str) -> Result<(), FileFailure> {
        Ok(Self::set_default_base_branch(self, branch)?)
    }

    fn set_stop_script(&self, project_path: &str, script: Option<&str>) -> Result<(), FileFailure> {
        Ok(Self::set_stop_script(self, project_path.as_ref(), script)?)
    }

    fn catch_up<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), FileFailure>> {
        let caught_up = self.catch_up_with_files(project_id, project_path.as_ref());
        Box::pin(async move { Ok(caught_up.await?) })
    }

    fn write_back(&self) {
        Self::write_back(self);
    }

    fn write_back_for_project(&self, project_id: &str, project_path: &str) {
        Self::write_back_for_project(self, project_id, project_path.as_ref());
    }
}

/// `boardConfigManager.getBoardProfiles`, for whoever looks a task's profile up.
pub struct ProfilesOfBoardFiles(pub Rc<dyn BoardFiles>);

impl BoardProfileList for ProfilesOfBoardFiles {
    fn list(&self, project_path: Option<&str>) -> Result<Vec<BoardProfile>, Failure> {
        Ok(typed_profiles(&self.0.profiles(project_path)))
    }
}

impl fmt::Debug for ProfilesOfBoardFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProfilesOfBoardFiles")
            .finish_non_exhaustive()
    }
}

/// A task finds its profile by the id, so one that somebody broke in the file still counts, without what cannot be
/// read of it.
#[must_use]
pub fn typed_profiles(profiles: &[Values]) -> Vec<BoardProfile> {
    let typed = |profile: &Values| {
        let text = |name| profile.get(name).and_then(Value::as_str).map(str::to_owned);
        let columns = profile.get("columns").and_then(Value::as_object);
        let columns = columns.into_iter().flatten();
        Some(BoardProfile {
            id: text("id")?,
            name: text("name").unwrap_or_default(),
            columns: columns
                .filter_map(|(id, entry)| Some((id.clone(), typed_entry(entry)?)))
                .collect(),
            description: text("description"),
        })
    };
    profiles.iter().filter_map(typed).collect()
}

/// What a profile changes of a column, without the settings that are none.
fn typed_entry(entry: &Value) -> Option<BoardProfileEntry> {
    let mut settings = entry.as_object()?.clone();
    // The original asks these two whether they are `true`.
    for name in ["autoSpawn", "handoffContext"] {
        if let Some(setting) = settings.get_mut(name) {
            *setting = json!(*setting == json!(true));
        }
    }
    settings.retain(|name, setting| {
        BoardProfileEntry::deserialize(json!({ name.as_str(): setting })).is_ok()
    });
    BoardProfileEntry::deserialize(Value::Object(settings)).ok()
}

/// `refreshPlanApprovals`
pub trait PlanApprovals {
    fn refresh(&self, project_id: Option<&str>);
}

impl<Host: PlanApprovalHost> PlanApprovals for Arc<PlanApprovalWriter<Host>> {
    fn refresh(&self, project_id: Option<&str>) {
        self.schedule_refresh(project_id);
    }
}

/// `runAutomationAgain`
pub trait AutomationReruns {
    fn run(
        &self,
        project_id: &str,
        task_id: &str,
        automation_id: &str,
    ) -> LocalBoxFuture<'static, Result<AutomationRunAgainResult, Failure>>;
}

impl AutomationReruns for AutomationsAgain {
    fn run(
        &self,
        project_id: &str,
        task_id: &str,
        automation_id: &str,
    ) -> LocalBoxFuture<'static, Result<AutomationRunAgainResult, Failure>> {
        let again = self.clone();
        let [project_id, task_id, automation_id] =
            [project_id, task_id, automation_id].map(str::to_owned);
        Box::pin(async move { Self::run(&again, &project_id, &task_id, &automation_id).await })
    }
}

/// `registerBoardHandlers`
#[derive(Clone)]
pub struct BoardMessages {
    pub repos: ProjectRepos,
    pub announcer: TaskWriteAnnouncer,
    pub opener: Rc<dyn AttachmentOpener>,
    pub files: Rc<dyn BoardFiles>,
    pub settings: Arc<dyn ProjectOverrides + Send + Sync>,
    pub propagation: StrategyPropagation,
    pub plan_approvals: Rc<dyn PlanApprovals>,
    pub reruns: Rc<dyn AutomationReruns>,
    pub windows: Rc<dyn Windows>,
}

fn given(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

impl BoardMessages {
    fn open_id(&self) -> Option<String> {
        self.repos.open.id()
    }

    /// The project that is meant when it is not the open one.
    fn other<'a>(&self, project_id: Option<&'a str>) -> Option<&'a str> {
        given(project_id).filter(|id| self.open_id().as_deref() != Some(id))
    }

    fn project(&self, project_id: &str) -> Result<Option<Project>, Failure> {
        Ok(self.repos.projects.get(project_id)?)
    }

    fn task_changed(&self, sender: Option<SenderPage>, task_id: String) {
        let project_id = self.open_id();
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: vec![task_id],
        };
        self.announcer
            .task_write(sender, project_id.as_deref(), Some(&change));
    }

    /// `IPC.ATTACHMENT_LIST`
    ///
    /// # Errors
    /// A refusal without an open project. Otherwise when its database cannot be read or written, as in what is below.
    pub fn list_attachments(&self, task_id: &str) -> Result<Vec<TaskAttachment>, Failure> {
        Ok(self.repos.of(None)?.attachments().list(task_id)?)
    }

    /// `IPC.ATTACHMENT_ADD`
    ///
    /// # Errors
    /// A refusal for a file of more than 10 MB. See [`Self::list_attachments`] for the rest.
    pub fn add_attachment(
        &self,
        sender: Option<SenderPage>,
        input: &AttachmentsAddInput,
    ) -> Result<TaskAttachment, Failure> {
        let project_path = self.repos.open.path().filter(|path| !path.is_empty());
        let project_path = project_path.ok_or_else(|| RefusalError::new("No project open"))?;
        refuse_too_large(&input.data)?;
        let file = NewAttachment {
            filename: &input.filename,
            base64_data: &input.data,
            media_type: &input.media_type,
        };
        let repos = self.repos.of(None)?;
        let added = repos
            .attachments()
            .add(&project_path, &input.task_id, file)?;
        drop(repos);
        self.task_changed(sender, input.task_id.clone());
        Ok(added)
    }

    /// `IPC.ATTACHMENT_REMOVE`
    ///
    /// # Errors
    /// See [`Self::list_attachments`].
    pub fn remove_attachment(&self, sender: Option<SenderPage>, id: &str) -> Result<(), Failure> {
        let repos = self.repos.of(None)?;
        let found = repos.attachments().get_by_id(id)?;
        repos.attachments().remove(id)?;
        drop(repos);
        if let Some(found) = found.filter(|found| !found.task_id.is_empty()) {
            self.task_changed(sender, found.task_id);
        }
        Ok(())
    }

    /// `IPC.ATTACHMENT_GET_DATA_URL`
    ///
    /// # Errors
    /// When there is no such attachment or its file cannot be read. See [`Self::list_attachments`] for the rest.
    pub fn attachment_data_url(&self, id: &str) -> Result<String, Failure> {
        Ok(self.repos.of(None)?.attachments().get_data_url(id)?)
    }

    /// `IPC.ATTACHMENT_OPEN`: an empty text when it opened, and otherwise why it did not.
    ///
    /// # Errors
    /// A refusal when there is no such attachment. See [`Self::list_attachments`] for the rest.
    pub async fn open_attachment(&self, id: &str) -> Result<String, Failure> {
        let found = self.repos.of(None)?.attachments().get_by_id(id)?;
        let found = found.ok_or_else(|| RefusalError::new(format!("Attachment {id} not found")))?;
        let attachment = OpenableAttachment {
            id: &found.id,
            filename: &found.filename,
            file_path: &found.file_path,
        };
        self.opener.open(attachment).await
    }

    /// `IPC.SWIMLANE_LIST`, the columns of every board: nothing for a project that is not known, whose database would be made here.
    ///
    /// # Errors
    /// See [`Self::list_attachments`].
    pub fn list_columns(&self, project_id: Option<&str>) -> Result<Vec<Swimlane>, Failure> {
        if let Some(other) = self.other(project_id)
            && self.project(other)?.is_none()
        {
            return Ok(Vec::new());
        }
        Ok(self.repos.of(given(project_id))?.swimlanes().list_all()?)
    }

    /// A column is written to the open project only. The project it was edited in says whether that is still so.
    fn refuse_unless_open(&self, expected: Option<&str>) -> Result<Option<String>, Failure> {
        if self.other(expected).is_some() {
            let refusal = "Another project was opened before this column change was saved";
            return Err(RefusalError::new(refusal).into());
        }
        Ok(self.open_id())
    }

    fn columns_changed(&self, project_id: Option<&str>, ids: Vec<String>) -> Result<(), Failure> {
        let Some(project_id) = given(project_id) else {
            return Ok(());
        };
        let change = TaskBoardChange {
            change: BoardChange::SwimlaneUpdated,
            ids,
        };
        self.announcer
            .board_events
            .board_changed(project_id, &change)
    }

    /// `IPC.SWIMLANE_CREATE`
    ///
    /// # Errors
    /// A refusal when another project is open by now. Why a listener failed, after the write, as in the original. See
    /// [`Self::list_attachments`] for the rest.
    pub fn create_column(
        &self,
        input: SwimlaneCreateInput,
        expected_project_id: Option<&str>,
    ) -> Result<Swimlane, Failure> {
        let project_id = self.refuse_unless_open(expected_project_id)?;
        let repos = self.repos.of(project_id.as_deref())?;
        let created = repos
            .swimlanes()
            .create(input, SwimlanePlacement::default())?;
        drop(repos);
        self.files.write_back();
        self.columns_changed(project_id.as_deref(), vec![created.id.clone()])?;
        Ok(created)
    }

    /// `IPC.SWIMLANE_UPDATE`. The sessions of the tasks in the column get its new settings.
    ///
    /// # Errors
    /// See [`Self::create_column`].
    pub fn update_column(
        &self,
        input: SwimlaneUpdateInput,
        expected_project_id: Option<&str>,
    ) -> Result<Swimlane, Failure> {
        let project_id = self.refuse_unless_open(expected_project_id)?;
        let project_id = project_id.as_deref();
        let repos = self.repos.of(project_id)?;
        let before = repos.swimlanes().get_by_id(&input.id)?;
        let updated = repos.swimlanes().update(input)?;
        drop(repos);
        self.files.write_back();
        let changes = self
            .propagation
            .column_changes(project_id, before.as_ref(), &updated)?;
        self.propagation
            .propagate("SWIMLANE_UPDATE", &changes, project_id)?;
        self.columns_changed(project_id, vec![updated.id.clone()])?;
        Ok(updated)
    }

    /// `IPC.SWIMLANE_DELETE`
    ///
    /// # Errors
    /// See [`Self::create_column`].
    pub async fn delete_column(
        &self,
        id: &str,
        expected_project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let project_id = self.refuse_unless_open(expected_project_id)?;
        let project_id = project_id.as_deref();
        let repos = self.repos.of(project_id)?;
        let on_board = repos.swimlanes().list_for_board_of(id)?;
        let deleted = on_board.iter().find(|column| column.id == id);
        let deleted = deleted.map(|column| DeletedColumn::new(id, &column.name, &on_board));
        repos.swimlanes().delete(id)?;
        drop(repos);
        let project_path = self.repos.open.path().filter(|path| !path.is_empty());
        let local = given(project_id).map(str::to_owned).zip(project_path);
        let column_id = id.to_owned();
        let pruned = apart(&*self.files, move |files| {
            if let Some((project_id, project_path)) = local {
                files.remove_local_column(&project_id, &project_path, &column_id);
            }
            // Before the write-back, which takes the profiles from the file.
            if let Some(deleted) = deleted {
                files.prune_deleted_column(deleted);
            }
        });
        pruned.await?;
        // The write is for the open project. The original has asked for it by now, and an opening of another one drops it.
        if self.open_id().as_deref() == project_id {
            self.files.write_back();
        }
        self.columns_changed(project_id, vec![id.to_owned()])
    }

    /// `IPC.SWIMLANE_REORDER`
    ///
    /// # Errors
    /// See [`Self::create_column`].
    pub fn reorder_columns(
        &self,
        ids: Vec<String>,
        expected_project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let project_id = self.refuse_unless_open(expected_project_id)?;
        let project_id = project_id.as_deref();
        self.repos.of(project_id)?.swimlanes().reorder(&ids)?;
        self.files.write_back();
        self.columns_changed(project_id, ids)
    }

    /// `IPC.AUTOMATION_LIST`: nothing for a project that is not known, as in [`Self::list_columns`].
    ///
    /// # Errors
    /// See [`Self::list_attachments`].
    pub fn list_automations(
        &self,
        project_id: Option<&str>,
    ) -> Result<Vec<ColumnAutomation>, Failure> {
        if let Some(other) = self.other(project_id)
            && self.project(other)?.is_none()
        {
            return Ok(Vec::new());
        }
        Ok(self.repos.of(project_id)?.automations().list_all()?)
    }

    /// `IPC.AUTOMATION_REPLACE_FOR_COLUMN`. The rows go to the board they were edited for, and to its file. The file of
    /// another project than the open one is read first, because the write would take away what its database has not seen.
    ///
    /// # Errors
    /// See [`Self::list_attachments`].
    pub async fn replace_automations(
        &self,
        swimlane_id: &str,
        rows: &[AutomationWriteInput],
        project_id: Option<&str>,
    ) -> Result<Vec<ColumnAutomation>, Failure> {
        let other = match self.other(project_id) {
            Some(other) => self.project(other)?,
            None => None,
        };
        if let Some(other) = &other {
            let caught_up = self.files.catch_up(&other.id, &other.path);
            caught_up.await.map_err(|failure| failure as Failure)?;
        }
        let repos = self.repos.of(project_id)?;
        let replaced = repos.automations().replace_for_column(swimlane_id, rows)?;
        drop(repos);
        match other {
            Some(other) => {
                let write = move |files: &dyn BoardFiles| {
                    files.write_back_for_project(&other.id, &other.path)
                };
                apart(&*self.files, write).await?;
            }
            None => self.files.write_back(),
        }
        Ok(replaced)
    }

    /// `IPC.AUTOMATION_RUNS_FOR_TASK`
    ///
    /// # Errors
    /// See [`Self::list_attachments`].
    pub fn automation_runs(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<Vec<AutomationRun>, Failure> {
        let repos = self.repos.of(project_id)?;
        let runs = repos.automation_runs();
        Ok(runs.list_for_task(task_id, AUTOMATION_RUNS_LISTED)?)
    }

    /// `IPC.AUTOMATION_RUN_AGAIN`
    ///
    /// # Errors
    /// When the project's board cannot be read.
    pub async fn run_automation_again(
        &self,
        automation_id: &str,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<AutomationRunAgainResult, Failure> {
        let project_id = project_id.map(str::to_owned).or_else(|| self.open_id());
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(AutomationRunAgainResult::Failed {
                ok: Is,
                error: "No project is open.".to_owned(),
            });
        };
        self.reruns.run(&project_id, task_id, automation_id).await
    }

    /// `IPC.BOARD_CONFIG_EXISTS`
    ///
    /// # Errors
    /// When the work panicked or the app quits, as in what is below.
    pub async fn has_board_file(&self) -> Result<bool, Failure> {
        apart(&*self.files, |files| files.exists()).await
    }

    /// `IPC.BOARD_CONFIG_EXPORT`
    ///
    /// # Errors
    /// See [`Self::has_board_file`].
    pub async fn export_board_file(&self) -> Result<(), Failure> {
        apart(&*self.files, |files| files.export()).await
    }

    /// `IPC.BOARD_CONFIG_APPLY`: brings a changed file to its board, which need not be the open one. The answer is
    /// what was wrong in it.
    ///
    /// # Errors
    /// A refusal when there is no such project. Otherwise when its board cannot be written.
    pub async fn apply_board_file(&self, project_id: &str) -> Result<Vec<String>, Failure> {
        let project = self.project(project_id)?;
        let project =
            project.ok_or_else(|| RefusalError::new(format!("Project {project_id} not found")))?;
        let log = ProjectLogTarget::new(&project.name, None);
        let (id, log_there) = (project.id, log.clone());
        let applied = try_apart(&*self.files, move |files| {
            run_with_project_log(log_there, || files.apply_file_change(&id, &project.path))
        });
        let warnings = applied.await?;
        run_with_project_log(log, || self.plan_approvals.refresh(Some(project_id)));
        Ok(warnings)
    }

    /// `IPC.BOARD_CONFIG_GET_LAST_WARNINGS`
    #[must_use]
    pub fn last_warnings(&self, project_id: &str) -> Vec<String> {
        self.files.last_warnings(project_id)
    }

    /// `IPC.BOARD_CONFIG_GET_BOARD_PROFILES`: nothing for a project that is not known.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn board_profiles(&self, project_id: Option<&str>) -> Result<Vec<Values>, Failure> {
        let Some(other) = self.other(project_id) else {
            return apart(&*self.files, |files| files.profiles(None)).await;
        };
        let path = self.project(other)?.map(|project| project.path);
        match path.filter(|path| !path.is_empty()) {
            Some(path) => apart(&*self.files, move |files| files.profiles(Some(&path))).await,
            None => Ok(Vec::new()),
        }
    }

    /// `IPC.BOARD_CONFIG_SET_BOARD_PROFILES`: replaces the whole list with the one `change` makes, which can ask for the list
    /// in the file. The sessions of the open board get the new settings. Those of another board do not, because that can
    /// start or pause an agent.
    ///
    /// # Errors
    /// A refusal when there is no such project. Otherwise those of `change`, and when the file or the board cannot be read
    /// or written.
    pub async fn change_board_profiles(
        &self,
        project_id: Option<&str>,
        change: impl FnOnce(&dyn Fn() -> Vec<Values>) -> Result<Vec<Values>, FileFailure>
        + Send
        + 'static,
    ) -> Result<(), Failure> {
        if let Some(other) = self.other(project_id) {
            let path = self.project(other)?.map(|project| project.path);
            let path = path.filter(|path| !path.is_empty());
            let path =
                path.ok_or_else(|| RefusalError::new(format!("Project {other} not found")))?;
            let set = try_apart(&*self.files, move |files| {
                files.set_profiles(change(&|| files.profiles(Some(&path)))?, Some(&path))
            });
            set.await?;
            self.plan_approvals.refresh(Some(other));
            return Ok(());
        }
        let project_id = self.open_id();
        let set = try_apart(&*self.files, |files| {
            let there = files.profiles(None);
            let profiles = change(&|| there.clone())?;
            let changed = (typed_profiles(&there), typed_profiles(&profiles));
            files.set_profiles(profiles, None)?;
            Ok(changed)
        });
        let (previous, next) = set.await?;
        self.propagation
            .propagate_profiles(&previous, &next, project_id.as_deref())?;
        self.plan_approvals.refresh(project_id.as_deref());
        Ok(())
    }

    /// `IPC.BOARD_CONFIG_GET_SHORTCUTS`
    ///
    /// # Errors
    /// See [`Self::has_board_file`].
    pub async fn shortcuts(&self) -> Result<Vec<Values>, Failure> {
        apart(&*self.files, |files| files.shortcuts()).await
    }

    /// `IPC.BOARD_CONFIG_SET_SHORTCUTS`
    ///
    /// # Errors
    /// When the file cannot be read or written.
    pub async fn set_shortcuts(
        &self,
        shortcuts: Vec<ShortcutConfig>,
        target: BoardConfigSetShortcutsTarget,
    ) -> Result<(), Failure> {
        try_apart(&*self.files, move |files| {
            files.set_shortcuts(&shortcuts, target)
        })
        .await
    }

    /// Prompts are read and written for the project a menu names, which need not be the open one.
    fn known_path<'a>(&self, project_path: &'a Value) -> Result<&'a str, Failure> {
        if let Some(path) = project_path.as_str() {
            let projects = self.repos.projects.list()?;
            if projects.iter().any(|project| project.path == path) {
                return Ok(path);
            }
        }
        Err(RefusalError::new("Unknown project path").into())
    }

    /// `IPC.BOARD_CONFIG_GET_PROMPTS`
    ///
    /// # Errors
    /// A refusal for a folder that is no project's. Otherwise when the projects cannot be read.
    pub async fn prompts(&self, project_path: &Value) -> Result<BoardPromptFiles, Failure> {
        let path = self.known_path(project_path)?.to_owned();
        let settings = Arc::clone(&self.settings);
        let read = move |files: &dyn BoardFiles| {
            read_project_prompt_files(&PromptFiles::new(files, &*settings), &path)
        };
        apart(&*self.files, read).await
    }

    /// `IPC.BOARD_CONFIG_APPLY_PROMPT_CHANGE`
    ///
    /// # Errors
    /// A refusal for a folder that is no project's, and for what is no change. Otherwise when a file cannot be
    /// written.
    pub async fn apply_prompt_change(
        &self,
        project_path: &Value,
        change: &Value,
    ) -> Result<BoardPromptChangeResult, Failure> {
        let path = self.known_path(project_path)?;
        let invalid = || RefusalError::new("Invalid prompt change");
        if !is_board_prompt_change(change) {
            return Err(invalid().into());
        }
        let change = serde::Deserialize::deserialize(change).map_err(|_| invalid())?;
        let (locale, settings) = (language(), Arc::clone(&self.settings));
        let project_path = path.to_owned();
        let applied = try_apart(&*self.files, move |files| {
            let host = PromptFiles::new(files, &*settings);
            let result = apply_project_board_prompt_change(&host, &project_path, &change, locale);
            result.map(|result| (result, host.has_changed.get()))
        });
        let (result, has_changed) = applied.await?;
        if has_changed {
            let channel = ipc::BOARD_CONFIG_PROMPTS_CHANGED;
            self.windows.broadcast(channel, &[json!(path)]);
        }
        Ok(result)
    }

    /// `IPC.BOARD_CONFIG_SET_DEFAULT_BASE_BRANCH`
    ///
    /// # Errors
    /// When the file cannot be read or written.
    pub async fn set_default_base_branch(&self, branch: &str) -> Result<(), Failure> {
        let branch = branch.to_owned();
        try_apart(&*self.files, move |files| {
            files.set_default_base_branch(&branch)
        })
        .await
    }

    /// `IPC.BOARD_CONFIG_SET_STOP_SCRIPT`
    ///
    /// # Errors
    /// A refusal when there is no such project. Otherwise when the file cannot be read or written.
    pub async fn set_stop_script(
        &self,
        project_id: &str,
        script: Option<&str>,
    ) -> Result<(), Failure> {
        let project = self.project(project_id)?;
        let project = project.ok_or_else(|| RefusalError::new("Unknown project"))?;
        let script = script.map(str::to_owned);
        let set =
            move |files: &dyn BoardFiles| files.set_stop_script(&project.path, script.as_deref());
        try_apart(&*self.files, set).await
    }
}

impl fmt::Debug for BoardMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BoardMessages")
            .finish_non_exhaustive()
    }
}

struct PromptFiles<'a> {
    files: &'a dyn BoardFiles,
    settings: &'a dyn ProjectOverrides,
    /// The windows are told on the thread that asked.
    has_changed: Cell<bool>,
}

impl<'a> PromptFiles<'a> {
    fn new(files: &'a dyn BoardFiles, settings: &'a dyn ProjectOverrides) -> Self {
        Self {
            files,
            settings,
            has_changed: Cell::new(false),
        }
    }
}

impl PromptFilesHost for PromptFiles<'_> {
    type Failure = FileFailure;

    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries {
        self.files.prompt_entries(project_path)
    }

    fn save_prompts(
        &self,
        project_path: &str,
        scope: BoardPromptScope,
        entries: &[BoardPromptEntry],
    ) -> Result<(), FileFailure> {
        self.files.set_prompts(entries, scope, project_path)
    }

    fn project_settings(&self, project_path: &str) -> Option<Values> {
        self.settings.load(project_path)
    }

    fn save_project_settings(&self, project_path: &str, settings: Values) {
        self.settings.save(project_path, settings);
    }

    fn notify_prompts_changed(&self, _project_path: &str) {
        self.has_changed.set(true);
    }
}
