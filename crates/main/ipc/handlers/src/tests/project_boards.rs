//! When the main window hears of the boards of all projects. The databases are real files in a folder of the test's own.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::LocalBoxFuture;
use kangentic_app_traits::{PartError, Projects};
use kangentic_config::databases::Databases;
use kangentic_config::outside::{ErrorReports, HandledReport, ReportLevel, ReportTags};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_project_boards::{
    BoardAnnouncer, BoardTasks, OnlyIf, ProjectBoardParts, ProjectBoardService,
    ProjectBoardsTracker, UnfinishedWorkflow,
};
use kangentic_shared_types::{Project, Task};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::bench::Bench;
use super::board::announcer_of;
use super::board::files::manager_and_databases;
use super::world::FakeApp;
use crate::project_boards::{AnnouncedBoards, ProjectBoardMessageParts, ProjectBoardMessages};
use kangentic_workflows::agent::agent_app::Background as _;

/// The ids of the projects, or why they cannot be read. A test can do more while they are asked for.
type Ids = Rc<RefCell<Box<dyn FnMut() -> Result<Vec<String>, String>>>>;

/// No test here makes or deletes a board.
struct NoProjects;

impl BoardTasks for NoProjects {
    fn has_agent(&self, _: &str) -> bool {
        unreachable!()
    }
    fn unfinished_workflow(
        &self,
        _: &Task,
        _: &str,
    ) -> Result<Option<UnfinishedWorkflow>, PartError> {
        unreachable!()
    }
    fn plans_on_board(&self, _: &str, _: &str) -> Result<Vec<String>, PartError> {
        unreachable!()
    }
    fn delete<'a>(
        &'a self,
        _: &'a Project,
        _: &'a str,
        _: OnlyIf<'a>,
    ) -> LocalBoxFuture<'a, Result<bool, PartError>> {
        unreachable!()
    }
    fn deleted(&self, _: &str, _: Vec<String>) {
        unreachable!()
    }
}

impl Projects for NoProjects {
    fn get(&self, _: &str) -> Result<Option<Project>, PartError> {
        unreachable!()
    }
    fn has_any(&self) -> Result<bool, PartError> {
        unreachable!()
    }
    fn current(&self) -> Option<String> {
        unreachable!()
    }
}

/// The step of each report.
#[derive(Default)]
struct Reported(Mutex<Vec<String>>);

impl ErrorReports for Reported {
    fn report(&self, _: &'static str, _: &CaughtError, tags: ReportTags, level: ReportLevel) {
        assert_eq!(level, ReportLevel::Warning);
        self.0.lock().unwrap().push(tags["step"].clone());
    }
    fn send(&self, _: HandledReport) {
        unreachable!()
    }
}

struct Sidebar {
    bench: Rc<Bench>,
    fake: Rc<FakeApp>,
    databases: Arc<Databases>,
    messages: ProjectBoardMessages,
    ids: Ids,
    /// What the main window was sent.
    sent: Rc<RefCell<Vec<Value>>>,
    reported: Arc<Reported>,
    _folder: TempDir,
}

fn both() -> Result<Vec<String>, String> {
    Ok(["one", "two"].map(str::to_owned).to_vec())
}

impl Sidebar {
    /// Two projects that are open, each with one board. Call it on a runtime.
    fn new(world: Value) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (files, databases) = manager_and_databases(folder.path());
        for project in ["one", "two"] {
            drop(databases.project(project).unwrap());
        }
        let bench = Bench::new();
        let fake = FakeApp::new(&bench, serde_json::from_value(world).unwrap());
        let ids: Ids = Rc::new(RefCell::new(Box::new(both)));
        let (asked, sent) = (ids.clone(), Rc::<RefCell<Vec<Value>>>::default());
        let (sending, reported) = (sent.clone(), Arc::<Reported>::default());
        let messages = ProjectBoardMessages::new(ProjectBoardMessageParts {
            service: ProjectBoardService::new(ProjectBoardParts {
                projects: Arc::new(NoProjects),
                databases: databases.clone(),
                files,
                announcer: Rc::new(AnnouncedBoards(announcer_of(&fake))),
                tasks: Rc::new(NoProjects),
            }),
            tracker: Rc::new(ProjectBoardsTracker::new(databases.clone())),
            project_ids: Rc::new(move || Ok((asked.borrow_mut())()?)),
            sessions: fake.clone(),
            window: fake.clone(),
            app: fake.clone(),
            send: Rc::new(move |boards| sending.borrow_mut().push(boards)),
            timers: bench.timers.clone(),
            background: bench.clone(),
            reports: reported.clone(),
        });
        Self {
            bench,
            fake,
            databases,
            messages,
            ids,
            sent,
            reported,
            _folder: folder,
        }
    }

    /// The page with this number asks for the list. It gets the answer with the next [`Bench::settle`].
    fn ask(&self, page: u32) -> Rc<RefCell<Option<Value>>> {
        let (messages, answer) = (self.messages.clone(), Rc::<RefCell<_>>::default());
        let answered = Rc::clone(&answer);
        self.bench.spawn(Box::pin(async move {
            let page = SenderPage {
                id: page,
                is_destroyed: false,
            };
            let boards = messages.list(page).await.unwrap();
            answered.replace(Some(json!(boards)));
        }));
        answer
    }

    fn list(&self, page: u32) -> Value {
        let answer = self.ask(page);
        self.bench.settle();
        answer.take().unwrap()
    }

    fn rename(&self, project: &str, name: &str) {
        let connection = self.databases.project(project).unwrap();
        connection
            .execute("UPDATE boards SET name = ?", [name])
            .unwrap();
    }

    /// Lets time pass, and takes what the window was sent: each project with the name of its board.
    fn after(&self, milliseconds: f64) -> Vec<Value> {
        self.bench.tick(milliseconds);
        self.bench.settle();
        self.sent.take().iter().map(names).collect()
    }

    fn reports(&self) -> Vec<String> {
        std::mem::take(&mut self.reported.0.lock().unwrap())
    }
}

/// A list of pairs, because the order of the projects counts.
fn names(boards: &Value) -> Value {
    let projects = boards.as_object().unwrap().iter();
    let names = projects.map(|(project, boards)| json!([project, boards["boards"][0]["name"]]));
    names.collect()
}

#[tokio::test]
async fn several_changes_are_one_push_and_a_change_that_shows_nothing_is_none() {
    let sidebar = Sidebar::new(json!({}));
    assert_eq!(
        names(&sidebar.list(1)),
        json!([["one", null], ["two", null]])
    );
    sidebar.rename("one", "First");
    sidebar.messages.boards_changed("one");
    assert!(sidebar.after(200.0).is_empty());
    sidebar.rename("two", "Second");
    sidebar.messages.boards_changed("two");
    sidebar.messages.sessions_changed();
    assert!(sidebar.after(49.0).is_empty());
    let all = json!([["one", "First"], ["two", "Second"]]);
    assert_eq!(sidebar.after(1.0), [all]);

    sidebar.messages.boards_changed("one");
    sidebar.messages.sessions_changed();
    assert!(sidebar.after(1_000.0).is_empty(), "the window has it");

    // The sidebar draws them in this order.
    *sidebar.ids.borrow_mut() = Box::new(|| {
        let mut ids = both()?;
        ids.reverse();
        Ok(ids)
    });
    sidebar.messages.sessions_changed();
    let reversed = json!([["two", "Second"], ["one", "First"]]);
    assert_eq!(sidebar.after(250.0), [reversed]);
}

/// Only the main window is told of a change. What another one read would else count as told.
#[tokio::test]
async fn a_list_that_another_window_read_is_still_news_for_the_main_one() {
    let sidebar = Sidebar::new(json!({}));
    sidebar.list(1);
    sidebar.rename("one", "First");
    sidebar.messages.boards_changed("one");
    let all = json!([["one", "First"], ["two", null]]);
    assert_eq!(names(&sidebar.list(7)), all);
    assert_eq!(sidebar.after(250.0), [all]);
}

/// Each start would else open the file of every project, for a sidebar that shows no boards.
#[tokio::test]
async fn nothing_is_read_or_sent_before_somebody_asked_for_the_list() {
    let sidebar = Sidebar::new(json!({}));
    *sidebar.ids.borrow_mut() = Box::new(|| unreachable!());
    sidebar.messages.boards_changed("one");
    sidebar.messages.sessions_changed();
    assert!(sidebar.after(1_000.0).is_empty());
    *sidebar.ids.borrow_mut() = Box::new(both);
    sidebar.list(1);
    sidebar.messages.sessions_changed();
    assert!(sidebar.after(250.0).is_empty(), "the answer had it all");
}

#[tokio::test]
async fn a_window_that_is_gone_or_an_app_that_ends_is_sent_nothing() {
    let gone = Sidebar::new(json!({ "windowGone": true }));
    gone.list(1);
    *gone.ids.borrow_mut() = Box::new(|| unreachable!());
    gone.messages.boards_changed("one");
    assert!(gone.after(250.0).is_empty());

    let ending = Sidebar::new(json!({}));
    ending.list(1);
    ending.rename("one", "First");
    ending.messages.boards_changed("one");
    // The app begins to end while the boards are read.
    let fake = ending.fake.clone();
    *ending.ids.borrow_mut() = Box::new(move || {
        fake.now_answers("shutting-down", json!(true));
        both()
    });
    assert!(ending.after(250.0).is_empty());
    *ending.ids.borrow_mut() = Box::new(|| unreachable!());
    ending.messages.sessions_changed();
    assert!(ending.after(250.0).is_empty());
}

#[tokio::test]
async fn what_cannot_be_read_is_reported_and_the_next_change_tries_again() {
    let sidebar = Sidebar::new(json!({}));
    sidebar.list(1);
    sidebar.rename("one", "First");
    sidebar.messages.boards_changed("one");
    *sidebar.ids.borrow_mut() = Box::new(|| Err("no list of projects".to_owned()));
    assert!(sidebar.after(250.0).is_empty());
    assert_eq!(sidebar.reports(), ["boards_push"]);

    // One project that cannot be read keeps its boards, and the other one is told.
    *sidebar.ids.borrow_mut() = Box::new(both);
    let rename = |sql: &str| {
        let connection = sidebar.databases.project("two").unwrap();
        connection.execute_batch(sql).unwrap();
    };
    rename("ALTER TABLE swimlanes RENAME TO away");
    sidebar.messages.boards_changed("two");
    let all = json!([["one", "First"], ["two", null]]);
    assert_eq!(sidebar.after(250.0), [all]);
    assert_eq!(sidebar.reports(), ["boards_read"]);
}

/// Both read one project, let other work go on, and then read the next.
#[tokio::test]
async fn a_list_and_a_push_at_once_both_get_everything() {
    let sidebar = Sidebar::new(json!({}));
    sidebar.list(1);
    for project in ["one", "two"] {
        sidebar.rename(project, "New");
        sidebar.messages.boards_changed(project);
    }
    let asked = sidebar.ask(7);
    let all = json!([["one", "New"], ["two", "New"]]);
    assert_eq!(sidebar.after(250.0), std::slice::from_ref(&all));
    assert_eq!(names(&asked.take().unwrap()), all);
}

/// An agent makes a board too, and the main window shows that project without having asked for it.
#[tokio::test]
async fn a_changed_board_is_told_to_all_who_follow_it_and_read_again_by_the_main_window() {
    let sidebar = Sidebar::new(json!({}));
    let announced = AnnouncedBoards(announcer_of(&sidebar.fake));
    announced.boards_changed("one", vec!["column".to_owned()]);
    let told = json!([
        ["board-changed", { "change": "swimlane-updated", "ids": ["column"], "projectId": "one" }],
        ["send", "task:changedInOtherWindow", "one"],
    ]);
    assert_eq!(json!(sidebar.bench.events()), told);

    sidebar.fake.now_answers("shutting-down", json!(true));
    announced.boards_changed("one", Vec::new());
    assert!(sidebar.bench.events().is_empty());
}
