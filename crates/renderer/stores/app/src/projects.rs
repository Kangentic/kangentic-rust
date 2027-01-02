//! The projects, the groups they are in, and which one is open: `project-store.ts`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use crate::next_project::next_project_to_open;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_types::ipc::{
    PROJECT_BEING_DELETED_PREFIX, PROJECT_NOT_FOUND_PREFIX, PROJECT_PATH_MISSING_PREFIX,
};
use kangentic_shared_types::{
    BoardName, BoardsByProject, CreatedProjectBoard, PausedTasksByProject, Project,
    ProjectBoardCreateInput, ProjectBoardDeleteResult, ProjectBoardSummary, ProjectBoards,
    ProjectCreateInput, ProjectDeleteResult, ProjectEnsureGitResult, ProjectFolderLeft,
    ProjectGroup, ProjectGroupCreateInput, ProjectOpenByPathOverrides, ProjectPathProbe,
    ProjectPausedTask, ProjectRelocateOptions, ProjectRelocateResult, RenamedProjectBoard,
    ReorderedProjectBoards,
};
use serde::Serialize;
use serde_json::json;

use crate::config::Configs;
use crate::handle::{handle, state};
use crate::session_lifecycle_hooks::SessionLifecycleHooks;
use crate::window::{Answer, Toast, ToastVariant, Window};
use crate::{ById, Rows, Running, Shared, rows};
use kangentic_ui_stores_board::board::move_boards_of;

/// What the projects need besides [`Window`].
pub trait ProjectWindow: Window {
    /// `projects.list`
    fn list_projects(&self) -> Answer<Vec<Project>>;
    /// `projects.create`
    fn create_project(&self, input: &ProjectCreateInput) -> Answer<Project>;
    /// `projects.delete`
    fn delete_project(&self, id: &str) -> Answer<ProjectDeleteResult>;
    /// `projects.open`
    fn open_project(&self, id: &str) -> Answer<()>;
    /// `projects.getCurrent`
    fn open_project_row(&self) -> Answer<Option<Project>>;
    /// `projects.openByPath`
    fn open_project_by_path(
        &self,
        path: &str,
        overrides: Option<&ProjectOpenByPathOverrides>,
    ) -> Answer<Project>;
    /// `projects.probePath`
    fn probe_project_path(&self, path: &str) -> Answer<ProjectPathProbe>;
    /// `projects.ensureGit`
    fn ensure_git(&self, path: &str) -> Answer<ProjectEnsureGitResult>;
    /// `projects.reorder`
    fn reorder_projects(&self, ids: &[String]) -> Answer<()>;
    /// `projects.rename`
    fn rename_project(&self, id: &str, name: &str) -> Answer<Project>;
    /// `projects.relocate`
    fn relocate_project(
        &self,
        id: &str,
        path: &str,
        options: Option<ProjectRelocateOptions>,
    ) -> Answer<ProjectRelocateResult>;
    /// `projects.setGroup`
    fn set_project_group(&self, id: &str, group_id: Option<&str>) -> Answer<()>;
    /// `projects.setDefaultAgent`. `None` for a project that is gone, here and in the next two.
    fn set_project_agent(&self, id: &str, agent: &str) -> Answer<Option<Project>>;
    /// `projects.setDefaultModel`
    fn set_project_model(&self, id: &str, model: Option<&str>) -> Answer<Option<Project>>;
    /// `projects.setDefaultEffort`
    fn set_project_effort(&self, id: &str, effort: Option<&str>) -> Answer<Option<Project>>;
    /// `projects.pausedTasks`
    fn paused_tasks(&self) -> Answer<PausedTasksByProject>;
    /// `projectBoards.list`
    fn list_boards(&self) -> Answer<BoardsByProject>;
    /// `projectBoards.create`
    fn create_board(
        &self,
        project_id: &str,
        input: &ProjectBoardCreateInput,
    ) -> Answer<CreatedProjectBoard>;
    /// `projectBoards.rename`
    fn rename_board(
        &self,
        project_id: &str,
        board_id: &str,
        name: &str,
    ) -> Answer<RenamedProjectBoard>;
    /// `projectBoards.reorder`
    fn reorder_boards(&self, project_id: &str, ids: &[String]) -> Answer<ReorderedProjectBoards>;
    /// `projectBoards.delete`
    fn delete_board(&self, project_id: &str, board_id: &str) -> Answer<ProjectBoardDeleteResult>;
    /// `projectGroups.list`
    fn list_groups(&self) -> Answer<Vec<ProjectGroup>>;
    /// `projectGroups.create`
    fn create_group(&self, input: &ProjectGroupCreateInput) -> Answer<ProjectGroup>;
    /// `projectGroups.update`
    fn update_group(&self, id: &str, name: &str) -> Answer<ProjectGroup>;
    /// `projectGroups.delete`
    fn delete_group(&self, id: &str) -> Answer<()>;
    /// `projectGroups.reorder`
    fn reorder_groups(&self, ids: &[String]) -> Answer<()>;
    /// `projectGroups.setCollapsed`
    fn set_group_collapsed(&self, id: &str, collapsed: bool) -> Answer<()>;
}

/// How opening a project ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenProjectOutcome {
    Opened,
    /// Its folder is gone. [`ProjectsState::missing_path_project`] holds it.
    MissingPath,
    NotFound,
    Failed,
}

/// The paused tasks of every project. Every project's own list stays the same one until it changes.
pub type PausedTasks = ById<Shared<Vec<ProjectPausedTask>>>;

/// The boards of every project, the ones that are not open too. One whose database cannot be read is absent. Like
/// [`PausedTasks`], what one project has stays the same until it changes.
pub type Boards = ById<Shared<ProjectBoards>>;

/// The core sends all projects whenever one of them changes: what it sent, with all that did not change taken from
/// `previous`, so that only the rows of a changed project are drawn again. When nothing did, it is `previous` itself.
#[must_use]
pub fn merge_by_project<Entry: PartialEq>(
    previous: &ById<Shared<Entry>>,
    next: IndexMap<String, Entry>,
) -> ById<Shared<Entry>> {
    let mut changed = previous.len() != next.len();
    let merged: IndexMap<_, _> = next
        .into_iter()
        .map(|(project_id, entry)| {
            let kept = previous.get(&project_id).filter(|kept| ***kept == entry);
            changed |= kept.is_none();
            let entry = kept.cloned().unwrap_or_else(|| Shared::new(entry));
            (project_id, entry)
        })
        .collect();
    if changed {
        merged.into()
    } else {
        previous.clone()
    }
}

state! {
    /// The projects and their groups.
    ProjectsState,
    /// The parts of [`ProjectsState`].
    ProjectsField {
        projects: Rows<Project> = Projects "projects",
        groups: Rows<ProjectGroup> = Groups "groups",
        /// The open project. It is the row in the list, unless one of the two changed alone.
        current_project: Option<Shared<Project>> = CurrentProject "currentProject",
        loading: bool = Loading "loading",
        /// Whether both the list and the open project were read once.
        hydrated: bool = Hydrated "hydrated",
        /// The project that did not open because its folder is gone. A dialog asks what to do.
        missing_path_project: Option<Shared<Project>> = MissingPathProject "missingPathProject",
        paused_tasks_by_project: PausedTasks = PausedTasksByProject "pausedTasksByProject",
        boards_by_project: Boards = BoardsByProject "boardsByProject",
    }
}

impl ProjectsState {
    #[must_use]
    pub fn project(&self, id: &str) -> Option<&Shared<Project>> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// The id of the open project.
    #[must_use]
    pub fn current_id(&self) -> Option<&str> {
        self.current_project
            .as_ref()
            .map(|project| project.id.as_str())
    }

    /// Changes a project in the list. The list is a new one even without the project.
    fn change_row(&mut self, id: &str, change: impl FnOnce(&mut Shared<Project>)) {
        self.projects.change(|projects| {
            if let Some(project) = projects.iter_mut().find(|project| project.id == id) {
                change(project);
            }
        });
    }

    /// Puts what the main process answered in the list and in the open project.
    fn replace_row(&mut self, id: &str, updated: &Shared<Project>) {
        self.change_row(id, |project| *project = updated.clone());
        if self.current_id() == Some(id) {
            self.current_project = Some(updated.clone());
        }
    }

    pub fn set_missing_path_project(&mut self, project: Option<Shared<Project>>) {
        self.missing_path_project = project;
    }

    pub fn apply_paused_tasks(&mut self, paused_tasks: PausedTasksByProject) {
        self.paused_tasks_by_project =
            merge_by_project(&self.paused_tasks_by_project, paused_tasks);
    }

    pub fn apply_boards(&mut self, boards: BoardsByProject) {
        self.boards_by_project = merge_by_project(&self.boards_by_project, boards);
    }

    /// The boards of one project in their order, or `None` before they are read.
    #[must_use]
    pub fn boards_of(&self, project_id: &str) -> Option<&[ProjectBoardSummary]> {
        let boards = self.boards_by_project.get(project_id)?;
        Some(&boards.boards)
    }

    /// The names of the open project's boards, for a list of where a card can go.
    #[must_use]
    pub fn open_project_boards(&self) -> Vec<BoardName> {
        move_boards_of(self.current_id().and_then(|id| self.boards_of(id)))
    }
}

/// The items of these ids, in this order and numbered by it. An id without an item is left out.
fn in_order<T: Clone>(
    items: &Rows<T>,
    ids: &[String],
    id_of: impl Fn(&T) -> &str,
    place: impl Fn(&mut T, usize),
) -> Rows<T> {
    let ordered = ids.iter().enumerate().filter_map(|(index, id)| {
        let item = items.iter().rfind(|item| id_of(item) == id)?;
        Some(item.with(|item| place(item, index)))
    });
    Shared::new(ordered.collect())
}

/// What the projects remember besides their state.
#[derive(Default)]
struct Memory {
    projects_ready: Cell<bool>,
    current_ready: Cell<bool>,
    /// The projects a delete is under way for. The main process still lists them.
    deleting: RefCell<HashSet<String>>,
    session_hooks: SessionLifecycleHooks,
}

handle! {
    /// The projects, and what changes them.
    Projects: ProjectsState, ProjectsField, ProjectWindow, Memory, Configs
}

fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// An error for the report only: something here is not as it should be, and no call failed.
fn defect(message: &str) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    }
}

impl Projects {
    /// Where the session store says how to end the Command Terminals of a project.
    #[must_use]
    pub fn session_hooks(&self) -> &SessionLifecycleHooks {
        &self.0.memory.session_hooks
    }

    fn end_command_terminals(&self, project_id: &str) {
        let window: Rc<dyn Window> = self.0.window.clone();
        self.session_hooks()
            .kill_transient_session_for_project(&window, project_id);
    }

    fn is_hydrated(&self) -> bool {
        self.0.memory.projects_ready.get() && self.0.memory.current_ready.get()
    }

    fn is_deleting(&self, project_id: &str) -> bool {
        self.0.memory.deleting.borrow().contains(project_id)
    }

    /// Reads the list. After a failure it is empty, and the failure is reported.
    pub fn load_projects(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| state.loading = true);
            let mut projects = this.window().list_projects().await.unwrap_or_else(|error| {
                this.window().report_failure("projects", "list", &error);
                Vec::new()
            });
            this.0.memory.projects_ready.set(true);
            projects.retain(|project| !this.is_deleting(&project.id));
            this.set(|state| {
                state.projects = rows(projects).into();
                state.loading = false;
                state.hydrated = this.is_hydrated();
            });
        })
    }

    pub fn create_project(
        &self,
        input: &ProjectCreateInput,
    ) -> Running<Result<Shared<Project>, CaughtError>> {
        let (this, created) = (self.clone(), self.window().create_project(input));
        self.start(async move {
            let project = Shared::new(created.await?);
            this.set(|state| {
                state
                    .projects
                    .change(|projects| projects.insert(0, project.clone()));
            });
            Ok(project)
        })
    }

    /// Deletes a project, and tells which of its folders is still there. The list and the screen leave it
    /// before the main process is done.
    pub fn delete_project(
        &self,
        id: &str,
    ) -> Running<Result<Option<ProjectFolderLeft>, CaughtError>> {
        let (this, id) = (self.clone(), id.to_owned());
        self.start(async move {
            this.end_command_terminals(&id);
            let deleting = &this.0.memory.deleting;
            deleting.borrow_mut().insert(id.clone());
            let deletion = this.window().delete_project(&id);
            this.set(|state| {
                state
                    .projects
                    .change(|projects| projects.retain(|project| project.id != id));
            });
            this.settle_open_project().await;
            let deleted = deletion.await;
            deleting.borrow_mut().remove(&id);
            let deleted = match deleted {
                Ok(deleted) => deleted,
                Err(error) => {
                    this.load_projects().await;
                    return Err(error);
                }
            };
            this.forget_settings_of(&id);
            this.others().project_cache().forget(&id);
            Ok(deleted.folder_left)
        })
    }

    /// Takes a deleted project out of what the settings keep for each project.
    fn forget_settings_of(&self, id: &str) {
        let configs = self.others();
        let mut last_tasks = configs.get().config.last_active_task_by_project.clone();
        if last_tasks.shift_remove(id).is_some() {
            configs.save_both("lastActiveTaskByProject", json!(last_tasks), |config| {
                config.last_active_task_by_project.clone_from(&last_tasks);
            });
        }
        let columns = configs
            .get()
            .global_config
            .collapsed_columns_by_project
            .clone();
        let mut columns = columns.unwrap_or_default();
        if columns.shift_remove(id).is_some() {
            configs.save_both("collapsedColumnsByProject", json!(columns), |config| {
                config.collapsed_columns_by_project = Some(columns.clone());
            });
        }
        configs.clear_open_board(id);
        configs.set_project_folded(id, false);
    }

    /// Opens a project. Every way it can fail ends in a toast or, for a folder that is gone, in a dialog.
    pub fn open_project(&self, id: &str) -> Running<OpenProjectOutcome> {
        let (this, id) = (self.clone(), id.to_owned());
        self.start(async move {
            if let Err(error) = this.window().open_project(&id).await {
                return this.explain_open_failure(&id, &error).await;
            }
            let listed = this.get().project(&id).cloned();
            let project = match listed {
                Some(project) => Some(project),
                None => match this.window().open_project_row().await {
                    Ok(project) => project.map(Shared::new),
                    Err(error) => return this.toast_open_failure(&error),
                },
            };
            this.set(|state| state.current_project = project);
            OpenProjectOutcome::Opened
        })
    }

    fn toast_open_failure(&self, error: &CaughtError) -> OpenProjectOutcome {
        self.window()
            .toast_failure(t!("Couldn't open project"), error, None);
        OpenProjectOutcome::Failed
    }

    async fn explain_open_failure(&self, id: &str, error: &CaughtError) -> OpenProjectOutcome {
        let toast_error = |title: String, message: String| {
            self.window()
                .add_toast(Toast::new(ToastVariant::Error, title, message));
        };
        if error.message.contains(PROJECT_PATH_MISSING_PREFIX) {
            let mut project = self.get().project(id).cloned();
            if project.is_none() {
                self.load_projects().await;
                project = self.get().project(id).cloned();
            }
            if project.is_some() {
                self.set(|state| state.missing_path_project = project);
                return OpenProjectOutcome::MissingPath;
            }
            let no_row = defect(
                "The project list holds no row for a project whose folder main reports missing.",
            );
            self.window()
                .report_failure("projects", "open_missing_row", &no_row);
            toast_error(
                t!("Couldn't open project"),
                t!("Its record could not be found after refreshing the project list."),
            );
            return OpenProjectOutcome::Failed;
        }
        if error.message.contains(PROJECT_NOT_FOUND_PREFIX) {
            self.load_projects().await;
            self.load_current().await;
            let still_listed = self.get().project(id).is_some();
            if still_listed {
                let listed = defect("Main lists a project it cannot find.");
                self.window()
                    .report_failure("projects", "open_not_found_listed", &listed);
            }
            toast_error(
                t!("Project not available"),
                if still_listed {
                    t!("The project list may be out of sync. Try again.")
                } else {
                    t!("The list has been refreshed.")
                },
            );
            return OpenProjectOutcome::NotFound;
        }
        // Its row is listed until the delete ends, so there is nothing to read again.
        if error.message.contains(PROJECT_BEING_DELETED_PREFIX) {
            toast_error(
                t!("Couldn't open project"),
                t!("This project is being deleted."),
            );
            return OpenProjectOutcome::Failed;
        }
        self.toast_open_failure(error)
    }

    /// Opens the project of a folder, and adds it first when it is new. `None` when it is known and did not
    /// open.
    pub fn open_project_by_path(
        &self,
        path: &str,
        overrides: Option<ProjectOpenByPathOverrides>,
    ) -> Running<Result<Option<Shared<Project>>, CaughtError>> {
        let (this, path) = (self.clone(), path.to_owned());
        self.start(async move {
            let wanted = slashes(&path);
            let state = this.get();
            let known = state
                .projects
                .iter()
                .find(|project| slashes(&project.path) == wanted);
            if let Some(known) = known {
                let outcome = this.open_project(&known.id).await;
                return Ok((outcome == OpenProjectOutcome::Opened).then(|| known.clone()));
            }
            let project = this
                .window()
                .open_project_by_path(&path, overrides.as_ref())
                .await?;
            this.load_projects().await;
            this.load_current().await;
            Ok(Some(project.into()))
        })
    }

    #[must_use]
    pub fn probe_path(&self, path: &str) -> Answer<ProjectPathProbe> {
        self.window().probe_project_path(path)
    }

    #[must_use]
    pub fn ensure_git(&self, path: &str) -> Answer<ProjectEnsureGitResult> {
        self.window().ensure_git(path)
    }

    /// Reads the projects again after a change that is on screen was not saved, and says so.
    async fn undo_change(&self, title: String, error: &CaughtError) {
        self.load_projects().await;
        self.window().toast_failure(title, error, None);
    }

    /// Puts the projects in this order, on screen at once.
    pub fn reorder_projects(&self, ids: Vec<String>) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| {
                let place = |project: &mut Project, index: usize| project.position = index.into();
                state.projects = in_order(&state.projects, &ids, |project| &project.id, place);
            });
            if let Err(error) = this.window().reorder_projects(&ids).await {
                this.undo_change(t!("Couldn't reorder projects"), &error)
                    .await;
            }
        })
    }

    pub fn rename_project(&self, id: &str, name: &str) -> Running<()> {
        let (this, id, name) = (self.clone(), id.to_owned(), name.to_owned());
        self.start(async move {
            this.set(|state| {
                state.change_row(&id, |project| {
                    project.change(|project| project.name.clone_from(&name));
                });
                if let Some(current) = state
                    .current_project
                    .as_mut()
                    .filter(|project| project.id == id)
                {
                    current.change(|project| project.name.clone_from(&name));
                }
            });
            if let Err(error) = this.window().rename_project(&id, &name).await {
                this.undo_change(t!("Couldn't rename project"), &error)
                    .await;
            }
        })
    }

    /// Points a project at another folder. The settings panel goes with it, and an open project opens again.
    pub fn relocate_project(
        &self,
        id: &str,
        new_path: &str,
        options: Option<ProjectRelocateOptions>,
    ) -> Running<Result<ProjectRelocateResult, CaughtError>> {
        let (this, id, new_path) = (self.clone(), id.to_owned(), new_path.to_owned());
        self.start(async move {
            this.end_command_terminals(&id);
            let previous_path = this.get().project(&id).map(|project| project.path.clone());
            let result = this
                .window()
                .relocate_project(&id, &new_path, options)
                .await?;
            let updated = Shared::new(result.project.clone());
            this.set(|state| {
                state.replace_row(&id, &updated);
                let missing = state.missing_path_project.as_ref();
                if missing.is_some_and(|project| project.id == id) {
                    state.missing_path_project = None;
                }
            });
            let configs = this.others();
            let previous_path = previous_path.filter(|path| !path.is_empty());
            if previous_path.is_some() && configs.get().project_settings_path == previous_path {
                configs.set(|settings| {
                    settings.project_settings_path = Some(updated.path.clone());
                    settings.project_settings_project_name = Some(updated.name.clone());
                    settings.project_settings_initial_tab = None;
                });
            }
            if this.get().current_id() == Some(&id) {
                this.open_project(&id).await;
            }
            Ok(result)
        })
    }

    pub fn set_project_group(&self, project_id: &str, group_id: Option<&str>) -> Running<()> {
        let (this, id, group_id) = (
            self.clone(),
            project_id.to_owned(),
            group_id.map(str::to_owned),
        );
        self.start(async move {
            this.set(|state| {
                state.change_row(&id, |project| {
                    project.change(|project| project.group_id.clone_from(&group_id));
                });
            });
            let saved = this
                .window()
                .set_project_group(&id, group_id.as_deref())
                .await;
            if let Err(error) = saved {
                this.undo_change(t!("Couldn't move project"), &error).await;
            }
        })
    }

    pub fn set_default_agent(&self, id: &str, agent: &str) -> Running<Result<(), CaughtError>> {
        self.take_row(self.window().set_project_agent(id, agent))
    }

    pub fn set_default_model(
        &self,
        id: &str,
        model: Option<&str>,
    ) -> Running<Result<(), CaughtError>> {
        self.take_row(self.window().set_project_model(id, model))
    }

    pub fn set_default_effort(
        &self,
        id: &str,
        effort: Option<&str>,
    ) -> Running<Result<(), CaughtError>> {
        self.take_row(self.window().set_project_effort(id, effort))
    }

    fn take_row(&self, saved: Answer<Option<Project>>) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            if let Some(updated) = saved.await? {
                let updated = Shared::new(updated);
                this.set(|state| state.replace_row(&updated.id, &updated));
            }
            Ok(())
        })
    }

    /// Reads which project is open. After a failure none is, and the failure is reported.
    pub fn load_current(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let project = this
                .window()
                .open_project_row()
                .await
                .unwrap_or_else(|error| {
                    this.window().report_failure("projects", "current", &error);
                    None
                });
            this.0.memory.current_ready.set(true);
            let project = project.filter(|project| !this.is_deleting(&project.id));
            this.set(|state| {
                state.current_project = project.map(Shared::new);
                state.hydrated = this.is_hydrated();
            });
        })
    }

    /// Opens another project when the open one is no longer in the list.
    pub fn settle_open_project(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let state = this.get();
            let Some(gone) = state.current_id().filter(|id| state.project(id).is_none()) else {
                return;
            };
            let listed: Vec<Project> = state
                .projects
                .iter()
                .map(|project| Project::clone(project))
                .collect();
            if let Some(next) = next_project_to_open(&listed, Some(gone))
                && this.open_project(&next.id).await == OpenProjectOutcome::Opened
            {
                return;
            }
            this.load_current().await;
        })
    }

    pub fn load_paused_tasks(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            match this.window().paused_tasks().await {
                Ok(paused_tasks) => {
                    this.set(|state| state.apply_paused_tasks(paused_tasks));
                }
                Err(error) => this
                    .window()
                    .report_failure("projects", "paused_tasks", &error),
            }
        })
    }

    /// Reads the boards of every project. After a failure the ones from before stay.
    pub fn load_boards(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            match this.window().list_boards().await {
                Ok(boards) => {
                    this.set(|state| state.apply_boards(boards));
                }
                Err(error) => this.window().report_failure("projects", "boards", &error),
            }
        })
    }

    /// Waits for a change of a board, and then reads the boards. The core's own message comes only after a quiet
    /// moment, and the board has to be there when whoever asked for it opens it.
    fn change_boards<T: 'static>(&self, saved: Answer<T>) -> Running<Result<T, CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let changed = saved.await?;
            this.load_boards().await;
            Ok(changed)
        })
    }

    /// Makes a board, or a copy of the board `input` names.
    pub fn create_board(
        &self,
        project_id: &str,
        input: &ProjectBoardCreateInput,
    ) -> Running<Result<CreatedProjectBoard, CaughtError>> {
        self.change_boards(self.window().create_board(project_id, input))
    }

    pub fn rename_board(
        &self,
        project_id: &str,
        board_id: &str,
        name: &str,
    ) -> Running<Result<RenamedProjectBoard, CaughtError>> {
        self.change_boards(self.window().rename_board(project_id, board_id, name))
    }

    /// Puts a project's boards in this order, on screen at once.
    pub fn reorder_boards(
        &self,
        project_id: &str,
        ids: &[String],
    ) -> Running<Result<ReorderedProjectBoards, CaughtError>> {
        self.set(|state| {
            if let Some(kept) = state.boards_by_project.get(project_id) {
                let board = |id: &String| kept.boards.iter().find(|board| board.id == *id).cloned();
                let moved = ProjectBoards {
                    boards: ids.iter().filter_map(board).collect(),
                    ..ProjectBoards::clone(kept)
                };
                let project_id = project_id.to_owned();
                state.boards_by_project.change(|boards| {
                    boards.insert(project_id, Shared::new(moved));
                });
            }
        });
        let (this, saved) = (self.clone(), self.window().reorder_boards(project_id, ids));
        self.start(async move {
            let reordered = saved.await;
            // After a failure too, which puts the order of before back.
            this.load_boards().await;
            reordered
        })
    }

    pub fn delete_board(
        &self,
        project_id: &str,
        board_id: &str,
    ) -> Running<Result<ProjectBoardDeleteResult, CaughtError>> {
        self.change_boards(self.window().delete_board(project_id, board_id))
    }

    pub fn load_groups(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            match this.window().list_groups().await {
                Ok(groups) => {
                    this.set(|state| state.groups = rows(groups).into());
                }
                Err(error) => this.window().report_failure("projects", "groups", &error),
            }
        })
    }

    pub fn create_group(
        &self,
        input: &ProjectGroupCreateInput,
    ) -> Running<Result<Shared<ProjectGroup>, CaughtError>> {
        let (this, created) = (self.clone(), self.window().create_group(input));
        self.start(async move {
            let group = Shared::new(created.await?);
            this.set(|state| state.groups.change(|groups| groups.push(group.clone())));
            Ok(group)
        })
    }

    pub fn update_group(
        &self,
        id: &str,
        name: &str,
    ) -> Running<Result<Shared<ProjectGroup>, CaughtError>> {
        let (this, id) = (self.clone(), id.to_owned());
        let updated = self.window().update_group(&id, name);
        self.start(async move {
            let updated = Shared::new(updated.await?);
            this.change_group(&id, |group| *group = updated.clone());
            Ok(updated)
        })
    }

    fn change_group(&self, id: &str, change: impl FnOnce(&mut Shared<ProjectGroup>)) {
        self.set(|state| {
            state.groups.change(|groups| {
                if let Some(group) = groups.iter_mut().find(|group| group.id == id) {
                    change(group);
                }
            });
        });
    }

    /// Deletes a group. Its projects stay, in no group.
    pub fn delete_group(&self, id: &str) -> Running<Result<(), CaughtError>> {
        let (this, id) = (self.clone(), id.to_owned());
        self.start(async move {
            this.window().delete_group(&id).await?;
            this.set(|state| {
                state
                    .groups
                    .change(|groups| groups.retain(|group| group.id != id));
                state.projects.change(|projects| {
                    for project in projects {
                        if project.group_id.as_ref() == Some(&id) {
                            project.change(|project| project.group_id = None);
                        }
                    }
                });
            });
            Ok(())
        })
    }

    pub fn reorder_groups(&self, ids: Vec<String>) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| {
                let place = |group: &mut ProjectGroup, index: usize| group.position = index.into();
                state.groups = in_order(&state.groups, &ids, |group| &group.id, place);
            });
            if let Err(error) = this.window().reorder_groups(&ids).await {
                this.load_groups().await;
                this.window()
                    .toast_failure(t!("Couldn't reorder groups"), &error, None);
            }
        })
    }

    pub fn toggle_group_collapsed(&self, id: &str) -> Running<()> {
        let (this, id) = (self.clone(), id.to_owned());
        self.start(async move {
            let state = this.get();
            let Some(group) = state.groups.iter().find(|group| group.id == id) else {
                return;
            };
            let collapsed = !group.is_collapsed;
            this.change_group(&id, |group| {
                group.change(|group| group.is_collapsed = collapsed);
            });
            let saved = this.window().set_group_collapsed(&id, collapsed).await;
            if let Err(error) = saved {
                this.load_groups().await;
                this.window()
                    .toast_failure(t!("Couldn't update group"), &error, None);
            }
        })
    }
}
