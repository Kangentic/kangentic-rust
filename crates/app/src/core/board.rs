//! The open project's board, read and written on one thread.
//!
//! A write is an SQL transaction, and then the board is read again and every difference goes to the windows.
//! `join-board` puts the ported handlers in place of the five writes here. The SQL is `db-repositories`'
//! already.

use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use kangentic_core_link::{Failure, SharedState};
use kangentic_database::{OpenFailure, SystemStamps, open_global, open_project, write_transaction};
use kangentic_db_repositories::{
    DevPortListeners, DevPortRepository, FailureLog, ProjectRepository, ProjectRoots, RepositoryError,
    SoftAccess, SwimlaneRepository, TaskRepository, WorkflowHomeLinks,
};
use kangentic_run_guard::{RunGuard, RunRefused};
use kangentic_shared_content::board::restore_lane_order::restored_lane_order;
use kangentic_shared_content::board::task_description_limit::task_description_refusal;
use kangentic_shared_types::{
    Number, OrUnknown, Project, ProjectCreateInput, Task, TaskCreateInput, TaskMoveInput, TaskMoveProvenance,
    TaskMoveRecordOrigin, TaskUnarchiveInput, TaskUpdateInput,
};
use rusqlite::Connection;
use tokio::sync::oneshot;

use crate::messages::{Board, BoardChange, BoardState, is_done};

/// The folder and the name of the project the first start makes.
const TEST_PROJECT: (&str, &str) = ("test-project", "Test project");

#[derive(Debug, thiserror::Error)]
pub enum BoardError {
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    #[error(transparent)]
    Refused(#[from] RunRefused),
    #[error(transparent)]
    Open(#[from] OpenFailure),
    #[error("cannot make the test project's folder: {0}")]
    Folder(#[from] io::Error),
    /// The original's sentence, for a message about no project or another one.
    #[error("No project is currently open")]
    NoProject,
    #[error("the board has stopped")]
    Stopped,
}

impl From<BoardError> for Failure {
    fn from(error: BoardError) -> Self {
        let name = match &error {
            BoardError::NoProject | BoardError::Repository(RepositoryError::Refused(_)) => "RefusalError",
            _ => "Error",
        };
        Self::new(name, error.to_string())
    }
}

type Result<T> = std::result::Result<T, BoardError>;

/// Failures go to the log, as long as nothing reports them.
struct Log;

impl FailureLog for Log {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        eprintln!("[db] {stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess) {
        eprintln!("{} {}: {error}. {}", access.tag, access.operation, access.note);
    }
}

/// There are no error reports to leave a project's folder out of.
struct NoReports;

impl ProjectRoots for NoReports {
    fn remember(&self, _paths: &[&str]) {}
}

/// The databases of the open project.
struct Databases {
    global: Connection,
    project: Connection,
    about: Project,
    dev_ports: DevPortListeners,
    home_links: WorkflowHomeLinks,
}

impl Databases {
    /// Opens the project that was open last, and makes the test project when there is none at all.
    fn open(guard: &RunGuard) -> Result<Self> {
        let global = open_global(guard, &SystemStamps)?;
        let dev_ports = DevPortListeners::default();
        let projects = ProjectRepository::new(&global, &SystemStamps, &dev_ports, &NoReports, &Log);
        let about = match projects.get_last_opened()? {
            Some(project) => project,
            None => projects.create(&test_project(guard)?)?,
        };
        guard.check_project(Path::new(&about.path))?;
        projects.update_last_opened(&about.id)?;
        let project = open_project(guard, &about.id, None, &SystemStamps)?;
        Ok(Self {
            project,
            about,
            global,
            dev_ports,
            home_links: WorkflowHomeLinks::default(),
        })
    }

    fn tasks(&self) -> TaskRepository<'_> {
        TaskRepository::new(&self.project, &SystemStamps)
    }

    fn columns(&self) -> SwimlaneRepository<'_> {
        SwimlaneRepository::new(&self.project, &SystemStamps)
    }

    fn all_tasks(&self) -> Result<Vec<Task>> {
        let mut tasks = self.tasks().list(None)?;
        tasks.extend(self.tasks().list_archived()?);
        Ok(tasks)
    }

    fn read(&self) -> Result<BoardState> {
        Ok(BoardState {
            project: Some(self.about.clone()),
            columns: self.columns().list()?,
            tasks: self.all_tasks()?,
            trouble: None,
        })
    }

    /// `TASK_CREATE` of `task-crud.ts`, without what starts an agent.
    fn create(&self, input: TaskCreateInput) -> Result<Task> {
        fits(Some(&input.description), None)?;
        let task = self.tasks().create(input)?;
        Ok(self.tasks().get_by_id(&task.id)?.unwrap_or(task))
    }

    /// `TASK_UPDATE` of `task-crud.ts`, without the branch, the artifacts and the issue links.
    fn update(&self, input: TaskUpdateInput) -> Result<Task> {
        let existing = self.tasks().get_by_id(&input.id)?;
        let before = existing.as_ref().map(|task| task.description.as_str());
        fits(input.description.as_deref(), before)?;
        Ok(self.tasks().update(input)?)
    }

    /// `deleteTaskWithCleanup`, for a task with no session, worktree or attachment.
    fn delete(&self, id: &str) -> Result<()> {
        let dev_ports = DevPortRepository::new(&self.global, &SystemStamps, &self.dev_ports, &Log);
        Ok(self.tasks().delete(id, dev_ports, &self.home_links)?)
    }

    /// The first step of `handleTaskMove` in `task-move.ts`: the move, and the archive that a move to Done is.
    fn move_to(&self, input: &TaskMoveInput) -> Result<()> {
        let tasks = self.tasks();
        let before = tasks.get_by_id(&input.task_id)?;
        let target = self.columns().get_by_id(&input.target_swimlane_id)?;
        let to_done = target.as_ref().is_some_and(is_done);
        let by_a_person = TaskMoveProvenance {
            origin: OrUnknown::Known(TaskMoveRecordOrigin::Renderer),
            reason: None,
            owner_requested: None,
        };
        write_transaction(&self.project, |_| {
            tasks.move_to(input, &by_a_person)?;
            let Some(before) = before else { return Ok(()) };
            if to_done && before.swimlane_id != input.target_swimlane_id {
                tasks.archive(&input.task_id)
            } else if before.archived_at.is_some() && !to_done {
                tasks.clear_archived(&input.task_id)
            } else {
                Ok(())
            }
        })?;
        Ok(())
    }

    /// `TASK_UNARCHIVE` of `task-archive.ts`, without what starts an agent.
    fn unarchive(&self, input: &TaskUnarchiveInput) -> Result<Option<Task>> {
        let tasks = self.tasks();
        let column = &input.target_swimlane_id;
        let there: Vec<String> = tasks
            .list(Some(column))?
            .into_iter()
            .map(|task| task.id)
            .collect();
        let last = Number::new(f64::from(u32::try_from(there.len()).unwrap_or(u32::MAX)));
        tasks.unarchive(&input.id, column, last)?;
        tasks.reorder_within_swimlane(column, &restored_lane_order(&there, &input.id, input.position))?;
        Ok(tasks.get_by_id(&input.id)?)
    }
}

/// `assertDescriptionFits`.
fn fits(description: Option<&str>, before: Option<&str>) -> Result<()> {
    match description.and_then(|description| task_description_refusal(description, before)) {
        Some(refusal) => Err(RepositoryError::Refused(refusal).into()),
        None => Ok(()),
    }
}

fn test_project(guard: &RunGuard) -> Result<ProjectCreateInput> {
    let (folder, name) = TEST_PROJECT;
    // Asked before the folder is made, and links in it are gone from the answer.
    let folder = guard.check_project(&guard.test_projects_dir().join(folder))?;
    fs::create_dir_all(&folder)?;
    Ok(ProjectCreateInput {
        name: name.to_owned(),
        path: plain(&folder).display().to_string(),
        remote: None,
        github_url: None,
        default_agent: None,
        default_model: None,
        default_effort: None,
    })
}

/// A path as the original writes it. Windows puts `\\?\` before one whose links it followed.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// What turns `before` into `now`.
fn differences(before: &[Task], now: Vec<Task>) -> Vec<BoardChange> {
    let is_known = |id: &str, among: &[Task]| among.iter().any(|task| task.id == id);
    let mut changes: Vec<BoardChange> = before
        .iter()
        .filter(|task| !is_known(&task.id, &now))
        .map(|task| BoardChange::Deleted(task.id.clone()))
        .collect();
    let saved: Vec<Task> = now.into_iter().filter(|task| !before.contains(task)).collect();
    if !saved.is_empty() {
        changes.push(BoardChange::Saved(saved));
    }
    changes
}

enum Job {
    Work(Box<dyn FnOnce(&Desk) + Send>),
    /// Closes the databases, says so and ends the thread.
    End(oneshot::Sender<()>),
}

/// What the board's thread holds. Without databases there is still a state, which says why.
struct Desk {
    databases: Option<Databases>,
    state: Arc<SharedState<Board>>,
}

impl Desk {
    fn write<T>(&self, project: Option<&str>, work: impl FnOnce(&Databases) -> Result<T>) -> Result<T> {
        let databases = self.databases.as_ref().ok_or(BoardError::NoProject)?;
        if project.is_some_and(|project| project != databases.about.id) {
            return Err(BoardError::NoProject);
        }
        let done = work(databases);
        // Also after a failure, because part of it can be written.
        let now = match databases.all_tasks() {
            Ok(now) => now,
            // The windows hear of it with the next write. What the work did still counts.
            Err(error) => {
                eprintln!("[db] cannot read the board after a write: {error}");
                return done;
            }
        };
        self.state.change(|state| {
            let changes = differences(&state.tasks, now);
            for change in &changes {
                state.apply(change.clone());
            }
            (changes, ())
        });
        done
    }
}

/// The board's thread, which writes what it is asked one after the other. It ends with its last owner.
#[derive(Clone)]
pub struct BoardThread {
    jobs: mpsc::Sender<Job>,
    pub state: Arc<SharedState<Board>>,
}

impl BoardThread {
    /// Opens the databases before it returns. A database that does not open is in the state, so a window can
    /// show it.
    pub fn start(guard: &RunGuard) -> io::Result<Self> {
        let opened = Databases::open(guard).and_then(|databases| Ok((databases.read()?, databases)));
        let (board, databases) = match opened {
            Ok((board, databases)) => (board, Some(databases)),
            Err(error) => {
                let trouble = Some(error.to_string());
                (
                    BoardState {
                        trouble,
                        ..BoardState::default()
                    },
                    None,
                )
            }
        };
        let state = Arc::new(SharedState::new(board));
        let desk = Desk {
            databases,
            state: Arc::clone(&state),
        };
        let (jobs, waiting) = mpsc::channel::<Job>();
        thread::Builder::new().name("board".to_owned()).spawn(move || {
            for job in waiting {
                match job {
                    Job::Work(work) => work(&desk),
                    Job::End(closed) => {
                        drop(desk);
                        // Fails only when nobody waits for it any more.
                        let _ = closed.send(());
                        return;
                    }
                }
            }
        })?;
        Ok(Self { jobs, state })
    }

    /// The work is in the queue when this returns, so two calls are done in their order.
    fn write<T, W>(
        &self,
        project: Option<String>,
        work: W,
    ) -> impl Future<Output = std::result::Result<T, Failure>> + Send + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Databases) -> Result<T> + Send + 'static,
    {
        let (answer, answered) = oneshot::channel();
        let queued = self.jobs.send(Job::Work(Box::new(move |desk| {
            // Fails only when nobody waits for the answer any more.
            let _ = answer.send(desk.write(project.as_deref(), work));
        })));
        async move {
            queued.map_err(|_| BoardError::Stopped)?;
            Ok(answered.await.map_err(|_| BoardError::Stopped)??)
        }
    }

    /// Returns once everything that was asked before is done and the databases are closed. What is asked after
    /// this is refused.
    pub async fn finish(&self) {
        let (closed, is_closed) = oneshot::channel();
        if self.jobs.send(Job::End(closed)).is_ok() {
            let _ = is_closed.await;
        }
    }

    pub fn create(
        &self,
        input: TaskCreateInput,
        project: Option<String>,
    ) -> impl Future<Output = std::result::Result<Task, Failure>> + Send + use<> {
        self.write(project, move |databases| databases.create(input))
    }

    pub fn update(
        &self,
        input: TaskUpdateInput,
        project: Option<String>,
    ) -> impl Future<Output = std::result::Result<Task, Failure>> + Send + use<> {
        self.write(project, move |databases| databases.update(input))
    }

    pub fn delete(
        &self,
        id: String,
        project: Option<String>,
    ) -> impl Future<Output = std::result::Result<(), Failure>> + Send + use<> {
        self.write(project, move |databases| databases.delete(&id))
    }

    pub fn move_to(
        &self,
        input: TaskMoveInput,
        project: Option<String>,
    ) -> impl Future<Output = std::result::Result<(), Failure>> + Send + use<> {
        self.write(project, move |databases| databases.move_to(&input))
    }

    pub fn unarchive(
        &self,
        input: TaskUnarchiveInput,
        project: Option<String>,
    ) -> impl Future<Output = std::result::Result<Option<Task>, Failure>> + Send + use<> {
        self.write(project, move |databases| databases.unarchive(&input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::TempDir;

    struct Desktop {
        guard: RunGuard,
        board: BoardThread,
        _folder: TempDir,
    }

    fn start() -> Desktop {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let board = BoardThread::start(&guard).unwrap();
        Desktop {
            guard,
            board,
            _folder: folder,
        }
    }

    impl Desktop {
        fn column(&self, name: &str) -> String {
            self.board.state.read(|state| {
                let found = state.columns.iter().find(|column| column.name == name);
                found.map(|column| column.id.clone()).unwrap()
            })
        }

        /// The titles in a column, from top to bottom. The finished tasks have none.
        fn titles(&self, column: &str) -> Vec<String> {
            let column = self.column(column);
            self.board.state.read(|state| {
                let here = |task: &&Task| task.swimlane_id == column && task.archived_at.is_none();
                let mut cards: Vec<&Task> = state.tasks.iter().filter(here).collect();
                cards.sort_by(|one, other| one.position.get().total_cmp(&other.position.get()));
                cards.iter().map(|task| task.title.clone()).collect()
            })
        }

        async fn create(&self, title: &str, column: &str) -> Task {
            let input = json!({ "title": title, "description": "", "swimlane_id": self.column(column) });
            let input = serde_json::from_value(input).unwrap();
            self.board.create(input, None).await.unwrap()
        }

        async fn move_to(&self, task: &Task, column: &str, position: Option<f64>) {
            let input = TaskMoveInput {
                task_id: task.id.clone(),
                target_swimlane_id: self.column(column),
                target_position: position.map(Number::new),
            };
            self.board.move_to(input, None).await.unwrap();
        }

        /// The state was only ever told the differences, so this is what proves them.
        fn is_what_is_stored(&self) {
            let mut stored = Databases::open(&self.guard).unwrap().all_tasks().unwrap();
            let mut told = self.board.state.read(|state| state.tasks.clone());
            stored.sort_by(|one, other| one.id.cmp(&other.id));
            told.sort_by(|one, other| one.id.cmp(&other.id));
            assert_eq!(stored, told);
        }
    }

    #[tokio::test]
    async fn the_first_start_makes_a_test_project_with_the_default_columns() {
        let desktop = start();
        let state = desktop.board.state.read(Clone::clone);
        let project = state.project.unwrap();
        assert_eq!(project.name, "Test project");
        assert!(!project.path.starts_with(r"\\?\"), "{}", project.path);
        assert!(desktop.guard.check_project(Path::new(&project.path)).is_ok());
        assert!(Path::new(&project.path).is_dir());
        let names: Vec<&str> = state.columns.iter().map(|column| column.name.as_str()).collect();
        let expected = kangentic_database::DEFAULT_SWIMLANES.map(|column| column.name);
        assert_eq!(names, expected);
        assert_eq!(state.trouble, None);
    }

    #[tokio::test]
    async fn a_second_start_reads_back_what_the_first_one_wrote() {
        let desktop = start();
        for number in 1..=10 {
            desktop.create(&format!("Task {number}"), "To Do").await;
        }
        let again = BoardThread::start(&desktop.guard).unwrap();
        let (first, second) = (
            desktop.board.state.read(Clone::clone),
            again.state.read(Clone::clone),
        );
        assert_eq!(second.tasks.len(), 10);
        assert_eq!(second.tasks, first.tasks);
        assert_eq!(second.project.unwrap().id, first.project.unwrap().id);
    }

    #[tokio::test]
    async fn a_move_takes_its_place_and_the_others_close_up() {
        let desktop = start();
        let one = desktop.create("one", "To Do").await;
        let two = desktop.create("two", "To Do").await;
        desktop.create("three", "To Do").await;
        desktop.move_to(&one, "Planning", None).await;
        desktop.move_to(&two, "Planning", Some(0.0)).await;
        assert_eq!(desktop.titles("Planning"), ["two", "one"]);
        assert_eq!(desktop.titles("To Do"), ["three"]);
        desktop.is_what_is_stored();
    }

    #[tokio::test]
    async fn a_move_in_its_own_column_changes_the_order() {
        let desktop = start();
        let one = desktop.create("one", "To Do").await;
        desktop.create("two", "To Do").await;
        let three = desktop.create("three", "To Do").await;
        desktop.move_to(&one, "To Do", Some(1.0)).await;
        assert_eq!(desktop.titles("To Do"), ["two", "one", "three"]);
        desktop.move_to(&three, "To Do", Some(0.0)).await;
        assert_eq!(desktop.titles("To Do"), ["three", "two", "one"]);
        desktop.is_what_is_stored();
    }

    #[tokio::test]
    async fn a_finished_task_that_is_moved_is_finished_no_more() {
        let desktop = start();
        let one = desktop.create("one", "Planning").await;
        desktop.move_to(&one, "Done", None).await;
        desktop.move_to(&one, "Planning", Some(0.0)).await;
        assert_eq!(desktop.titles("Planning"), ["one"]);
        desktop.is_what_is_stored();
    }

    #[tokio::test]
    async fn a_task_moved_to_done_is_finished_and_can_come_back_where_it_was_dropped() {
        let desktop = start();
        let one = desktop.create("one", "Planning").await;
        desktop.create("two", "Planning").await;
        desktop.move_to(&one, "Done", None).await;
        assert!(desktop.titles("Done").is_empty(), "a finished task is no card");
        let finished = |state: &BoardState| {
            state
                .tasks
                .iter()
                .filter(|task| task.archived_at.is_some())
                .count()
        };
        assert_eq!(desktop.board.state.read(finished), 1);

        let input = TaskUnarchiveInput {
            id: one.id,
            target_swimlane_id: desktop.column("Planning"),
            position: Some(Number::ZERO),
        };
        let back = desktop.board.unarchive(input, None).await.unwrap().unwrap();
        assert_eq!(back.archived_at, None);
        assert_eq!(desktop.titles("Planning"), ["one", "two"]);
        desktop.is_what_is_stored();
    }

    #[tokio::test]
    async fn an_edit_and_a_delete_are_saved() {
        let desktop = start();
        let one = desktop.create("one", "To Do").await;
        let two = desktop.create("two", "To Do").await;
        let input = json!({ "id": one.id, "title": "uno", "description": "first" });
        let input = serde_json::from_value(input).unwrap();
        desktop.board.update(input, None).await.unwrap();
        desktop.board.delete(two.id, None).await.unwrap();
        assert_eq!(desktop.titles("To Do"), ["uno"]);
        desktop.is_what_is_stored();
    }

    #[tokio::test]
    async fn refuses_a_description_that_is_too_long_and_another_project() {
        let desktop = start();
        let column = desktop.column("To Do");
        let input = |description: String| {
            let input = json!({ "title": "x", "description": description, "swimlane_id": column });
            serde_json::from_value(input).unwrap()
        };
        let refused = desktop.board.create(input("x".repeat(27_501)), None).await;
        let refused = refused.unwrap_err();
        assert_eq!(refused.name, "RefusalError");
        assert!(
            refused.message.contains("over the 27500 character limit by 1"),
            "{refused}"
        );
        let refused = desktop
            .board
            .create(input(String::new()), Some("other".to_owned()));
        assert_eq!(refused.await.unwrap_err().message, "No project is currently open");
        assert!(desktop.titles("To Do").is_empty());

        // One that is too long already may get shorter, and not longer.
        let one = desktop.create("one", "To Do").await;
        let about = desktop.board.state.read(|state| state.project.clone().unwrap());
        let project = open_project(&desktop.guard, &about.id, None, &SystemStamps).unwrap();
        let long = "x".repeat(28_000);
        project
            .execute("UPDATE tasks SET description = ? WHERE id = ?", [&long, &one.id])
            .unwrap();
        for (length, is_taken) in [(28_001, false), (27_900, true)] {
            let input = json!({ "id": one.id, "description": "x".repeat(length) });
            let input = serde_json::from_value(input).unwrap();
            let answer = desktop.board.update(input, None).await;
            assert_eq!(answer.is_ok(), is_taken, "{length}");
        }
    }

    #[tokio::test]
    async fn a_project_outside_the_test_folder_is_not_opened() {
        let desktop = start();
        let elsewhere = tempfile::tempdir().unwrap();
        let global = open_global(&desktop.guard, &SystemStamps).unwrap();
        let path = elsewhere.path().display().to_string();
        global.execute("UPDATE projects SET path = ?", [&path]).unwrap();
        let state = BoardThread::start(&desktop.guard)
            .unwrap()
            .state
            .read(Clone::clone);
        assert_eq!(state.project, None);
        assert!(state.trouble.is_some());
        assert!(state.columns.is_empty());
    }
}
