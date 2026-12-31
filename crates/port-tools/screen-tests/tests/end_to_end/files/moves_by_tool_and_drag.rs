//! A task that a person paused stays paused, one task never has two agents, and no agent ends the work of another one.
//!
//! A person loses work when a task they paused starts by itself, when two opens at once start two agents, or when an agent moves a task
//! whose own agent is still at work. The monitor shows the tasks of all projects. If its menu acted on the open project in place of the
//! row's own, the wrong task would go.
use std::fs;

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::board::{
    column_id, column_of, create_project, create_task, dismiss_onboarding, done_column,
    is_archived, move_task, project_id, task_id, wait_for_board,
};
use crate::expect::poll;
use crate::folders::{Data, Project};
use crate::locator::Find;
use crate::page::Page;
use crate::processes::is_running;
use crate::program::{App, Start};
use crate::recorder::{Launch, Recorder};
use crate::runner::File;
use crate::sessions::{sessions_of, suspend, wait_for_task_session};
use crate::steps::set_timeout;
use crate::tools::{Answer, Caller};

pub const FILE: File = File::free(&[
    (
        "opening a task lifts an idle pause and not one the person made, and two opens at once start one agent",
        opens_paused_tasks,
    ),
    (
        "a move by an agent does what a drag does, and is refused where it would end another agent",
        moves_by_an_agent,
    ),
    (
        "a row of the monitor acts on its own project while another one is open",
        acts_on_the_project_of_the_row,
    ),
]);

/// The program with one project, and an agent that writes down its starts and stays. The fields end in this order.
struct Run {
    page: Page,
    app: App,
    project: Project,
    data: Data,
    agent: Recorder,
    name: &'static str,
}

impl Run {
    #[track_caller]
    fn start(name: &'static str) -> Self {
        let data = Data::new(name);
        let project = Project::new(name);
        let agent = Recorder::new(&data, "claude", true);
        data.write_settings(&json!({
            "agent": { "cliPaths": { "claude": agent.program }, "maxConcurrentSessions": 6 },
            "git": { "worktreesEnabled": false },
            "skipDeleteConfirm": true,
        }));
        // The mock writes a conversation there, as Claude does. An agent that is paused without one has nothing to go on with.
        let how = Start {
            environment: &[("MOCK_CLAUDE_TRANSCRIPT_FOLDER", name)],
            ..Start::default()
        };
        let app = App::start_with(&data, &how);
        create_project(&app, &project);
        Self {
            page: app.page(),
            app,
            project,
            data,
            agent,
            name,
        }
    }

    /// The starts of an agent that works on a task. The program also starts it to ask for its version.
    fn launches(&self) -> Vec<Launch> {
        let mut launches = self.agent.launches();
        launches.retain(|launch| {
            let mut words = launch.args.iter();
            words.any(|word| word == "--session-id" || word == "--resume")
        });
        launches
    }

    /// How many conversations the agents have on disk.
    fn conversations(&self) -> usize {
        let folder = self.data.path().join("claude-home/projects");
        fs::read_dir(folder.join(self.name)).map_or(0, Iterator::count)
    }

    /// Makes a task in Planning, and waits until its session runs.
    #[track_caller]
    fn task_in_planning(&self, title: &str) -> String {
        let page = &self.page;
        create_task(page, title, "Stays as the person left it");
        let task = task_id(page, title);
        move_task(page, &task, &column_id(page, "Planning"));
        wait_for_task_session(page, &task, 30_000);
        task
    }

    /// Makes a pause one of the program's own, as it does after an agent was idle for long. To wait for that takes minutes.
    #[track_caller]
    fn mark_paused_by_itself(&self, task: &str) {
        let name = format!("{}.db", project_id(&self.page));
        let database = Connection::open(self.data.path().join("projects").join(name));
        let changed = database.expect("the project's database").execute(
            "UPDATE sessions SET suspended_by = 'auto' WHERE task_id = ?1 AND status = 'suspended'",
            [task],
        );
        assert!(changed.expect("a change of the sessions") > 0);
    }
}

/// The sessions of a task that run.
fn running_of(page: &Page, task: &str) -> Vec<String> {
    let rows = sessions_of(page, task).into_iter();
    rows.filter(|row| row.status == "running")
        .map(|row| row.id)
        .collect()
}

/// Pauses a task as its button does.
#[track_caller]
fn pause_task(page: &Page, task: &str) {
    suspend(page, task);
    poll(|| running_of(page, task).len())
        .timeout(30_000)
        .to_be(0);
}

/// Opens a task as its window does, this many times at once, and waits until the program has decided about each.
#[track_caller]
fn open_task(page: &Page, task: &str, times: usize) {
    page.evaluate_with(
        "async ({ id, project, times }) => {
          const open = () => window.electronAPI.sessions.resumeOnOpen(id, project);
          await Promise.all(Array.from({ length: times }, open));
        }",
        json!({ "id": task, "project": project_id(page), "times": times }),
    );
}

fn opens_paused_tasks() {
    set_timeout(150_000);
    let run = Run::start("moves-paused-open");
    let page = &run.page;
    let title = "Paused work";
    let task = run.task_in_planning(title);
    // The session runs before its agent does.
    poll(|| run.conversations()).timeout(30_000).to_be(1);

    // A pause that the person made stays. The program answers once it has decided, so a start would be there by then.
    pause_task(page, &task);
    open_task(page, &task, 1);
    assert_eq!(running_of(page, &task).len(), 0);
    assert_eq!(run.launches().len(), 1);

    run.mark_paused_by_itself(&task);
    open_task(page, &task, 2);
    wait_for_task_session(page, &task, 30_000);
    poll(|| run.launches().len()).to_be(2);
    assert!(run.launches()[1].args.iter().any(|word| word == "--resume"));

    // A click on the card is such an open.
    pause_task(page, &task);
    run.mark_paused_by_itself(&task);
    page.reload();
    dismiss_onboarding(page);
    wait_for_board(page);
    assert_eq!(run.launches().len(), 2);
    page.locator("[data-swimlane-name=\"Planning\"]")
        .get_by_text(title)
        .first()
        .click();
    wait_for_task_session(page, &task, 30_000);
    poll(|| run.launches().len()).to_be(3);
    assert_eq!(running_of(page, &task).len(), 1);
}

#[derive(Deserialize)]
struct Column {
    id: String,
    name: String,
    role: Option<String>,
}

fn columns(page: &Page) -> Vec<Column> {
    page.read("() => window.electronAPI.swimlanes.list()", Value::Null)
}

/// The number on a task's card, by which an agent names it.
fn number_of(page: &Page, task: &str) -> String {
    let number: u64 = page.read(
        "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id).display_id",
        task,
    );
    number.to_string()
}

/// An agent asks the program to move a task.
fn move_by_tool(caller: &Caller, number: &str, column: &str) -> Result<Answer, String> {
    let wanted = json!({ "taskId": number, "column": column });
    caller.ask("kangentic_move_task", &wanted)
}

/// A task that an agent works on, in the column where the test put it, and the agent of another task that wants to move it.
struct Moved<'a> {
    run: &'a Run,
    caller: &'a Caller,
    task: &'a str,
    number: String,
    column: &'a Column,
}

impl Moved<'_> {
    /// Another agent asks for a column, and is told this. The task's own agent goes on.
    #[track_caller]
    fn is_told(&self, column: &str, words: &str, sessions: &[String]) {
        let answer = move_by_tool(self.caller, &self.number, column);
        let answer = answer.map_or_else(|error| error, |answer| answer.text);
        assert!(answer.contains(words), "{column}: {answer}");
        assert_eq!(running_of(&self.run.page, self.task), sessions);
    }

    /// A drag to the next column, and at the same time another agent's move into the column where the task is.
    #[track_caller]
    fn is_moved_twice_at_once(&self, next: &Column) {
        let page = &self.run.page;
        // A page cannot go to another thread, so that one gets only what the tool needs.
        let (caller, number, column) = (self.caller, &self.number, &self.column.name);
        let answer = std::thread::scope(|scope| {
            let tool = scope.spawn(|| move_by_tool(caller, number, column));
            move_task(page, self.task, &next.id);
            tool.join()
        });
        if let Err(error) = answer.expect("a thread that ends") {
            panic!("the tool did not answer: {error}");
        }
        // Both are over once nothing has changed for two seconds.
        let mut before = None;
        let mut unchanged = 0;
        poll(|| {
            let now = Some((
                running_of(page, self.task),
                column_of(page, self.task),
                self.run.launches().len(),
            ));
            unchanged = if now == before { unchanged + 1 } else { 0 };
            before = now;
            unchanged
        })
        .timeout(45_000)
        .pauses(&[500])
        .until(|unchanged| *unchanged >= 4);

        assert_eq!(running_of(page, self.task).len(), 1);
        // That of the caller, and one of the task.
        poll(|| {
            let launches = self.run.launches().into_iter();
            launches.filter(|launch| is_running(launch.pid)).count()
        })
        .timeout(15_000)
        .to_be(2);
        let column = column_of(page, self.task).unwrap_or_default();
        assert!(
            column == self.column.id || column == next.id,
            "the task is in {column}"
        );
    }
}

fn moves_by_an_agent() {
    set_timeout(180_000);
    let run = Run::start("moves-by-tool");
    let page = &run.page;
    let mover = run.task_in_planning("Moves others");
    let other = run.task_in_planning("Is moved");
    let columns = columns(page);
    let place = columns.iter().position(|column| column.name == "Planning");
    let place = place.expect("the column Planning");
    let (planning, next) = (&columns[place], &columns[place + 1]);
    let with_role = |role: &str| {
        let mut columns = columns.iter();
        let found = columns.find(|column| column.role.as_deref() == Some(role));
        found.unwrap_or_else(|| panic!("no column has the role {role}"))
    };
    let (done, todo) = (with_role("done"), with_role("todo"));
    let sessions = running_of(page, &other);
    let caller = Caller::of(&run.project, &wait_for_task_session(page, &mover, 30_000));
    let moved = Moved {
        run: &run,
        caller: &caller,
        task: &other,
        number: number_of(page, &other),
        column: planning,
    };

    moved.is_told(&planning.name, "is already in", &sessions);
    // The work of the task's own agent would end there.
    for column in [done, todo] {
        moved.is_told(&column.name, "has running work", &sessions);
        assert_eq!(column_of(page, &other).as_ref(), Some(&planning.id));
    }
    moved.is_moved_twice_at_once(next);

    // An agent may put its own task into Done. That ends the agent.
    let own = number_of(page, &mover);
    // The answer can be lost with the agent that asked. What counts is what the program does, and that is looked at below.
    let _ = move_by_tool(&caller, &own, &done.name);
    poll(|| running_of(page, &mover).len())
        .timeout(45_000)
        .to_be(0);
    poll(|| is_archived(page, &mover))
        .timeout(30_000)
        .to_be(true);
}

/// The ids of the tasks on the board of the open project.
fn tasks(page: &Page) -> Vec<String> {
    page.read(
        "async () => (await window.electronAPI.tasks.list()).map((task) => task.id)",
        Value::Null,
    )
}

/// The titles in the backlog of the open project.
fn backlog(page: &Page) -> Vec<String> {
    page.read(
        "async () => (await window.electronAPI.backlog.list()).map((item) => item.title)",
        Value::Null,
    )
}

/// The tasks that Done has put away in the open project.
fn archived(page: &Page) -> Vec<String> {
    page.read(
        "async () => (await window.electronAPI.tasks.listArchived()).map((task) => task.id)",
        Value::Null,
    )
}

fn acts_on_the_project_of_the_row() {
    set_timeout(180_000);
    let other = Project::new("moves-from-monitor-other");
    let run = Run::start("moves-from-monitor");
    let page = &run.page;
    let open = project_id(page);
    create_project(&run.app, &other);
    let owner = project_id(page);
    let deleted = run.task_in_planning("Row to delete");
    let demoted = run.task_in_planning("Row for the backlog");
    let moved = run.task_in_planning("Row to move");
    let done = done_column(page);
    let session = wait_for_task_session(page, &deleted, 30_000);
    create_project(&run.app, &run.project);
    let kept = run.task_in_planning("Of the open project");

    page.get_by_test_id("agent-monitor-button").click();
    page.locator(&format!("[data-session-id=\"{session}\"]"))
        .first()
        .right_click();
    page.get_by_test_id("monitor-row-menu")
        .get_by_text_exactly("Delete")
        .click();
    poll(|| running_of(page, &deleted).len())
        .timeout(45_000)
        .to_be(0);

    // What two more entries of the menu send, with the project of their row.
    page.evaluate_with(
        "([id, project]) => window.electronAPI.backlog.demote({ taskId: id }, project)",
        [&demoted, &owner],
    );
    page.evaluate_with(
        "([id, column, project]) => window.electronAPI.tasks.move({ taskId: id, targetSwimlaneId: column, targetPosition: 0 }, project)",
        [&moved, &done, &owner],
    );
    poll(|| running_of(page, &moved).len())
        .timeout(45_000)
        .to_be(0);

    // Nothing happened to the project that is open.
    assert_eq!(project_id(page), open);
    assert_eq!(tasks(page), [kept.as_str()]);
    assert_eq!(backlog(page).len(), 0);
    assert_eq!(running_of(page, &kept).len(), 1);

    create_project(&run.app, &other);
    assert_eq!(tasks(page).len(), 0);
    assert_eq!(backlog(page), ["Row for the backlog"]);
    assert_eq!(archived(page), [moved]);
}
