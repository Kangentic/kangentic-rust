//! The parts of the app that are there already, as a project's tools ask them. Nothing is decided here.

use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_launch::board_prompts::{
    PromptFilesHost, RawPromptEntries, apply_project_board_prompt_change, read_project_prompt_files,
};
use kangentic_agent_launch::running_work::{
    ApprovalDeed, ApprovalHost, ApprovalTask, OwnerApproval, OwnerApprovals,
};
use kangentic_app_traits::PartError;
use kangentic_artifacts::artifacts::domain_report::ArtifactDomainReports;
use kangentic_automations::held_messages::HeldMessages;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_automations::turn_end::{MovesFromRows, OwnerTurns};
use kangentic_config::config::{
    BoardConfigManager, BoardFile, BoardFileError, ConfigManager, Values,
};
use kangentic_database::Stamps;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_i18n::Locale;
use kangentic_pr::linking::{PrLinkRequest, PrLinks};
use kangentic_pr::registry::PullRequestRegistry;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptEntry, BoardPromptFiles,
    BoardPromptScope, PrLinkResult, SwimlaneRole, Task, TaskArtifactSource,
};
use kangentic_workflows::app::Databases;
use serde_json::{Value, json};

use super::ContextError;
use super::app::{
    AgentLinks, AgentMessages, Approvals, BoardRows, PrunedProfiles, PullRequestLinks, SavedFiles,
};

pub(super) fn app_failed(error: impl Into<Box<dyn Error>>) -> ContextError {
    ContextError::App(error.into())
}

/// `broadcast(mainWindow, IPC.BOARD_CONFIG_PROMPTS_CHANGED, projectPath)`: tells every window.
pub type PromptWindows = Rc<dyn Fn(&str)>;

/// The files on this computer's disk.
#[derive(Clone)]
pub struct AppFiles {
    pub settings: ConfigManager,
    pub boards: BoardConfigManager,
    pub prompt_windows: PromptWindows,
}

impl PromptFilesHost for AppFiles {
    type Failure = BoardFileError;

    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries {
        let list = |entries: Vec<Values>| entries.into_iter().map(Value::Object).collect();
        let lists = self.boards.prompt_entries_for_path(Path::new(project_path));
        RawPromptEntries {
            team: list(lists.team),
            local: lists.local.map_or(Value::Null, list),
        }
    }

    fn save_prompts(
        &self,
        project_path: &str,
        scope: BoardPromptScope,
        entries: &[BoardPromptEntry],
    ) -> Result<(), BoardFileError> {
        let file = match scope {
            BoardPromptScope::Team => BoardFile::Team,
            BoardPromptScope::Personal => BoardFile::Local,
        };
        // An entry is an object in every case.
        let entries = entries.iter().filter_map(|entry| match json!(entry) {
            Value::Object(entry) => Some(entry),
            _ => None,
        });
        self.boards
            .set_prompts(entries.collect(), file, Path::new(project_path))
    }

    fn project_settings(&self, project_path: &str) -> Option<Values> {
        self.settings
            .load_project_overrides(Path::new(project_path))
    }

    fn save_project_settings(&self, project_path: &str, settings: Values) {
        self.settings
            .save_project_overrides_later(Path::new(project_path), settings);
    }

    fn notify_prompts_changed(&self, project_path: &str) {
        (self.prompt_windows)(project_path);
    }
}

impl SavedFiles for AppFiles {
    fn board_base_branch(&self, project_path: &str) -> Option<String> {
        self.boards
            .default_base_branch_for_path(Path::new(project_path))
    }

    fn board_profiles(&self, project_path: &str) -> Vec<Values> {
        self.boards.board_profiles(Some(Path::new(project_path)))
    }

    fn catch_up<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), ContextError>> {
        Box::pin(async move {
            let project = Path::new(project_path);
            let caught_up = self.boards.catch_up_with_files(project_id, project);
            caught_up.await.map_err(app_failed)
        })
    }

    fn set_board_profiles(
        &self,
        profiles: Vec<Values>,
        project_path: &str,
    ) -> Result<(), BoardFileError> {
        self.boards
            .set_board_profiles(profiles, Some(Path::new(project_path)))
    }

    fn prune_deleted_column(&self, column: &DeletedColumn, project_path: &str) -> PrunedProfiles {
        let project = Some(Path::new(project_path));
        let before = self.boards.board_profiles(project);
        PrunedProfiles {
            taken_out: self
                .boards
                .prune_deleted_columns(std::slice::from_ref(column), project),
            before,
            after: self.boards.board_profiles(project),
        }
    }

    fn prompts(&self, project_path: &str) -> BoardPromptFiles {
        read_project_prompt_files(self, project_path)
    }

    fn change_prompts(
        &self,
        project_path: &str,
        change: &BoardPromptChange,
    ) -> Result<BoardPromptChangeResult, BoardFileError> {
        apply_project_board_prompt_change(self, project_path, change, Locale::En)
    }

    fn write_board(&self, project_id: &str, project_path: &str) -> Option<String> {
        self.boards
            .write_back_for_project(project_id, Path::new(project_path))
    }

    fn remove_local_column(&self, project_id: &str, project_path: &str, column_id: &str) {
        self.boards.remove_local_columns(
            project_id,
            Path::new(project_path),
            vec![column_id.to_owned()],
        );
    }

    fn save_label_colors(&self, colors: &IndexMap<String, String>) {
        let mut changes = Values::new();
        changes.insert("backlog".to_owned(), json!({ "labelColors": colors }));
        // A write that failed is told and reported there, and nobody waits for it.
        drop(self.settings.save_later(&changes));
    }
}

impl AgentLinks for ArtifactDomainReports {
    fn report_domains(&self, urls: &[&str]) {
        self.report(urls.iter().copied(), TaskArtifactSource::Agent);
    }
}

/// The rows as they are in the projects' databases.
#[derive(Clone)]
pub struct AppRows {
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
}

impl BoardRows for AppRows {
    fn column_of_task(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<String>, ContextError> {
        let database = self.databases.get(project_id).map_err(app_failed)?;
        let task = TaskRepository::new(&database, &*self.stamps).get_by_id(task_id);
        Ok(task.map_err(app_failed)?.map(|task| task.swimlane_id))
    }

    fn column_name(
        &self,
        project_id: &str,
        column_id: &str,
    ) -> Result<Option<String>, ContextError> {
        let database = self.databases.get(project_id).map_err(app_failed)?;
        let column = SwimlaneRepository::new(&database, &*self.stamps).get_by_id(column_id);
        Ok(column.map_err(app_failed)?.map(|column| column.name))
    }
}

#[derive(Clone, Debug)]
pub struct AppMessages {
    pub held: Rc<HeldMessages>,
    pub moves: Rc<MovesFromRows>,
    pub owner: Rc<OwnerTurns>,
}

impl AgentMessages for AppMessages {
    fn agent_state(
        &self,
        project_id: &str,
        task: &Task,
        role: Option<SwimlaneRole>,
    ) -> Result<TaskAgentState, ContextError> {
        self.held
            .agent_state(project_id, task, Some(role))
            .map_err(app_failed)
    }

    fn note_edit(
        &self,
        project_id: &str,
        task: &Task,
        note: &str,
    ) -> Result<TaskAgentState, ContextError> {
        self.held
            .deliver_edit_note(project_id, task, note)
            .map_err(app_failed)
    }

    fn deliver_after_move(
        &self,
        project_id: &str,
        task_id: &str,
        column_name: &str,
        message: &str,
    ) {
        self.moves
            .deliver_after_move(project_id, task_id, column_name, message, None);
    }

    fn is_owners_call(&self, session_id: Option<String>) -> LocalBoxFuture<'static, bool> {
        let owner = self.owner.clone();
        Box::pin(async move { owner.is_owners_call(session_id.as_deref()).await })
    }
}

/// The links, and the platforms they are looked up on.
#[derive(Clone)]
pub struct AppPullRequests {
    pub links: PrLinks,
    pub registry: Arc<PullRequestRegistry>,
}

impl PullRequestLinks for AppPullRequests {
    fn link<'a>(
        &'a self,
        task_id: &'a str,
        request: &'a PrLinkRequest,
    ) -> LocalBoxFuture<'a, Result<PrLinkResult, PartError>> {
        Box::pin(self.links.link_pr_for_task(task_id, request))
    }

    fn link_promoted<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        external_url: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, PartError>> {
        let links = &self.links;
        Box::pin(links.link_promoted_pull_request(
            project_id,
            task_id,
            Some(external_url),
            Some(project_path),
        ))
    }

    fn is_pull_request_url(&self, url: &str) -> bool {
        self.registry.is_connector_pull_request_url(url)
    }
}

pub struct AppApprovals<Host> {
    pub approvals: Arc<OwnerApprovals>,
    pub host: Arc<Host>,
}

impl<Host: ApprovalHost> Approvals for AppApprovals<Host> {
    fn resolve<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        Box::pin(
            self.approvals
                .resolve(&*self.host, caller_session_id, tasks),
        )
    }

    fn resolve_deed<'a>(
        &'a self,
        caller_session_id: &'a str,
        deed: &'a ApprovalDeed,
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        let approvals = &self.approvals;
        Box::pin(approvals.resolve_deed(&*self.host, caller_session_id, deed))
    }
}
