//! `backlog.ts`: the messages about the backlog, the way between it and the board, and the import of issues.

mod demote;
mod import;
pub mod outside;
mod promote;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use crate::attachment_open::OpenableAttachment;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use kangentic_automations::AbortController;
use kangentic_boards_registry::board_registry::BoardRegistry;
use kangentic_boards_shared::outside::Clock;
use kangentic_boards_shared::shared::source_store::{ProjectOverrides, SourceUrlParsers};
use kangentic_database::write_transaction;
use kangentic_db_repositories::{
    AutomationRepository, BacklogAttachmentRepository, BacklogRepository, NewAttachment,
    RepositoryError, SwimlaneRepository, TaskRepository,
};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::app::TaskLocks;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::{
    BacklogAttachment, BacklogAttachmentsAddInput, BacklogTask, BacklogTaskCreateInput,
    BacklogTaskUpdateInput, Number,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Settings;
use kangentic_workflows::app::Database;
use rusqlite::Connection;

pub use self::import::{CachedIssueList, ReconciledIssues, with_source_task_label};
use self::outside::{
    ImportedIds, IssueServers, PendingDeliveries, PromotedPullRequests, PromotedStarts, TaskEnds,
    WorkflowOfTask,
};
use crate::app::{Background, Failure, HANDLER_STEP};
use crate::attachments::{AttachmentOpener, refuse_too_large};
use crate::register_all::send_to_renderer::{PushLog, Renderer};
use crate::sessions::auto_spawn_reconcile::TypedMessages;
use crate::tasks::task_lifecycle_lock::TaskLifecycleLocks;

/// `promotionControllers`: the starts of promoted tasks that are under way.
#[derive(Clone, Default)]
pub struct Promotions(Rc<RefCell<HashMap<String, AbortController>>>);

impl Promotions {
    /// `abortBacklogPromotion`: whoever moves the task stops its start first.
    pub fn abort(&self, task_id: &str) {
        let controller = self.0.borrow_mut().remove(task_id);
        if let Some(controller) = controller {
            controller.abort();
        }
    }

    fn begin(&self, task_id: &str) -> AbortController {
        let controller = AbortController::new();
        self.0
            .borrow_mut()
            .insert(task_id.to_owned(), controller.clone());
        controller
    }

    fn end(&self, task_id: &str, controller: &AbortController) {
        let mut under_way = self.0.borrow_mut();
        if under_way
            .get(task_id)
            .is_some_and(|current| current.is(controller))
        {
            under_way.remove(task_id);
        }
    }
}

/// Where issues come from.
#[derive(Clone)]
pub struct ImportParts {
    pub boards: Arc<BoardRegistry>,
    pub parsers: Arc<SourceUrlParsers>,
    pub overrides: Arc<dyn ProjectOverrides>,
    pub clock: Arc<dyn Clock>,
    pub imported: Arc<dyn ImportedIds>,
    pub settings: Rc<dyn Settings>,
}

/// `registerBacklogHandlers`, without the sign-ins of the boards, whose messages are in their own crates.
#[derive(Clone)]
pub struct BacklogMessages {
    pub repos: ProjectRepos,
    pub announcer: TaskWriteAnnouncer,
    pub opener: Rc<dyn AttachmentOpener>,
    pub locks: Rc<dyn TaskLocks>,
    pub promotions: Promotions,
    pub starts: Rc<dyn PromotedStarts>,
    pub ends: Rc<dyn TaskEnds>,
    pub pull_requests: Rc<dyn PromotedPullRequests>,
    pub window: Rc<dyn Renderer>,
    pub push_log: Rc<dyn PushLog>,
    pub workflows: Rc<dyn WorkflowOfTask>,
    pub typed_messages: Rc<dyn TypedMessages>,
    pub deliveries: Rc<dyn PendingDeliveries>,
    pub servers: Rc<dyn IssueServers>,
    pub background: Rc<dyn Background>,
    pub import: ImportParts,
    /// `inFlightReconciles`: two for the same source would delete each other's rows, so one waits for the other.
    pub reconciles: TaskLifecycleLocks,
}

/// The project a message is about.
struct ProjectOf {
    id: String,
    path: String,
}

fn no_project() -> Failure {
    RefusalError::new("No project is currently open").into()
}

/// The backlog's tables of one project. It holds the project's database, so it is let go of before every `.await`.
struct BacklogRepos<'a> {
    database: Database,
    parts: &'a ProjectRepos,
}

impl BacklogRepos<'_> {
    fn items(&self) -> BacklogRepository<'_> {
        BacklogRepository::new(&self.database, &*self.parts.stamps)
    }

    fn attachments(&self) -> BacklogAttachmentRepository<'_> {
        let parts = self.parts;
        BacklogAttachmentRepository::new(&self.database, &*parts.stamps, &*parts.attachment_files)
    }

    fn connection(&self) -> &Connection {
        &self.database
    }

    /// `savePendingAttachments`
    fn save_attachments<'a>(
        &self,
        project_path: &str,
        item_id: &str,
        files: impl IntoIterator<Item = NewAttachment<'a>>,
    ) -> Result<(), Failure> {
        let attachments = self.attachments();
        for file in files {
            attachments.add(project_path, item_id, file)?;
        }
        Ok(())
    }

    /// The item with the files it has by now.
    fn fresh(&self, item: BacklogTask) -> Result<BacklogTask, Failure> {
        Ok(self.items().get_by_id(&item.id)?.unwrap_or(item))
    }
}

/// How an attachment went from one place to the other.
enum Copied {
    Done,
    /// Its file was gone already, so nothing is lost by going on.
    Missing(Failure),
    /// Its file is there and would be deleted with the one it belongs to, so that one stays.
    Failed(Failure),
}

impl BacklogMessages {
    fn open_id(&self) -> Result<String, Failure> {
        let id = self.repos.open.id().filter(|id| !id.is_empty());
        id.ok_or_else(no_project)
    }

    fn open_path(&self) -> Result<String, Failure> {
        let path = self.repos.open.path().filter(|path| !path.is_empty());
        path.ok_or_else(no_project)
    }

    fn open_project(&self) -> Result<ProjectOf, Failure> {
        Ok(ProjectOf {
            id: self.open_id()?,
            path: self.open_path()?,
        })
    }

    fn backlog_of(&self, project_id: &str) -> Result<BacklogRepos<'_>, Failure> {
        Ok(BacklogRepos {
            database: self.repos.databases.get(project_id)?,
            parts: &self.repos,
        })
    }

    /// The tables from before a wait. See [`KeptRepos`](crate::app::KeptRepos).
    fn kept_backlog(&self, project_id: &str) -> Result<BacklogRepos<'_>, Failure> {
        let database = self.repos.databases.open(project_id);
        Ok(BacklogRepos {
            database: database.ok_or(WorkflowError::DatabaseClosed)?,
            parts: &self.repos,
        })
    }

    fn backlog(&self) -> Result<BacklogRepos<'_>, Failure> {
        self.backlog_of(&self.open_id()?)
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "backlog"), ("step", step)];
        self.announcer
            .reports
            .report(HANDLER_STEP, &**error, &tags, &[]);
    }

    /// Reads a file and gives it to `add` as base64.
    fn copy_file(
        &self,
        path: &str,
        add: impl FnOnce(&str) -> Result<(), RepositoryError>,
    ) -> Copied {
        let files = &self.repos.attachment_files;
        let copied = files.read(path).map_err(Failure::from);
        let copied = copied.and_then(|bytes| Ok(add(&STANDARD.encode(bytes))?));
        match copied {
            Ok(()) => Copied::Done,
            Err(error) if files.size(path).is_ok() => Copied::Failed(error),
            Err(error) => Copied::Missing(error),
        }
    }

    /// `IPC.BACKLOG_LIST`
    ///
    /// # Errors
    /// A refusal without an open project. Otherwise when its database cannot be read or written, as in what is below.
    pub fn list(&self) -> Result<Vec<BacklogTask>, Failure> {
        Ok(self.backlog()?.items().list()?)
    }

    /// `IPC.BACKLOG_CREATE`
    ///
    /// # Errors
    /// See [`Self::list`]. When a file cannot be written the item is there without it.
    pub fn create(&self, mut input: BacklogTaskCreateInput) -> Result<BacklogTask, Failure> {
        let project = self.open_project()?;
        let backlog = self.backlog_of(&project.id)?;
        let pending = input.pending_attachments.take().unwrap_or_default();
        let item = backlog.items().create(input, &self.servers.known())?;
        let files = pending.iter().map(|file| NewAttachment {
            filename: &file.filename,
            base64_data: &file.data,
            media_type: &file.media_type,
        });
        backlog.save_attachments(&project.path, &item.id, files)?;
        backlog.fresh(item)
    }

    /// `IPC.BACKLOG_UPDATE`
    ///
    /// # Errors
    /// When there is no such item. See [`Self::create`] for the rest.
    pub fn update(&self, mut input: BacklogTaskUpdateInput) -> Result<BacklogTask, Failure> {
        let project = self.open_project()?;
        let backlog = self.backlog_of(&project.id)?;
        let pending = input.pending_attachments.take().unwrap_or_default();
        let item = backlog.items().update(input)?;
        let files = pending.iter().map(|file| NewAttachment {
            filename: &file.filename,
            base64_data: &file.data,
            media_type: &file.media_type,
        });
        backlog.save_attachments(&project.path, &item.id, files)?;
        backlog.fresh(item)
    }

    /// `IPC.BACKLOG_DELETE`
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn delete(&self, id: &str) -> Result<(), Failure> {
        let backlog = self.backlog()?;
        backlog.attachments().delete_by_task_id(id)?;
        Ok(backlog.items().delete(id)?)
    }

    /// `IPC.BACKLOG_REORDER`
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn reorder(&self, ids: &[String], moved_id: Option<&str>) -> Result<(), Failure> {
        Ok(self.backlog()?.items().reorder(ids, moved_id)?)
    }

    /// `IPC.BACKLOG_BULK_DELETE`
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn bulk_delete(&self, ids: &[String]) -> Result<(), Failure> {
        let backlog = self.backlog()?;
        for id in ids {
            backlog.attachments().delete_by_task_id(id)?;
        }
        Ok(backlog.items().bulk_delete(ids)?)
    }

    /// `IPC.BACKLOG_REMAP_PRIORITIES`: how many items and tasks have another level now. The filters that name a level
    /// follow, all of it or nothing.
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn remap_priorities(&self, mapping: &IndexMap<i64, Number>) -> Result<usize, Failure> {
        let backlog = self.backlog()?;
        let stamps = &*self.repos.stamps;
        let new_level = |level: Number| {
            let mut mapped = mapping.iter();
            mapped
                .find(|(from, _)| Number::from(**from) == level)
                .map(|(_, to)| *to)
        };
        let changed = write_transaction(backlog.connection(), |connection| {
            let items = BacklogRepository::new(connection, stamps).remap_priorities(new_level)?;
            let tasks = TaskRepository::new(connection, stamps).remap_priorities(new_level)?;
            AutomationRepository::new(connection, stamps, &*self.repos.failure_log)
                .remap_filter_priorities(new_level)?;
            SwimlaneRepository::new(connection, stamps)
                .remap_first_message_filter_priorities(new_level)?;
            Ok::<_, RepositoryError>(items + tasks)
        });
        Ok(changed?)
    }

    /// `IPC.BACKLOG_RENAME_LABEL`: how many items and tasks had it.
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn rename_label(&self, old_name: &str, new_name: &str) -> Result<usize, Failure> {
        let items = self.backlog()?.items().rename_label(old_name, new_name)?;
        let tasks = self
            .repos
            .of(None)?
            .tasks()
            .rename_label(old_name, new_name)?;
        Ok(items + tasks)
    }

    /// `IPC.BACKLOG_DELETE_LABEL`: how many items and tasks had it.
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn delete_label(&self, name: &str) -> Result<usize, Failure> {
        let items = self.backlog()?.items().delete_label(name)?;
        let tasks = self.repos.of(None)?.tasks().delete_label(name)?;
        Ok(items + tasks)
    }

    /// `IPC.BACKLOG_ATTACHMENT_LIST`
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn list_attachments(&self, item_id: &str) -> Result<Vec<BacklogAttachment>, Failure> {
        Ok(self.backlog()?.attachments().list(item_id)?)
    }

    /// A paired phone shows how many files an item has.
    fn files_changed(&self, item_id: String) {
        let change = TaskBoardChange {
            change: BoardChange::BacklogChanged,
            ids: vec![item_id],
        };
        let project_id = self.repos.open.id();
        self.announcer.board_change(project_id.as_deref(), &change);
    }

    /// `IPC.BACKLOG_ATTACHMENT_ADD`
    ///
    /// # Errors
    /// A refusal for a file of more than 10 MB. Otherwise when the file cannot be written. See [`Self::list`] for the
    /// rest.
    pub fn add_attachment(
        &self,
        input: &BacklogAttachmentsAddInput,
    ) -> Result<BacklogAttachment, Failure> {
        let project = self.open_project()?;
        refuse_too_large(&input.data)?;
        let file = NewAttachment {
            filename: &input.filename,
            base64_data: &input.data,
            media_type: &input.media_type,
        };
        let backlog = self.backlog_of(&project.id)?;
        let added = backlog
            .attachments()
            .add(&project.path, &input.backlog_task_id, file)?;
        drop(backlog);
        self.files_changed(input.backlog_task_id.clone());
        Ok(added)
    }

    /// `IPC.BACKLOG_ATTACHMENT_REMOVE`
    ///
    /// # Errors
    /// See [`Self::list`].
    pub fn remove_attachment(&self, id: &str) -> Result<(), Failure> {
        let backlog = self.backlog()?;
        let found = backlog.attachments().get_by_id(id)?;
        backlog.attachments().remove(id)?;
        drop(backlog);
        if let Some(found) = found.filter(|found| !found.backlog_task_id.is_empty()) {
            self.files_changed(found.backlog_task_id);
        }
        Ok(())
    }

    /// `IPC.BACKLOG_ATTACHMENT_GET_DATA_URL`
    ///
    /// # Errors
    /// When there is no such attachment or its file cannot be read. See [`Self::list`] for the rest.
    pub fn attachment_data_url(&self, id: &str) -> Result<String, Failure> {
        Ok(self.backlog()?.attachments().get_data_url(id)?)
    }

    /// `IPC.BACKLOG_ATTACHMENT_OPEN`: an empty text when it opened, and otherwise why it did not.
    ///
    /// # Errors
    /// A refusal when there is no such attachment. See [`Self::list`] for the rest.
    pub async fn open_attachment(&self, id: &str) -> Result<String, Failure> {
        let found = self.backlog()?.attachments().get_by_id(id)?;
        let found =
            found.ok_or_else(|| RefusalError::new(format!("Backlog attachment {id} not found")))?;
        let attachment = OpenableAttachment {
            id: &found.id,
            filename: &found.filename,
            file_path: &found.file_path,
        };
        self.opener.open(attachment).await
    }
}

impl fmt::Debug for BacklogMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BacklogMessages")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ImportParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Promotions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let under_way = self.0.borrow().len();
        formatter
            .debug_struct("Promotions")
            .field("under_way", &under_way)
            .finish()
    }
}
