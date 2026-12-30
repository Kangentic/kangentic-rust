//! The whole core inside this process, and what its desk answers.

use std::path::Path;
use std::time::Duration;

use kangentic_artifact_viewer::bridge::messages::{
    self, attachments, automations, backlog_attachments, board_config, config, git, project_groups,
    projects as project_messages, sessions, swimlanes, tasks as task_messages,
};
use kangentic_config::databases::DatabaseConnection;
use kangentic_core_link::{Failure, Request, Update, Window};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_ipc_helpers::app::OpenProject as _;
use kangentic_ipc_helpers::task_write_announce::SenderPage;
use kangentic_run_guard::TestBox;
use kangentic_shared_types::{ConfigPatch, Number, Swimlane, Task};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::desk::{Desk, Result};
use super::shared::BEGUN;
use super::*;
use crate::dev::IS_DEV;
use crate::messages::{AppPushes, AskFirstBoard, SentPush};
use crate::start_list::FIRST_BOARD;
use crate::startup::services;

mod account_messages_asked;
mod agents_asked;
mod artifact_messages_asked;
mod board_messages;
mod developer_asked;
mod diagnostic_messages_asked;
mod dictation_asked;
pub mod git_messages;
mod held_thread;
mod hosts_asked;
mod original;
mod panes_asked;
mod phones_asked;
mod program_asked;
mod project_messages_asked;
mod promoted_asked;
mod pull_request_messages;
mod search_messages;
mod shared_asked;
mod system_messages_asked;
mod system_told;
mod task_messages_asked;
mod tool_server_asked;
mod typing_asked;
mod waiting;
mod window_asked;
mod workflow_messages;

type Answer<T> = std::result::Result<T, Failure>;

/// SQLite takes away the `-wal` file of a database when the last connection to it closes.
fn open_databases(guard: &RunGuard) -> Vec<String> {
    let folders = [
        guard.data_dir().to_owned(),
        guard.data_dir().join("projects"),
    ];
    let files = folders
        .iter()
        .flat_map(|folder| std::fs::read_dir(folder).unwrap());
    let names = files.map(|file| file.unwrap().file_name().to_string_lossy().into_owned());
    names.filter(|name| name.ends_with("-wal")).collect()
}

/// The database of a project.
pub struct OpenedProject {
    database: DatabaseConnection,
}

impl OpenedProject {
    pub fn database(&self) -> &DatabaseConnection {
        &self.database
    }

    fn tasks(&self) -> TaskRepository<'_> {
        TaskRepository::new(&self.database, &SystemStamps)
    }
}

impl Desk {
    /// With `None`, the project that is open.
    pub fn project(&self, asked: Option<&str>) -> Result<OpenedProject> {
        let id = asked
            .map(str::to_owned)
            .or_else(|| self.open_now.id())
            .unwrap();
        let about = self.projects(|projects| projects.get_by_id(&id))?.unwrap();
        self.databases
            .paths()
            .check_project(Path::new(&about.path))?;
        let database = self.databases.project(&about.id)?;
        Ok(OpenedProject { database })
    }
}

/// A message by its JSON, as a page sends it.
fn message<R: Request>(fields: Value) -> R {
    serde_json::from_value(fields).unwrap()
}

/// What comes of work that ends. A test fails after half a minute.
async fn soon<T>(work: impl Future<Output = T>) -> T {
    let limit = Duration::from_secs(30);
    tokio::time::timeout(limit, work).await.unwrap()
}

/// Without the link: what the desk's thread does.
struct Desktop {
    guard: RunGuard,
    desk: DeskThread,
    _folder: TempDir,
}

/// As `serve` does once the board can be used.
fn start_services(desk: &DeskThread) {
    start_but(desk, "");
}

/// Starts the services but one.
fn start_but(desk: &DeskThread, left_out: &str) {
    for service in SERVICES.iter().filter(|service| service.name != left_out) {
        (service.start)(desk);
    }
}

fn start() -> Desktop {
    start_without("")
}

/// The core of a test on this computer has no agents. The process for the terminals is the app itself, and this one is a
/// test, so nobody starts it.
fn start_with_agents() -> Desktop {
    TestBox::here().unwrap();
    let (folder, guard) = data_of_a_test();
    crate::agent::may_start::asked_for::ask(&guard);
    start_in(folder, guard, services::TERMINAL_HOST)
}

fn data_of_a_test() -> (TempDir, RunGuard) {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    (folder, guard)
}

fn start_without(service: &str) -> Desktop {
    let (folder, guard) = data_of_a_test();
    start_in(folder, guard, service)
}

fn start_in(folder: TempDir, guard: RunGuard, service: &str) -> Desktop {
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    start_but(&desk, service);
    Desktop {
        guard,
        desk,
        _folder: folder,
    }
}

impl DeskThread {
    /// Gives a message to its registered handler, as the link does for a window.
    fn tell<R: Request>(
        &self,
        asked: R,
    ) -> impl Future<Output = Answer<R::Answer>> + Send + use<R> {
        let page = SenderPage {
            id: 1,
            is_destroyed: false,
        };
        self.answer(page, asked)
    }
}

impl Desktop {
    async fn send<R: Request>(&self, fields: Value) -> Answer<R::Answer> {
        self.desk.tell::<R>(message(fields)).await
    }

    async fn columns(&self) -> Vec<Swimlane> {
        self.send::<swimlanes::List>(json!({ "projectId": null }))
            .await
            .unwrap()
    }

    async fn column(&self, name: &str) -> String {
        let columns = self.columns().await;
        columns
            .into_iter()
            .find(|column| column.name == name)
            .unwrap()
            .id
    }

    async fn project_path(&self) -> String {
        let current = self
            .send::<project_messages::GetCurrent>(json!({}))
            .await
            .unwrap();
        current.unwrap().path
    }

    /// The titles in a column, from top to bottom. The finished tasks have none.
    async fn titles(&self, column: &str) -> Vec<String> {
        let id = self.column(column).await;
        let cards = self
            .send::<task_messages::List>(json!({ "swimlaneId": id }))
            .await
            .unwrap();
        let places: Vec<f64> = cards.iter().map(|task| task.position.get()).collect();
        let expected: Vec<f64> = (0..cards.len()).map(|place| place as f64).collect();
        assert_eq!(places, expected, "the places have no holes");
        cards.into_iter().map(|task| task.title).collect()
    }

    async fn create(&self, title: &str, column: &str) -> Task {
        let input =
            json!({ "title": title, "description": "", "swimlane_id": self.column(column).await });
        let asked = json!({ "input": input, "projectId": null });
        self.send::<task_messages::Create>(asked).await.unwrap()
    }

    async fn move_to(&self, task: &Task, column: &str, position: Option<u8>) {
        let mut input = json!({ "taskId": task.id, "targetSwimlaneId": self.column(column).await });
        if let Some(position) = position {
            input["targetPosition"] = json!(position);
        }
        let asked = json!({ "input": input, "projectId": null });
        self.send::<task_messages::Move>(asked).await.unwrap();
    }

    async fn finished(&self) -> Vec<Task> {
        self.send::<task_messages::ListArchived>(json!({}))
            .await
            .unwrap()
    }
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_core_whose_thread_is_gone_ends_so_that_the_window_starts_another() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claimed = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let own = desk.clone();
    let core = tokio::spawn(async move { serve(claimed, &own, "this build".to_owned()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    assert_eq!(window.request(&AskBuild {}).await.unwrap(), "this build");
    assert!(!desk.is_broken());
    desk.break_it();
    let ended = tokio::time::timeout(std::time::Duration::from_secs(10), core).await;
    ended.expect("it ends by itself").unwrap().unwrap();
    assert!(desk.is_broken());
    window.lost().await;
    drop(claim(&guard, Role::Core).unwrap());
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_window_sees_what_it_asked_for_and_the_core_ends_when_asked() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, "this build".to_owned()).await });

    let window = Window::connect(&guard, Role::Core).await.unwrap();
    assert_eq!(window.request(&AskBuild {}).await.unwrap(), "this build");
    let mut follower = window.follow::<AppPushes>().await.unwrap();
    let Update::Whole { state, .. } = follower.next().await.unwrap() else {
        panic!("the first update is the whole state");
    };
    assert_eq!(state.trouble, None);
    let columns = window
        .request(&swimlanes::List { project_id: None })
        .await
        .unwrap();
    let input = json!({ "title": "one", "description": "", "swimlane_id": columns[0].id });
    let create: task_messages::Create = message(json!({ "input": input, "projectId": null }));
    let task = window.request(&create).await.unwrap();
    assert_eq!(open_databases(&guard).len(), 2);

    // A setting that is saved is told to every window.
    let patch: config::Set = message(json!({ "config": { "theme": "light" } }));
    assert!(window.request(&patch).await.unwrap().persisted);
    let hears = async {
        loop {
            let Update::Change { change, .. } = follower.next().await.unwrap() else {
                panic!("nothing was missed");
            };
            if SentPush::read::<config::OnChanged>(&change).is_some() {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), hears)
        .await
        .unwrap();

    // Without agents there are no sessions, and a message that nobody knows is refused.
    assert!(window.request(&sessions::List {}).await.unwrap().is_empty());
    let nothing = serde_json::value::to_raw_value(&json!({})).unwrap();
    let unknown = window.ask_by_name("no:message", nothing).await.unwrap();
    let unknown = unknown.await.unwrap_err();
    assert!(
        matches!(unknown, LinkError::UnknownName { .. }),
        "{unknown}"
    );

    let delete = task_messages::Delete {
        id: task.id.clone(),
        project_id: None,
    };
    window.request(&delete).await.unwrap();

    // The core can be gone before its answer is here.
    let _ = window.request(&StopCore {}).await;
    // On a computer that is busy it was seen to take more than 5 s.
    let lost = tokio::time::timeout(Duration::from_secs(30), window.lost()).await;
    assert!(lost.is_ok());
    assert_eq!(
        open_databases(&guard),
        Vec::<String>::new(),
        "closed before it lets go"
    );
    tokio::time::timeout(Duration::from_secs(5), core)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn the_first_start_makes_a_test_project_with_the_default_columns() {
    let desktop = start();
    let current = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current.name, "Test project");
    assert!(!current.path.starts_with(r"\\?\"), "{}", current.path);
    assert!(
        desktop
            .guard
            .check_project(Path::new(&current.path))
            .is_ok()
    );
    assert!(Path::new(&current.path).is_dir());
    let names: Vec<String> = desktop
        .columns()
        .await
        .into_iter()
        .map(|column| column.name)
        .collect();
    let expected = kangentic_database::DEFAULT_SWIMLANES.map(|column| column.name);
    assert_eq!(names, expected);
    let listed = desktop
        .send::<project_messages::List>(json!({}))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, current.id);
}

#[tokio::test]
async fn a_second_start_reads_back_what_the_first_one_wrote() {
    let desktop = start();
    for number in 1..=10 {
        desktop.create(&format!("Task {number}"), "To Do").await;
    }
    let first = desktop
        .send::<task_messages::List>(json!({ "swimlaneId": null }))
        .await
        .unwrap();
    assert_eq!(first.len(), 10);
    desktop.desk.finish().await;
    assert_eq!(open_databases(&desktop.guard), Vec::<String>::new());
    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let asked = message(json!({ "swimlaneId": null }));
    let second = again.tell::<task_messages::List>(asked).await.unwrap();
    assert_eq!(second, first);
}

#[tokio::test]
async fn the_first_board_has_the_columns_of_a_file_that_changed_meanwhile() {
    let desktop = start();
    let file = desktop.team_file().await;
    desktop.desk.finish().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let id = "00000000-0000-4000-8000-000000000001";
    team["columns"][1]["id"] = json!(id);
    team["columns"][1]["name"] = json!("Thinking");
    std::fs::write(&file, team.to_string()).unwrap();

    // Before its services, which begin once the board is on the screen.
    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let asked = || again.tell::<swimlanes::List>(message(json!({ "projectId": null })));
    let shown = asked().await.unwrap();
    assert_eq!(
        (shown[1].id.as_str(), shown[1].name.as_str()),
        (id, "Thinking")
    );
    start_services(&again);
    again.ask(|_: &Desk| Ok(())).await.unwrap();
    assert_eq!(
        asked().await.unwrap(),
        shown,
        "the page keeps the columns it got"
    );
}

/// The warnings of a project's files, which come once it is open.
async fn board_warnings(core: &DeskThread, project: &str) -> Vec<String> {
    let warned = async {
        loop {
            let asked = message(json!({ "projectId": project }));
            let warnings = core
                .tell::<board_config::GetLastWarnings>(asked)
                .await
                .unwrap();
            if !warnings.is_empty() {
                break warnings;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let limit = Duration::from_secs(60);
    tokio::time::timeout(limit, warned).await.unwrap()
}

/// A column that somebody wrote by hand has no id, and gets a new one each time the file is applied.
#[tokio::test]
async fn a_file_that_the_first_board_applied_is_not_applied_again() {
    let desktop = start();
    let file = desktop.team_file().await;
    desktop.desk.finish().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let by_hand = json!({ "name": "By hand", "planExitTarget": "Nowhere" });
    team["columns"].as_array_mut().unwrap().insert(1, by_hand);
    std::fs::write(&file, team.to_string()).unwrap();

    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let asked = || again.tell::<swimlanes::List>(message(json!({ "projectId": null })));
    let shown = asked().await.unwrap();
    assert_eq!(shown[1].name, "By hand");
    start_services(&again);
    let project = again.ask(|desk: &Desk| Ok(desk.open_now.id().unwrap()));
    let warnings = board_warnings(&again, &project.await.unwrap()).await;
    assert_eq!(
        asked().await.unwrap(),
        shown,
        "the page keeps the columns it got"
    );
    assert_eq!(
        warnings,
        ["planExitTarget references unknown column \"Nowhere\". Cleared."]
    );
}

#[tokio::test]
async fn a_file_that_changes_after_the_first_board_is_applied_when_the_project_opens() {
    let desktop = start();
    let file = desktop.team_file().await;
    desktop.desk.finish().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();

    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let asked = || again.tell::<swimlanes::List>(message(json!({ "projectId": null })));
    assert_eq!(asked().await.unwrap()[1].name, "Planning");
    team["columns"][1]["name"] = json!("Thinking");
    team["columns"][1]["planExitTarget"] = json!("Nowhere");
    std::fs::write(&file, team.to_string()).unwrap();
    start_services(&again);
    let project = again.ask(|desk: &Desk| Ok(desk.open_now.id().unwrap()));
    board_warnings(&again, &project.await.unwrap()).await;
    assert_eq!(asked().await.unwrap()[1].name, "Thinking");
}

#[tokio::test]
async fn a_move_takes_its_place_and_the_others_close_up() {
    let desktop = start();
    let one = desktop.create("one", "To Do").await;
    let two = desktop.create("two", "To Do").await;
    desktop.create("three", "To Do").await;
    desktop.move_to(&one, "Planning", None).await;
    desktop.move_to(&two, "Planning", Some(0)).await;
    assert_eq!(desktop.titles("Planning").await, ["two", "one"]);
    assert_eq!(desktop.titles("To Do").await, ["three"]);
}

#[tokio::test]
async fn a_move_in_its_own_column_changes_the_order() {
    let desktop = start();
    let one = desktop.create("one", "To Do").await;
    desktop.create("two", "To Do").await;
    let three = desktop.create("three", "To Do").await;
    desktop.move_to(&one, "To Do", Some(1)).await;
    assert_eq!(desktop.titles("To Do").await, ["two", "one", "three"]);
    desktop.move_to(&three, "To Do", Some(0)).await;
    assert_eq!(desktop.titles("To Do").await, ["three", "two", "one"]);
}

#[tokio::test]
async fn a_task_moved_to_done_is_finished_and_comes_back_where_it_was_dropped() {
    let desktop = start();
    let one = desktop.create("one", "Planning").await;
    desktop.create("two", "Planning").await;
    desktop.move_to(&one, "Done", None).await;
    assert!(
        desktop.titles("Done").await.is_empty(),
        "a finished task is no card"
    );
    assert_eq!(desktop.finished().await.len(), 1);
    let preview = desktop
        .send::<task_messages::ListArchivedPreview>(json!({ "limit": 5 }))
        .await;
    assert_eq!(preview.unwrap().tasks.len(), 1);

    let planning = desktop.column("Planning").await;
    let input = json!({ "id": one.id, "targetSwimlaneId": planning, "position": 0 });
    let asked = json!({ "input": input, "projectId": null });
    let back = desktop
        .send::<task_messages::Unarchive>(asked)
        .await
        .unwrap();
    assert_eq!(back.archived_at, None);
    assert_eq!(desktop.titles("Planning").await, ["one", "two"]);

    desktop.move_to(&one, "Done", None).await;
    let asked = json!({ "ids": [one.id], "targetSwimlaneId": planning, "projectId": null });
    desktop
        .send::<task_messages::BulkUnarchive>(asked)
        .await
        .unwrap();
    assert_eq!(desktop.titles("Planning").await, ["two", "one"]);

    // A move finishes it no more as well.
    desktop.move_to(&one, "Done", None).await;
    desktop.move_to(&one, "Planning", Some(0)).await;
    assert_eq!(desktop.titles("Planning").await, ["one", "two"]);
    assert!(desktop.finished().await.is_empty());
}

#[tokio::test]
async fn an_edit_and_a_delete_are_saved() {
    let desktop = start();
    let one = desktop.create("one", "To Do").await;
    let two = desktop.create("two", "To Do").await;
    let three = desktop.create("three", "To Do").await;
    let input = json!({ "id": one.id, "title": "uno", "description": "first" });
    let asked = json!({ "input": input, "projectId": null });
    let changed = desktop.send::<task_messages::Update>(asked).await.unwrap();
    assert_eq!(
        (changed.title.as_str(), changed.description.as_str()),
        ("uno", "first")
    );
    let asked = json!({ "id": two.id, "projectId": null });
    desktop.send::<task_messages::Delete>(asked).await.unwrap();
    assert_eq!(desktop.titles("To Do").await, ["uno", "three"]);

    let asked = json!({ "ids": [one.id, three.id], "projectId": null });
    let done = desktop
        .send::<task_messages::BulkDelete>(asked)
        .await
        .unwrap();
    assert_eq!((done.deleted, done.failures.len()), (Number::new(2.0), 0));
    assert!(desktop.titles("To Do").await.is_empty());
}

#[tokio::test]
async fn the_view_of_a_task_is_kept() {
    let desktop = start();
    let one = desktop.create("one", "To Do").await;
    let asked = json!({ "taskId": one.id, "state": {}, "projectId": null });
    desktop
        .send::<task_messages::SetDetailViewState>(asked)
        .await
        .unwrap();
    let listed = desktop
        .send::<task_messages::List>(json!({ "swimlaneId": null }))
        .await
        .unwrap();
    assert!(listed[0].detail_view_state.is_some());
}

#[tokio::test]
async fn refuses_a_description_that_is_too_long_and_a_project_nobody_knows() {
    let desktop = start();
    let column = desktop.column("To Do").await;
    let input = |description: String, project: Option<&str>| {
        let input = json!({ "title": "x", "description": description, "swimlane_id": column });
        json!({ "input": input, "projectId": project })
    };
    let refused = desktop
        .send::<task_messages::Create>(input("x".repeat(27_501), None))
        .await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.name, "RefusalError");
    assert!(
        refused
            .message
            .contains("over the 27500 character limit by 1"),
        "{refused}"
    );
    let refused = desktop
        .send::<task_messages::Create>(input(String::new(), Some("other")))
        .await;
    assert_eq!(refused.unwrap_err().message, "No project is currently open");
    assert!(desktop.titles("To Do").await.is_empty());

    // One that is too long already may get shorter, and not longer.
    let one = desktop.create("one", "To Do").await;
    let id = one.id.clone();
    let lengthen = move |desk: &Desk| {
        let project = desk.project(None)?;
        let long = "x".repeat(28_000);
        let sql = "UPDATE tasks SET description = ? WHERE id = ?";
        project.database().execute(sql, [&long, &id]).unwrap();
        Ok(())
    };
    desktop.desk.ask(lengthen).await.unwrap();
    for (length, is_taken) in [(28_001, false), (27_900, true)] {
        let input = json!({ "id": one.id, "description": "x".repeat(length) });
        let asked = json!({ "input": input, "projectId": null });
        let answer = desktop.send::<task_messages::Update>(asked).await;
        assert_eq!(answer.is_ok(), is_taken, "{length}");
    }
}

#[tokio::test]
async fn a_project_outside_the_test_folder_is_not_opened() {
    let desktop = start();
    let elsewhere = tempfile::tempdir().unwrap();
    let path = elsewhere.path().display().to_string();
    let current = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap();
    let id = current.id.clone();
    let moved = move |desk: &Desk| desk.projects(|projects| projects.update_path(&id, &path));
    desktop.desk.ask(moved).await.unwrap();
    // Neither the one that is open, nor one that a page opens.
    let listed = desktop
        .send::<task_messages::List>(json!({ "swimlaneId": null }))
        .await;
    let opened = desktop
        .send::<project_messages::Open>(json!({ "id": current.id }))
        .await;
    for refused in [listed.unwrap_err(), opened.unwrap_err()] {
        assert!(
            refused.message.contains("is not a project inside"),
            "{refused}"
        );
    }
    desktop.desk.finish().await;

    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    assert!(
        again
            .pushes
            .state()
            .read(|started| started.trouble.is_some())
    );
    let asked = message(json!({}));
    let current = again
        .tell::<project_messages::GetCurrent>(asked)
        .await
        .unwrap();
    assert_eq!(current, None);
    assert!(
        std::fs::read_dir(elsewhere.path())
            .unwrap()
            .next()
            .is_none()
    );
}

#[tokio::test]
async fn a_change_of_the_columns_is_written_to_the_boards_file() {
    let desktop = start();
    let input = json!({ "name": "Checking" });
    let made = desktop
        .send::<swimlanes::Create>(json!({ "input": input, "projectId": null }))
        .await;
    let made = made.unwrap();
    let input = json!({ "id": made.id, "name": "Checked" });
    let asked = json!({ "input": input, "projectId": null });
    desktop.send::<swimlanes::Update>(asked).await.unwrap();
    let mut ids: Vec<String> = desktop
        .columns()
        .await
        .into_iter()
        .map(|column| column.id)
        .collect();
    ids.swap(1, 2);
    let asked = json!({ "ids": ids, "projectId": null });
    desktop.send::<swimlanes::Reorder>(asked).await.unwrap();
    let order: Vec<String> = desktop
        .columns()
        .await
        .into_iter()
        .map(|column| column.id)
        .collect();
    assert_eq!(order, ids);

    let file = Path::new(&desktop.project_path().await).join("kangentic.json");
    let written = async {
        loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if text.contains("\"Checked\"") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), written)
        .await
        .unwrap();

    let refused = desktop
        .send::<swimlanes::Reorder>(json!({ "ids": ids, "projectId": "other" }))
        .await;
    let why = "Another project was opened before this column change was saved";
    assert_eq!(refused.unwrap_err().message, why);
    desktop
        .send::<swimlanes::Delete>(json!({ "id": made.id, "projectId": null }))
        .await
        .unwrap();
    assert_eq!(desktop.columns().await.len(), ids.len() - 1);
}

#[tokio::test]
async fn a_file_somebody_changed_is_told_and_applied() {
    let desktop = start();
    let file = desktop.team_file().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    team["columns"][1]["name"] = json!("Thinking");
    std::fs::write(&file, team.to_string()).unwrap();
    let project = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap()
        .id;
    let warnings = desktop
        .send::<board_config::Apply>(json!({ "projectId": project }))
        .await
        .unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    let names: Vec<String> = desktop
        .columns()
        .await
        .into_iter()
        .map(|column| column.name)
        .collect();
    assert_eq!(names[1], "Thinking");
}

#[tokio::test]
async fn automations_and_files_of_a_task_are_kept() {
    let desktop = start();
    let column = desktop.column("Planning").await;
    let asked = json!({ "swimlaneId": column, "rows": [], "projectId": null });
    let kept = desktop
        .send::<automations::ReplaceForColumn>(asked)
        .await
        .unwrap();
    assert!(kept.is_empty());
    let all: Vec<_> = desktop
        .send::<automations::List>(json!({ "projectId": null }))
        .await
        .unwrap();
    assert!(
        all.iter()
            .all(|automation| automation.swimlane_id != column)
    );
    let unknown: automations::List = message(json!({ "projectId": "other" }));
    let none = desktop.desk.tell::<automations::List>(unknown).await;
    assert!(none.unwrap().is_empty(), "a project nobody knows has none");

    let one = desktop.create("one", "To Do").await;
    let file = json!({ "task_id": one.id, "filename": "a.txt", "data": "YWJj", "media_type": "text/plain" });
    let added = desktop
        .send::<attachments::Add>(json!({ "input": file }))
        .await
        .unwrap();
    let asked: attachments::GetDataUrl = message(json!({ "id": added.id }));
    let url = desktop.desk.tell::<attachments::GetDataUrl>(asked).await;
    assert_eq!(url.unwrap(), "data:text/plain;base64,YWJj");
    let big = json!({ "task_id": one.id, "filename": "b", "data": "A".repeat(14_000_000), "media_type": "x/y" });
    let refused = desktop
        .send::<attachments::Add>(json!({ "input": big }))
        .await;
    assert_eq!(
        refused.unwrap_err().message,
        "Attachment exceeds 10MB limit (10.0MB)"
    );
    desktop
        .send::<attachments::Remove>(json!({ "id": added.id }))
        .await
        .unwrap();
    let left = desktop
        .send::<attachments::List>(json!({ "taskId": one.id }))
        .await;
    assert!(left.unwrap().is_empty());

    // The dialog's files come with the new task.
    let pending = json!([{ "filename": "a.txt", "data": "YWJj", "media_type": "text/plain" }]);
    let input = json!({
        "title": "two", "description": "", "swimlane_id": desktop.column("To Do").await,
        "pendingAttachments": pending,
    });
    let two = desktop
        .send::<task_messages::Create>(json!({ "input": input, "projectId": null }))
        .await;
    let two = two.unwrap();
    assert_eq!(two.attachment_count, Number::new(1.0));
}

#[tokio::test]
async fn settings_are_kept_and_a_projects_own_come_before_them() {
    let desktop = start();
    let patch = |theme: &str| json!({ "config": { "theme": theme } });
    assert!(
        desktop
            .send::<config::Set>(patch("light"))
            .await
            .unwrap()
            .persisted
    );
    let theme = |config: kangentic_shared_types::AppConfig| {
        serde_json::to_value(config).unwrap()["theme"].clone()
    };
    let global = desktop.send::<config::GetGlobal>(json!({})).await.unwrap();
    assert_eq!(theme(global), json!("light"));
    let unknown = desktop
        .send::<config::Get>(json!({ "projectId": "other" }))
        .await;
    assert_eq!(unknown.unwrap_err().message, "Unknown project");

    let overrides = json!({ "overrides": { "git": { "worktreesEnabled": false } } });
    assert!(
        desktop
            .send::<config::SetProjectOverrides>(overrides)
            .await
            .unwrap()
            .persisted
    );
    let kept = desktop
        .send::<config::GetProjectOverrides>(json!({}))
        .await
        .unwrap();
    let ConfigPatch(kept) = kept.unwrap();
    assert_eq!(kept["git"]["worktreesEnabled"], json!(false));
    let own = desktop
        .send::<config::Get>(json!({ "projectId": null }))
        .await
        .unwrap();
    assert!(!own.git.worktrees_enabled);
    let path = desktop.project_path().await;
    let by_path = json!({ "projectPath": path });
    let read = desktop
        .send::<config::GetProjectOverridesByPath>(by_path)
        .await
        .unwrap();
    assert_eq!(read, Some(ConfigPatch(kept)));
    let nobody = Path::new(&path).with_file_name("nobody");
    let refused = desktop
        .send::<config::GetProjectOverridesByPath>(
            json!({ "projectPath": nobody.display().to_string() }),
        )
        .await;
    assert_eq!(refused.unwrap_err().message, "Unknown project path");
    let partial = json!({ "partial": { "git": { "autoCleanup": false } } });
    let written = desktop
        .send::<config::SyncDefaultToProjects>(partial)
        .await
        .unwrap();
    assert_eq!(written, Number::new(1.0));
    let own = desktop
        .send::<config::Get>(json!({ "projectId": null }))
        .await
        .unwrap();
    assert!(!own.git.worktrees_enabled && !own.git.auto_cleanup);
}

#[tokio::test]
async fn the_boards_file_keeps_shortcuts_and_the_base_branch() {
    let desktop = start();
    let shortcut = json!({ "id": "s", "label": "Editor", "icon": "code", "command": "code ." });
    let asked = json!({ "actions": [shortcut], "target": "team" });
    desktop
        .send::<board_config::SetShortcuts>(asked)
        .await
        .unwrap();
    let kept = desktop
        .send::<board_config::GetShortcuts>(json!({}))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&kept[0]).unwrap()["label"],
        json!("Editor")
    );
    desktop
        .send::<board_config::SetDefaultBaseBranch>(json!({ "branch": "trunk" }))
        .await
        .unwrap();
    let config = desktop
        .send::<config::Get>(json!({ "projectId": null }))
        .await
        .unwrap();
    assert_eq!(config.git.default_base_branch, "trunk");
    let profiles: board_config::GetBoardProfiles = message(json!({ "projectId": null }));
    let profiles = desktop
        .desk
        .tell::<board_config::GetBoardProfiles>(profiles)
        .await;
    assert!(profiles.unwrap().is_empty());
}

#[tokio::test]
async fn the_backlog_and_the_labels_are_kept() {
    let desktop = start();
    let pending = json!([{ "filename": "a.txt", "data": "YWJj", "media_type": "text/plain" }]);
    let input = json!({ "title": "later", "labels": ["old"], "pendingAttachments": pending });
    let item = desktop
        .send::<messages::backlog::Create>(json!({ "input": input }))
        .await
        .unwrap();
    assert_eq!(item.attachment_count, Number::new(1.0));
    let input = json!({ "id": item.id, "title": "sooner" });
    let item = desktop
        .send::<messages::backlog::Update>(json!({ "input": input }))
        .await
        .unwrap();
    assert_eq!(item.title, "sooner");
    let names = json!({ "oldName": "old", "newName": "new" });
    assert_eq!(
        desktop
            .send::<messages::backlog::RenameLabel>(names)
            .await
            .unwrap(),
        Number::new(1.0)
    );
    let listed = desktop
        .send::<messages::backlog::List>(json!({}))
        .await
        .unwrap();
    assert_eq!(listed[0].labels, ["new"]);
    desktop
        .send::<messages::backlog::Delete>(json!({ "id": item.id }))
        .await
        .unwrap();
    assert!(
        desktop
            .send::<messages::backlog::List>(json!({}))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn an_item_goes_to_the_board_and_back_with_its_file_and_labels() {
    let desktop = start();
    let pending = json!([{ "filename": "a.txt", "data": "YWJj", "media_type": "text/plain" }]);
    let input = json!({ "title": "later", "description": "why", "labels": ["one"], "priority": 3,
        "pendingAttachments": pending });
    let item = desktop
        .send::<messages::backlog::Create>(json!({ "input": input }))
        .await
        .unwrap();
    let column = desktop.column("To Do").await;
    let input = json!({ "backlogTaskIds": [item.id, "nobody"], "targetSwimlaneId": column });
    let promoted = desktop
        .send::<messages::backlog::Promote>(json!({ "input": input }))
        .await
        .unwrap();
    let [task] = promoted.as_slice() else {
        panic!("one item was there: {promoted:?}");
    };
    assert_eq!(
        (task.title.as_str(), task.description.as_str()),
        ("later", "why")
    );
    assert_eq!(
        (task.priority, &task.labels),
        (Number::new(3.0), &vec!["one".to_owned()])
    );
    assert_eq!(task.swimlane_id, column);
    let files = desktop
        .send::<attachments::List>(json!({ "taskId": task.id }))
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&files[0].file_path).unwrap(), "abc");
    assert!(
        desktop
            .send::<messages::backlog::List>(json!({}))
            .await
            .unwrap()
            .is_empty()
    );

    let input = json!({ "taskId": task.id, "priority": 1 });
    let asked = json!({ "input": input, "projectId": null });
    let back = desktop
        .send::<messages::backlog::Demote>(asked)
        .await
        .unwrap();
    assert_eq!(
        (back.title.as_str(), back.priority),
        ("later", Number::new(1.0))
    );
    assert_eq!(
        (back.attachment_count, back.labels),
        (Number::new(1.0), vec!["one".to_owned()])
    );
    assert!(!Path::new(&files[0].file_path).exists());
    let files = desktop
        .send::<backlog_attachments::List>(json!({ "backlogTaskId": back.id }))
        .await
        .unwrap();
    let file = json!({ "id": files[0].id });
    let address = desktop
        .send::<backlog_attachments::GetDataUrl>(file.clone())
        .await;
    assert_eq!(address.unwrap(), "data:text/plain;base64,YWJj");
    desktop
        .send::<backlog_attachments::Remove>(file)
        .await
        .unwrap();
    let listed = desktop
        .send::<messages::backlog::List>(json!({}))
        .await
        .unwrap();
    assert_eq!(listed[0].attachment_count, Number::ZERO);
    let gone = json!({ "input": { "taskId": task.id }, "projectId": null });
    let refused = desktop
        .send::<messages::backlog::Demote>(gone)
        .await
        .unwrap_err();
    assert_eq!(refused.message, format!("Task {} not found", task.id));
}

#[tokio::test]
async fn new_priority_levels_reach_the_items_and_the_tasks() {
    let desktop = start();
    let input = json!({ "title": "later", "priority": 4 });
    desktop
        .send::<messages::backlog::Create>(json!({ "input": input }))
        .await
        .unwrap();
    let column = desktop.column("To Do").await;
    for priority in [2, 4] {
        let input = json!({ "title": "now", "description": "", "swimlane_id": column, "priority": priority });
        let asked = json!({ "input": input, "projectId": null });
        desktop.send::<task_messages::Create>(asked).await.unwrap();
    }
    let mapping = json!({ "mapping": { "2": 0, "3": 2, "4": 3 } });
    let changed = desktop
        .send::<messages::backlog::RemapPriorities>(mapping)
        .await;
    assert_eq!(changed.unwrap(), Number::new(3.0));
    let listed = desktop
        .send::<messages::backlog::List>(json!({}))
        .await
        .unwrap();
    assert_eq!(listed[0].priority, Number::new(3.0));
    let kept = desktop
        .send::<task_messages::List>(json!({ "swimlaneId": column, "projectId": null }))
        .await
        .unwrap();
    let levels: Vec<Number> = kept.iter().map(|task| task.priority).collect();
    assert_eq!(levels, [Number::ZERO, Number::new(3.0)]);
}

#[tokio::test]
async fn a_link_to_an_issue_is_stored_in_its_one_form() {
    let desktop = start();
    let one = desktop.create("one", "To Do").await;
    let link = json!({ "tracker": "github_issues", "issue_id": "7", "display_id": "#7", "repository": "o/r",
        "url": "https://github.com/o/r/issues/7?x=1", "title": "Seven" });
    let changes = |changes: Value| json!({ "input": { "id": one.id, "issueLinkChanges": changes }, "projectId": null });
    let linked = desktop
        .send::<task_messages::Update>(changes(json!({ "add": [link] })))
        .await
        .unwrap();
    let url = "https://github.com/o/r/issues/7";
    assert_eq!(linked.issue_links[0].url, url);
    let freed = desktop
        .send::<task_messages::Update>(changes(json!({ "remove": [url] })))
        .await
        .unwrap();
    assert!(freed.issue_links.is_empty());
}

#[tokio::test]
async fn groups_hold_projects() {
    let desktop = start();
    let input = json!({ "input": { "name": "Work" } });
    let group = desktop.send::<project_groups::Create>(input).await.unwrap();
    let project = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap()
        .id;
    let asked = json!({ "projectId": project, "groupId": group.id });
    desktop
        .send::<project_messages::SetGroup>(asked)
        .await
        .unwrap();
    let current = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current.group_id.as_deref(), Some(group.id.as_str()));
    let asked = json!({ "id": project, "name": "Renamed" });
    assert_eq!(
        desktop
            .send::<project_messages::Rename>(asked)
            .await
            .unwrap()
            .name,
        "Renamed"
    );
}

/// A file of the original.
fn repository_file(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// The names after `before` in a source, up to the first character that is in no name.
fn names_after<'a>(source: &'a str, before: &'a str) -> impl Iterator<Item = &'a str> {
    source.split(before).skip(1).map(|rest| {
        let end = rest.find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_');
        &rest[..end.unwrap_or(rest.len())]
    })
}

/// The messages of the original that `desk` has no answer for, without those that have a reason.
async fn unanswered(desk: &DeskThread) -> Vec<String> {
    let preload = repository_file("src/preload/preload.ts");
    let channels = repository_file("src/shared/ipc-channels.ts");
    let channel_of = |name: &str| {
        let line = channels
            .lines()
            .find_map(|line| line.trim().strip_prefix(&format!("{name}: '")));
        line.and_then(|rest| rest.split_once('\''))
            .unwrap_or_else(|| panic!("{name}"))
            .0
            .to_owned()
    };
    let calls = [
        "ipcRenderer.invoke(IPC.",
        "ipcRenderer.send(IPC.",
        "ipcRenderer.sendSync(IPC.",
    ];
    let sent = calls
        .iter()
        .flat_map(|call| names_after(&preload, call))
        .map(channel_of);
    let sent: std::collections::BTreeSet<String> = sent.collect();
    assert!(sent.len() > 400, "{}", sent.len());
    let answered = desk.answered().await;
    let is_missing = |name: &String| {
        !answered.contains(&name.as_str())
            && !WITH_A_REASON.iter().any(|with| name.starts_with(with))
    };
    sent.into_iter().filter(is_missing).collect()
}

/// The window has a line of its own to the terminals, so nobody asks the core for one.
/// The original answers those with `dev:` in a preview only, and so does the port.
const WITH_A_REASON: [&str; 2] = ["dev:", "pty:portRequest"];

#[tokio::test]
async fn every_message_that_the_original_sends_is_answered() {
    // Without agents there are no sessions, and no phone or host that could reach one.
    let of_agents = [
        "mobile:",
        "ssh:",
        "session:",
        "commandTerminal",
        "workflow:agent",
        "workflow:resume",
        "workflow:start",
    ];
    let mut missing = unanswered(&start().desk).await;
    missing.retain(|name| !of_agents.iter().any(|of| name.starts_with(of)));
    // The original answers this one only in a build for developers.
    let expected: &[&str] = if IS_DEV { &[] } else { &["app:restart"] };
    assert_eq!(missing, expected);
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_core_with_agents_answers_the_messages_of_sessions_too() {
    let missing = unanswered(&start_with_agents().desk).await;
    let expected: &[&str] = if IS_DEV { &[] } else { &["app:restart"] };
    assert_eq!(missing, expected);
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn the_first_boards_message_has_the_answer_to_each_question_on_the_list() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, "this build".to_owned()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    // A push, beside those of the project that was opened.
    let changed = message::<config::Set>(json!({ "config": { "theme": "light" } }));
    window.request(&changed).await.unwrap();

    let first = window.request(&AskFirstBoard {}).await.unwrap();
    let names: Vec<&str> = first
        .answers
        .iter()
        .map(|ready| ready.name.as_str())
        .collect();
    assert_eq!(names, FIRST_BOARD);
    for ready in &first.answers {
        let params = serde_json::value::to_raw_value(&ready.params).unwrap();
        let asked = window.ask_by_name(&ready.name, params).await.unwrap();
        let alone = asked.await.unwrap();
        assert_eq!(alone.get(), ready.answer.get(), "{}", ready.name);
    }
    let mut follower = window.follow::<AppPushes>().await.unwrap();
    let Update::Whole { revision, .. } = follower.next().await.unwrap() else {
        panic!("the whole state comes first");
    };
    assert!(revision > 0);
    assert_eq!(first.pushes, revision);

    window.request(&StopCore {}).await.unwrap();
    core.await.unwrap().unwrap();
}

/// Shows work that a library or another crate starts, which no look at the core's own files finds.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_core_that_waits_for_its_board_runs_only_what_is_listed() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let asks = desk.clone();
    let core = tokio::spawn(async move { serve(claim, &desk, "this build".to_owned()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    window.request(&AskFirstBoard {}).await.unwrap();
    // This test's own core and its window's link. In the core two for that window, the wait for the board, and the search's wait for a timer, of which none is set yet.
    // The thread of the handlers has work of its own: nine that wait for other threads, two of them for the accounts, one
    // for what agents show, one for how the windows stand, one for the files that are watched, and four for the
    // Browser panes, their popups and the monitor's list of them.
    let begun = asks.ask(|_: &Desk| Ok(BEGUN.get())).await.unwrap();
    assert_eq!(
        begun, 9,
        "what a handler leaves for later begins after the board"
    );
    let expected = 6;
    assert_eq!(
        Handle::current().metrics().num_alive_tasks(),
        expected,
        "a service starts from `SERVICES`, after the board (.claude/rules/rust-start.md)"
    );

    // Sooner than the wait would end by itself. The last of the services writes its address for the project's agents.
    let project = window
        .request(&project_messages::GetCurrent {})
        .await
        .unwrap()
        .unwrap();
    let address = Path::new(&project.path)
        .join(".kangentic")
        .join("mcp-config.json");
    assert!(!address.exists());
    window.request(&BoardCanBeUsed {}).await.unwrap();
    let waited = async {
        while !address.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let limit = Duration::from_secs(3);
    tokio::time::timeout(limit, waited)
        .await
        .expect("the core hears that the board can be used");

    window.request(&StopCore {}).await.unwrap();
    core.await.unwrap().unwrap();
}
