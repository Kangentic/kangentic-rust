//! For which project a command runs, and for whom.

use std::fmt;
use std::rc::Rc;

use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_artifacts::design_kit::PageKit;
use kangentic_artifacts::originals::brought::OriginalInput;
use kangentic_db_repositories::{
    AttachmentRepository, AutomationRepository, BacklogAttachmentRepository, BacklogRepository,
    SessionRepository, SwimlaneRepository, TaskRepository,
};
use kangentic_workflows::app::Database;
use rusqlite::Connection;

use crate::app::{App, PictureFolder};
use crate::columns::column_resolver::{ColumnChoice, ColumnResolution, resolve_column};
use crate::error::Result;
use crate::tasks::attachments::StagedAttachment;

/// `CommandContext`. The original can leave out most of its members, for its tests. The app never does, so here
/// they are all there.
#[derive(Clone)]
pub struct CommandContext {
    pub project_id: String,
    pub app: Rc<App>,
    pub caller: Caller,
}

/// Who runs the command. The default is nobody in particular.
#[derive(Clone, Default)]
pub struct Caller {
    /// The task of the agent that calls.
    pub task_id: Option<String>,
    /// The same task when the call names no project. A write that names no board then means the board this task is on.
    pub own_board_task_id: Option<String>,
    /// The session that calls.
    pub session_id: Option<String>,
    /// `callerKind: 'agent'`: an agent asks for something that can end another agent's work.
    pub is_agent: bool,
    /// `via: 'phone'`
    pub is_phone: bool,
    /// The files a phone sent with the command, which it may not name by a path.
    pub staged_attachments: Rc<[StagedAttachment]>,
    /// What the agent has to do with designs. `None` for a caller that is no agent.
    pub design_role: Option<DesignRole>,
    /// The page in the agent's own browser, taken for `artifact_original`.
    pub captured_original: Option<Rc<OriginalInput>>,
    /// The same for `artifact_kit`.
    pub captured_kit: Option<Rc<CapturedKit>>,
    /// Where its pictures go. `None` when it has no folder for them.
    pub picture_folder: Option<Rc<dyn PictureFolder>>,
}

impl fmt::Debug for Caller {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Caller")
            .field("task_id", &self.task_id)
            .field("session_id", &self.session_id)
            .field("design_role", &self.design_role)
            .finish_non_exhaustive()
    }
}

/// `capturedKit`: the styles and the markup of the page in the agent's browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapturedKit {
    Read {
        url: String,
        kit: PageKit,
    },
    /// Why there is none. It can be empty.
    Failed {
        detail: String,
    },
}

impl CommandContext {
    /// `getProjectDb`. Let go of it before every `.await`.
    pub(crate) fn database(&self) -> Result<Database> {
        Ok(self.app.databases.get(&self.project_id)?)
    }

    /// `Date.now()`
    pub(crate) fn now_ms(&self) -> f64 {
        let now = self.app.stamps.now().parse::<jiff::Timestamp>();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a time in milliseconds is far below 2^53"
        )]
        now.map_or(f64::NAN, |now| now.as_millisecond() as f64)
    }

    /// `getProjectPath`
    pub(crate) fn project_path(&self) -> &str {
        &self.app.paths.shell_folder
    }

    pub(crate) fn tasks<'a>(&'a self, database: &'a Connection) -> TaskRepository<'a> {
        TaskRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn swimlanes<'a>(&'a self, database: &'a Connection) -> SwimlaneRepository<'a> {
        SwimlaneRepository::new(database, &*self.app.stamps)
    }

    /// [`resolve_column`]
    pub(crate) fn column(
        &self,
        database: &Connection,
        board_id: &str,
        name: Option<&str>,
        choice: ColumnChoice<'_>,
    ) -> Result<ColumnResolution> {
        resolve_column(database, &*self.app.stamps, board_id, name, choice)
    }

    pub(crate) fn backlog<'a>(&'a self, database: &'a Connection) -> BacklogRepository<'a> {
        BacklogRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn sessions<'a>(&'a self, database: &'a Connection) -> SessionRepository<'a> {
        SessionRepository::new(database, &*self.app.stamps)
    }

    pub(crate) fn attachments<'a>(&'a self, database: &'a Connection) -> AttachmentRepository<'a> {
        AttachmentRepository::new(database, &*self.app.stamps, &*self.app.files)
    }

    pub(crate) fn backlog_attachments<'a>(
        &'a self,
        database: &'a Connection,
    ) -> BacklogAttachmentRepository<'a> {
        BacklogAttachmentRepository::new(database, &*self.app.stamps, &*self.app.files)
    }

    pub(crate) fn automations<'a>(&'a self, database: &'a Connection) -> AutomationRepository<'a> {
        AutomationRepository::new(database, &*self.app.stamps, &*self.app.failure_log)
    }
}

impl fmt::Debug for CommandContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandContext")
            .field("project_id", &self.project_id)
            .field("caller", &self.caller)
            .finish_non_exhaustive()
    }
}
