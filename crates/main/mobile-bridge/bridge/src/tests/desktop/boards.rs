//! What a phone reads of the board, from real databases and settings files in a folder of the test's own.

use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kangentic_config::config::{
    AppPaths, BoardConfigManager, BoardConfigOutside, ConfigManager, FileWatching, HostTeamFile,
    HostTeamFiles, HostTeamRead, HostTeamWrite, LaunchEnvironment, SettingsOutside,
    WriteFailureNotices,
};
use kangentic_config::databases::{Databases, LentGlobal, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::{
    ErrorReports, HandledReport, Later, OpenReads, ReportLevel, ReportTags, SafeWrite,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    BacklogRepository, BoardRepository, FailureLog, LocalAttachmentFiles, ProjectGroupRepository,
    SoftAccess, SwimlanePlacement,
};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ipc_task_lifecycle::app::{ColumnSlots, OpenProject, QueuedStart};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{Project, ProjectGroupCreateInput, TaskMoveRecordOrigin};
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use kangentic_transition_engine::spawn::spawn_progress::{SpawnPhase, SpawnProgress};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::app::PhoneBoards;
use crate::desktop::DesktopBoards;
use crate::testing::ManualClock;
use crate::tests::world::read;

/// The rest of the app: files are written and read as they are, and nothing else happens.
struct Plain;

impl ErrorReports for Plain {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl FailureLog for Plain {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {}
    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {}
}

impl FileWatching for Plain {
    fn watch(&self, _: &Path, _: Duration, _: Box<dyn Fn() + Send + Sync>) -> Box<dyn Send + Sync> {
        Box::new(())
    }
}

impl HostTeamFiles for Plain {
    fn place_of(&self, _: &Path) -> Result<Option<HostTeamFile>, Box<CaughtError>> {
        Ok(None)
    }
    fn read(&self, _: &HostTeamFile) -> Later<HostTeamRead> {
        Box::pin(async { HostTeamRead::Unreachable(None) })
    }
    fn write(&self, _: &HostTeamFile, _: String, _: Option<String>) -> Later<HostTeamWrite> {
        Box::pin(async { HostTeamWrite::Failed(None) })
    }
}

impl SafeWrite for Plain {
    fn write_json(&self, path: &Path, value: &Value, _: &'static str) -> bool {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value.to_string()).unwrap();
        true
    }
}

impl OpenReads for Plain {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let content = std::fs::read(path);
        Box::pin(async move { content })
    }
    fn is_rename_blocked(&self, _: &Path) -> bool {
        false
    }
    fn blocking_rename(&self, _: &Path) -> Option<Later<()>> {
        None
    }
}

/// No project is open on the desktop, so a phone's request has to name its own.
impl OpenProject for Plain {
    fn id(&self) -> Option<String> {
        None
    }
    fn path(&self) -> Option<String> {
        None
    }
    fn close(&self) {}
}

struct TwoProjects(PathBuf);

impl TwoProjects {
    fn all(&self) -> Vec<Project> {
        [("one", "Project One"), ("two", "Project Two")]
            .map(|(id, name)| {
                read(&json!({
                    "id": id, "name": name, "path": self.0.join(id), "github_url": null,
                    "default_agent": "agent", "default_model": null, "default_effort": null,
                    "group_id": null, "position": 0, "last_opened": "", "created_at": "",
                }))
            })
            .to_vec()
    }
}

impl Projects for TwoProjects {
    fn list(&self) -> Result<Vec<Project>, WorkflowError> {
        Ok(self.all())
    }
    fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        Ok(Vec::new())
    }
    fn get(&self, project_id: &str) -> Result<Option<Project>, WorkflowError> {
        Ok(self
            .all()
            .into_iter()
            .find(|project| project.id == project_id))
    }
    fn is_hidden(&self, _: &str) -> Result<bool, WorkflowError> {
        Ok(false)
    }
    fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        Ok(self.all())
    }
    fn context_path(&self, project_id: &str) -> Result<Option<String>, WorkflowError> {
        Ok(self.get(project_id)?.map(|project| project.path))
    }
}

#[derive(Default)]
struct Line {
    holders: Vec<(&'static str, String)>,
    claims: Vec<(&'static str, String)>,
    queued: Vec<(&'static str, String)>,
}

/// The agent slots, which a test fills.
#[derive(Default)]
struct Slots(RefCell<Line>);

impl ColumnSlots for Slots {
    fn blocks(&self, _: &str, _: &str) -> bool {
        false
    }
    fn holders(&self) -> Vec<ColumnHolder> {
        let holders = self.0.borrow();
        let holders = holders.holders.iter().map(|(project, task)| ColumnHolder {
            project_id: (*project).to_owned(),
            task_id: task.clone(),
            session_id: None,
        });
        holders.collect()
    }
    fn claims(&self, project_id: &str) -> HashSet<String> {
        let slots = self.0.borrow();
        let claims = slots
            .claims
            .iter()
            .filter(|(project, _)| *project == project_id);
        claims.map(|(_, task)| task.clone()).collect()
    }
    fn queued(&self) -> Vec<QueuedStart> {
        let slots = self.0.borrow();
        let queued = slots.queued.iter().map(|(project, task)| QueuedStart {
            id: "session-9".to_owned(),
            project_id: (*project).to_owned(),
            task_id: task.clone(),
            column_exempt: true,
        });
        queued.collect()
    }
}

pub(in crate::tests) struct Desk {
    pub(in crate::tests) boards: DesktopBoards,
    slots: Rc<Slots>,
    global: Arc<Databases>,
    root: tempfile::TempDir,
}

pub(in crate::tests) fn desk() -> Desk {
    let root = tempfile::tempdir().unwrap();
    let text = |name: &str| root.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        ..LaunchEnvironment::default()
    })
    .unwrap();
    std::fs::create_dir_all(paths.projects_dir()).unwrap();
    let databases = || {
        Databases::new(
            paths.clone(),
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        )
    };
    let settings = ConfigManager::new(
        paths.clone(),
        SettingsOutside {
            disk: Arc::new(LocalDisk),
            writer: Arc::new(Plain),
            open_reads: Arc::new(Plain),
            notices: Arc::new(WriteFailureNotices::new(Arc::new(Plain))),
            now: Arc::new(Instant::now),
            timer: Arc::new(|_, _| {}),
            platform: if cfg!(windows) { "win32" } else { "linux" },
            runtime: Handle::current(),
        },
    );
    let board_files = BoardConfigManager::new(BoardConfigOutside {
        databases: Arc::new(databases()),
        disk: Arc::new(LocalDisk),
        log: Arc::new(Plain),
        reports: Arc::new(Plain),
        hosts: Arc::new(Plain),
        watcher: Arc::new(Plain),
        priority_levels: None,
        unique_name: Arc::new(|base: &str, _: &[String]| base.to_owned()),
        host_name: "computer".to_owned(),
        user_name: "dev".to_owned(),
        is_ephemeral: false,
        runtime: Handle::current(),
    });
    let global = Arc::new(databases());
    let slots = Rc::<Slots>::default();
    let timers = ManualClock::with_timers().1;
    let boards = DesktopBoards {
        repos: ProjectRepos {
            open: Rc::new(Plain),
            projects: Rc::new(TwoProjects(root.path().to_owned())),
            databases: Rc::new(databases()),
            stamps: Rc::new(SystemStamps),
            failure_log: Rc::new(Plain),
            attachment_files: Rc::new(LocalAttachmentFiles),
        },
        global: Rc::new(Arc::clone(&global)),
        settings: Rc::new(settings),
        board_settings: Rc::new(board_files),
        slots: slots.clone(),
        spawn_progress: SpawnProgress::new(timers, Rc::new(|_, _| {})),
    };
    Desk {
        boards,
        slots,
        global,
        root,
    }
}

impl Desk {
    /// A task in a column of a project, and its id.
    pub(in crate::tests) fn task(&self, project_id: &str, column_id: &str, title: &str) -> String {
        let repos = self.boards.repos.of(Some(project_id)).unwrap();
        let input = json!({ "title": title, "description": "", "swimlane_id": column_id });
        repos.tasks().create(read(&input)).unwrap().id
    }
}

/// A phone that asks about one project must get that project's board, whatever else the desktop holds.
#[tokio::test]
async fn a_phone_reads_the_board_of_the_project_it_names() {
    let desk = desk();
    let boards = &desk.boards;
    let columns = boards.columns("one").unwrap();
    let others = boards.columns("two").unwrap();
    assert_eq!(columns[0].name, "To Do");
    assert_ne!(columns[0].id, others[0].id);

    let first = desk.task("one", &columns[0].id, "First");
    let second = desk.task("one", &columns[1].id, "Second");
    let elsewhere = desk.task("two", &others[0].id, "Elsewhere");

    let titles = |project: &str, column: Option<&str>| {
        let tasks = boards.tasks(project, column).unwrap();
        let mut titles: Vec<String> = tasks.into_iter().map(|task| task.title).collect();
        titles.sort();
        titles
    };
    assert_eq!(titles("one", None), ["First", "Second"]);
    assert_eq!(titles("one", Some(&columns[1].id)), ["Second"]);
    assert_eq!(titles("two", None), ["Elsewhere"]);

    let found = boards.task("one", &second).unwrap().unwrap();
    assert_eq!(found.title, "Second");
    assert!(boards.task("one", &elsewhere).unwrap().is_none());

    // No id is no project, and it must not make a database.
    assert!(boards.columns("").is_err());

    let repos = boards.repos.of(Some("one")).unwrap();
    let moved = json!({ "taskId": first, "targetSwimlaneId": columns[2].id });
    let by_phone = json!({ "origin": "mobile" });
    repos
        .tasks()
        .move_to(&read(&moved), &read(&by_phone))
        .unwrap();
    drop(repos);
    let origin = |column: &str| boards.last_move_origin("one", &first, column).unwrap();
    assert_eq!(origin(&columns[2].id), Some(TaskMoveRecordOrigin::Mobile));
    assert_eq!(origin(&columns[3].id), None);

    let database = boards.repos.databases.get("one").unwrap();
    BacklogRepository::new(&database, &SystemStamps)
        .create(
            read(&json!({ "title": "Later" })),
            &IssueLinkServers::default(),
        )
        .unwrap();
    drop(database);
    assert_eq!(boards.backlog("one").unwrap()[0].title, "Later");
    assert!(boards.backlog("two").unwrap().is_empty());
}

/// A phone takes a task that is missing from the full view for closed, so the columns and tasks of all boards have to come.
#[tokio::test]
async fn a_phone_reads_every_board_of_a_project() {
    let desk = desk();
    let boards = &desk.boards;
    let alone = boards.boards("one").unwrap();
    assert_eq!(alone.len(), 1);
    assert_eq!(alone[0].name, None);
    let first = boards.columns("one").unwrap();

    let database = boards.repos.databases.get("one").unwrap();
    let repository = BoardRepository::new(&database, &SystemStamps);
    let bugs = repository.create("Bugfix".to_owned(), None).unwrap();
    drop(database);
    let repos = boards.repos.of(Some("one")).unwrap();
    let fixing = json!({ "name": "Fixing", "color": "#3b82f6", "board_id": bugs.id });
    let fixing = repos
        .swimlanes()
        .create(read(&fixing), SwimlanePlacement::default())
        .unwrap();
    drop(repos);

    let names: Vec<_> = (boards.boards("one").unwrap().into_iter())
        .map(|board| (board.id, board.name))
        .collect();
    assert_eq!(names[0].0, alone[0].id);
    assert_eq!(names[1], (bugs.id.clone(), Some("Bugfix".to_owned())));
    let columns = boards.columns("one").unwrap();
    assert_eq!(columns[..first.len()], first);
    assert_eq!(columns.last().unwrap().id, fixing.id);
    assert_eq!(columns.last().unwrap().board_id, bugs.id);

    desk.task("one", &first[0].id, "On the first");
    desk.task("one", &fixing.id, "On the second");
    assert_eq!(boards.tasks("one", None).unwrap().len(), 2);
}

#[tokio::test]
async fn a_page_of_done_tasks_has_as_many_as_asked_from_where_asked() {
    let desk = desk();
    let column = desk.boards.columns("one").unwrap()[0].id.clone();
    for title in ["a", "b", "c"] {
        let id = desk.task("one", &column, title);
        let repos = desk.boards.repos.of(Some("one")).unwrap();
        repos.tasks().archive(&id).unwrap();
    }
    let page = |limit, offset| {
        let page = desk.boards.archived_tasks("one", limit, offset).unwrap();
        (
            page.tasks.len(),
            serde_json::to_value(page.total_count).unwrap(),
        )
    };
    assert_eq!(page(2, 0).0, 2);
    assert_eq!(page(1, 2), (1, json!(3)));
    assert_eq!(page(2, 3).0, 0);
}

#[tokio::test]
async fn a_phone_reads_what_ran_for_a_task() {
    let desk = desk();
    let column = desk.boards.columns("one").unwrap()[0].id.clone();
    let task = desk.task("one", &column, "Ran");
    let repos = desk.boards.repos.of(Some("one")).unwrap();
    let ran = json!({
        "id": "session-1", "task_id": task, "session_type": "agent",
        "agent_session_id": "conversation-1", "command": "", "cwd": "", "status": "exited",
        "started_at": "2026-01-01T00:00:00.000Z",
    });
    repos.sessions().insert(read(&ran)).unwrap();
    drop(repos);
    let database = desk.boards.repos.databases.get("one").unwrap();
    database
        .execute("UPDATE sessions SET total_cost_usd = 1.5", [])
        .unwrap();
    drop(database);

    for id in ["session-1", "conversation-1"] {
        assert!(desk.boards.has_session("one", id).unwrap(), "{id}");
        assert!(!desk.boards.has_session("two", id).unwrap(), "{id}");
    }
    assert!(desk.boards.session_summary("one", &task).unwrap().is_some());
    assert!(
        desk.boards
            .session_summary("one", "no-task")
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_phone_reads_the_groups_the_line_and_what_starts() {
    let desk = desk();
    desk.global
        .lend(&mut |global| {
            let input = ProjectGroupCreateInput {
                name: "Work".to_owned(),
            };
            ProjectGroupRepository::new(global, &SystemStamps).create(&input)?;
            Ok(())
        })
        .unwrap();
    let groups = desk.boards.project_groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].name, "Work");
    assert_eq!(desk.boards.projects().list().unwrap().len(), 2);

    let column = desk.boards.columns("one").unwrap()[0].id.clone();
    let task = desk.task("one", &column, "Waits");
    let empty = desk.boards.queue().unwrap();
    assert!(empty.global.is_empty());
    desk.slots.0.borrow_mut().queued = vec![("one", task.clone())];
    let line = desk.boards.queue().unwrap().global;
    assert_eq!(line.len(), 1);
    assert_eq!(line[0].project_name, "Project One");
    assert_eq!(line[0].title.as_deref(), Some("Waits"));

    *desk.slots.0.borrow_mut() = Line {
        holders: vec![("one", "holds".to_owned()), ("two", "other".to_owned())],
        claims: vec![("one", "claims".to_owned())],
        queued: Vec::new(),
    };
    desk.boards
        .spawn_progress
        .emit("starts", SpawnPhase::Fetching);
    let groups = desk.boards.run_groups("one");
    assert_eq!(groups.of("holds"), RunGroup::Holding);
    assert_eq!(groups.of("claims"), RunGroup::InLine);
    assert_eq!(groups.of("starts"), RunGroup::InLine);
    assert_eq!(groups.of("other"), RunGroup::Parked);
    let starting = desk.boards.spawn_progress();
    assert_eq!(starting["starts"], "Fetching latest...");
}

/// The settings a phone is shown are the ones of the project it looks at.
#[tokio::test]
async fn a_project_has_its_own_settings_and_base_branch() {
    let desk = desk();
    // The app reads the settings of no project outside of this folder.
    let projects = desk.root.path().join("data/test-projects");
    let project = projects.join("one");
    std::fs::create_dir_all(project.join(".kangentic")).unwrap();
    let own = json!({ "git": { "defaultBaseBranch": "develop" } });
    std::fs::write(project.join(".kangentic/config.json"), own.to_string()).unwrap();
    let project = project.to_str().unwrap();
    assert_eq!(
        desk.boards.settings(project).git.default_base_branch,
        "develop"
    );
    assert_eq!(desk.boards.settings("").git.default_base_branch, "main");
    assert_eq!(desk.boards.default_base_branch(project), "develop");
    let other = projects.join("two");
    let other = other.to_str().unwrap();
    assert_eq!(desk.boards.default_base_branch(other), "main");
}
