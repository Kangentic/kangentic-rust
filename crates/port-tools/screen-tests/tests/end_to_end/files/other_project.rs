//! What acts on a project that is not the open one, and what an agent's tool changes on the page. Without this agents stay stopped after a
//! start, a folder that belongs to another copy of the program is taken over, and a change lands on the wrong board.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agents::settings;
use crate::board::{
    column_id, create_project, create_task, done_column, move_task, project_id, switch_project,
    task_id, wait_for_board,
};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::folders::{Data, Project, old_folder};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::program::App;
use crate::runner::File;
use crate::sessions::{sessions_of, wait_for_agent_on_card, wait_for_task_session};
use crate::steps::{must, set_timeout};
use crate::tools::Caller;

pub const FILE: File = File::free(&[
    (
        "the projects that are not open get their agents back, and a gone or foreign folder is left alone",
        brings_agents_back,
    ),
    (
        "an agent tool change shows on the board it belongs to, without a reload",
        shows_what_a_tool_changes,
    ),
    (
        "a switch away and back keeps the open task window, and an agent cannot open the view of a To Do or Done task",
        keeps_its_window,
    ),
    (
        "the Agent Monitor and quick find open a task of another project as that project has it",
        opens_a_task_from_afar,
    ),
]);

/// The data of a program that knows the mock.
fn data_of(name: &str) -> Data {
    let data = Data::new(name);
    data.write_settings(&settings(&["claude"], "default"));
    data
}

fn row_of(page: &Page, project: &str) -> Locator {
    page.locator(&format!("[data-testid=\"project-row-{project}\"]"))
}

fn card(page: &Page, title: &str) -> Locator {
    page.locator("[data-testid=\"swimlane\"]")
        .locator(&format!("text={title}"))
        .first()
}

/// The window of a task.
fn window(page: &Page) -> Locator {
    page.locator("[data-testid=\"task-detail-dialog\"]")
}

/// Makes a task whose agent runs. Gives back the task and its session.
fn start_agent(page: &Page, title: &str) -> (String, String) {
    create_task(page, title, "Run for a while.");
    let task = task_id(page, title);
    move_task(page, &task, &column_id(page, "Planning"));
    let session = wait_for_task_session(page, &task, 15_000);
    (task, session)
}

fn count_running(page: &Page, task: &str) -> usize {
    let rows = sessions_of(page, task);
    rows.iter().filter(|row| row.status == "running").count()
}

/// The id in `(artifact <id>)` of what the tool says after it saved one.
fn artifact_in(text: &str) -> Option<String> {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
    text.split("artifact ")
        .skip(1)
        .filter_map(|rest| rest.split_once(')'))
        .map(|(id, _)| id)
        .find(|id| !id.is_empty() && id.chars().all(is_part))
        .map(ToOwned::to_owned)
}

/// An old folder that belongs to no task, beside the one of this task. The program claims a project only when it finds a folder of a task
/// that it knows, and a quit removes those of the sessions.
fn leave_a_folder(project: &Project, task: &str) -> PathBuf {
    let tasks = project.path().join(".kangentic/tasks");
    fs::create_dir_all(tasks.join(task)).expect("the folder of the task");
    old_folder(tasks.join("not-on-this-board"), "kept.txt")
}

/// Marks a project as that of another copy of the program, whose database is really there. Gives back the file of the mark and its text.
fn give_to_another_copy(project: &Project, data: &Data) -> (PathBuf, String) {
    let database = data.path().join("another-copy.db");
    fs::write(&database, "").expect("another database");
    let mark =
        json!({ "token": "of-another-copy", "database": database, "projectPath": project.path() });
    let file = project.path().join(".kangentic/project-owner.json");
    fs::write(&file, mark.to_string()).expect("the mark of another owner");
    (file, mark.to_string())
}

/// Removes a project, and gives back where its folder was. On the port that is another place, with a link to it where the test made it.
fn remove_project(project: &Project) -> PathBuf {
    let folder = fs::canonicalize(project.path()).expect("the folder of the project");
    fs::remove_dir_all(&folder).expect("a project that goes");
    if fs::symlink_metadata(project.path()).is_ok() {
        fs::remove_file(project.path()).expect("a link that goes");
    }
    folder
}

fn brings_agents_back() {
    set_timeout(180_000);
    let data = data_of("other-recovery");
    let open = Project::new("other-recovery-open");
    let hidden = Project::new("other-recovery-hidden");
    let gone = Project::new("other-recovery-gone");
    let foreign = Project::new("other-recovery-foreign");
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &gone);
    create_project(&app, &foreign);
    let (foreign_task, _) = start_agent(&page, "Agent of another copy");
    create_project(&app, &hidden);
    let hidden_id = project_id(&page);
    let (hidden_task, _) = start_agent(&page, "Agent nobody looks at");
    create_project(&app, &open);
    // Both still run as the program closes, or there would be nothing to bring back.
    assert_eq!(count_running(&page, &foreign_task), 1);
    assert_eq!(count_running(&page, &hidden_task), 1);
    drop(page);
    app.close_until_gone();

    let gone_folder = remove_project(&gone);
    let (mark, text) = give_to_another_copy(&foreign, &data);
    let of_another = leave_a_folder(&foreign, &foreign_task);
    let own = leave_a_folder(&hidden, &hidden_task);

    let app = App::start(&data);
    let page = app.page();
    wait_for_board(&page);
    // Asked before the project is opened, because that would bring the agent back too.
    poll(|| count_running(&page, &hidden_task))
        .timeout(30_000)
        .to_be(1);
    switch_project(&page, &hidden_id);
    expect(&card(&page, "Agent nobody looks at")).to_be_visible();
    assert_eq!(count_running(&page, &hidden_task), 1);

    // In its own project the program clears the folder of no task. The mark keeps it from the other one.
    poll(|| own.exists()).timeout(30_000).to_be(false);
    assert_eq!(count_running(&page, &foreign_task), 0);
    assert!(of_another.join("kept.txt").exists());
    assert_eq!(fs::read_to_string(&mark).expect("the mark"), text);
    let is_back = gone.path().exists() || gone_folder.exists();
    assert!(!is_back, "a folder that is gone was made again");
    let projects: Vec<Value> = page.read("() => window.electronAPI.projects.list()", Value::Null);
    assert_eq!(projects.len(), 4);
}

fn shows_what_a_tool_changes() {
    set_timeout(180_000);
    let data = data_of("other-tools");
    let project = Project::new("other-tools-agent");
    let other = Project::new("other-tools-other");
    let registered = Project::inside("other-tools-registered", &data);
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &other);
    let other_id = project_id(&page);
    create_project(&app, &project);
    let own_id = project_id(&page);
    create_task(&page, "Renamed by a tool", "Starts in To Do.");
    let task = task_id(&page, "Renamed by a tool");
    let (_, session) = start_agent(&page, "The agent that calls");
    page.reload();
    wait_for_board(&page);
    let caller = Caller::of(&project, &session);

    changes_the_open_board(&page, &caller, &task);
    fills_the_backlog(&page, &caller);

    // What belongs to a project that is not open changes there and nowhere else.
    page.reload();
    page.locator("[data-testid=\"view-toggle-board\"]").click();
    wait_for_board(&page);
    switch_project(&page, &other_id);
    let filed = json!({ "title": "For the agent backlog", "column": "Backlog" });
    caller.call("kangentic_create_task", &filed);
    let renamed = "Renamed while away";
    caller.call(
        "kangentic_update_task",
        &json!({ "taskId": task, "title": renamed }),
    );
    let backlog: Vec<Value> = page.read("() => window.electronAPI.backlog.list()", Value::Null);
    assert_eq!(backlog.len(), 0);
    expect(&page.locator("[data-testid=\"view-toggle-backlog\"]"))
        .not()
        .to_contain_text("1");
    expect(&card(&page, renamed)).to_have_count(0);
    switch_project(&page, &own_id);
    expect(&card(&page, renamed))
        .timeout(10_000)
        .to_be_visible();

    registers_a_project(&page, &caller, registered.path());
    assert_eq!(project_id(&page), own_id);
}

fn changes_the_open_board(page: &Page, caller: &Caller, task: &str) {
    let title = "New name from the tool";
    caller.call(
        "kangentic_update_task",
        &json!({ "taskId": task, "title": title }),
    );
    expect(&card(page, title)).timeout(10_000).to_be_visible();
    let words = "Said by the tool";
    caller.call(
        "kangentic_update_column",
        &json!({ "column": "Planning", "description": words }),
    );
    let description = || {
        page.read::<Option<String>>(
            "async () => (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === 'Planning')?.description ?? null",
            Value::Null,
        )
    };
    poll(description)
        .timeout(10_000)
        .to_be(Some(words.to_owned()));
}

/// The list fills while the user types a task of their own, and what they typed stays.
fn fills_the_backlog(page: &Page, caller: &Caller) {
    page.locator("[data-testid=\"view-toggle-backlog\"]")
        .click();
    page.locator("[data-testid=\"new-backlog-task-btn\"]")
        .click();
    let typed = page.locator("[data-testid=\"backlog-task-title\"]").last();
    typed.fill("Half typed by me");
    let title = "Filed by the agent";
    caller.call(
        "kangentic_create_task",
        &json!({ "title": title, "column": "Backlog" }),
    );
    let rows = page.locator("[data-testid=\"backlog-task-row\"]");
    expect(&rows.having_text(title))
        .timeout(10_000)
        .to_be_visible();
    expect(&typed).to_have_value("Half typed by me");

    let item: Option<String> = page.read(
        "async (title) => (await window.electronAPI.backlog.list()).find((item) => item.title === title)?.id ?? null",
        title,
    );
    let item = present(item, "entry of the agent in the backlog");
    let title = "Changed by the agent";
    caller.call(
        "kangentic_update_backlog_item",
        &json!({ "itemId": item, "title": title }),
    );
    expect(&rows.having_text(title))
        .timeout(10_000)
        .to_be_visible();
    caller.call("kangentic_delete_backlog_item", &json!({ "itemId": item }));
    expect(&rows).timeout(10_000).to_have_count(0);
}

fn registers_a_project(page: &Page, caller: &Caller, folder: &Path) {
    let name = "Registered by the agent";
    caller.call(
        "kangentic_register_project",
        &json!({ "path": folder, "name": name }),
    );
    let names = page.locator("[data-testid^=\"project-name-\"]");
    expect(&names.having_text(name))
        .timeout(15_000)
        .to_be_visible();
}

fn keeps_its_window() {
    set_timeout(180_000);
    let data = data_of("other-windows");
    let first = Project::new("other-windows-first");
    let second = Project::new("other-windows-second");
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &second);
    let second_id = project_id(&page);
    create_project(&app, &first);
    let first_id = project_id(&page);
    create_task(&page, "Still waiting", "Has no agent.");
    let waiting = task_id(&page, "Still waiting");
    let title = "Window stays";
    let (task, session) = start_agent(&page, title);
    page.reload();
    wait_for_board(&page);
    let caller = Caller::of(&first, &session);
    let window = window(&page);

    refuses_to_show_artifacts(&page, &caller, &first, &waiting);
    expect(&window).to_have_count(0);

    // The window is there again after a switch away and back.
    page.reload();
    wait_for_board(&page);
    wait_for_agent_on_card(&page, &task);
    card(&page, title).click();
    expect(&window).to_contain_text(title);
    switch_project(&page, &second_id);
    expect(&window).to_have_count(0);
    switch_project(&page, &first_id);
    expect(&window).timeout(15_000).to_contain_text(title);

    // Two switches, one right after the other, end on the last one.
    row_of(&page, &second_id).click();
    row_of(&page, &first_id).click();
    poll(|| project_id(&page))
        .timeout(15_000)
        .to_be(first_id.as_str());
    expect(&card(&page, title)).timeout(15_000).to_be_visible();
    expect(&window).to_have_count(1);
}

/// An agent saves a page for a task that nobody works on, and may not switch the user to it.
fn refuses_to_show_artifacts(page: &Page, caller: &Caller, project: &Project, task: &str) {
    let report = project.path().join("report.html");
    fs::write(&report, "<!doctype html><title>Report</title><p>Report</p>").expect("a report");
    let saved = caller.call(
        "kangentic_artifact_save",
        &json!({ "path": report, "name": "Short report", "taskId": task }),
    );
    let artifact = present(artifact_in(&saved), "id of the artifact");
    let refusal = || {
        let wanted = json!({ "artifactId": artifact, "taskId": task });
        let answer = must("the tool", caller.ask("kangentic_artifact_open", &wanted));
        assert!(answer.is_error, "{}", answer.text);
        answer.text
    };
    let said = refusal();
    assert!(said.contains("is in To Do"), "{said}");
    move_task(page, task, &done_column(page));
    let said = refusal();
    assert!(said.contains("is in Done"), "{said}");
}

fn opens_a_task_from_afar() {
    set_timeout(180_000);
    let data = data_of("other-monitor");
    let far = Project::new("other-monitor-far");
    let near = Project::new("other-monitor-near");
    let app = App::start(&data);
    let page = app.page();
    let (title, near_title) = ("zebrafish far away", "zebrafish right here");
    create_project(&app, &far);
    let far_id = project_id(&page);
    page.evaluate("() => window.electronAPI.swimlanes.create({ name: 'Only over there' })");
    page.reload();
    wait_for_board(&page);
    start_agent(&page, title);
    create_project(&app, &near);
    create_task(&page, near_title, "The task of the open project.");
    // Both projects give their first task the same number, so the number alone would open the wrong one.
    let number: u64 = page.read(
        "async () => (await window.electronAPI.tasks.list())[0].display_id",
        Value::Null,
    );
    assert_eq!(number, 1);
    let window = window(&page);

    // The menu of a card in the Monitor has the columns of the card's own project.
    page.locator("[data-testid=\"agent-monitor-button\"]")
        .click();
    let cards = page.locator("[data-testid=\"monitor-card\"]");
    cards.having_text(title).click();
    expect(&window).timeout(15_000).to_contain_text(title);
    window
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    page.get_by_text_exactly("Move to").hover();
    let column = Role::exactly("button", "Only over there");
    expect(&page.get_by_role(&column)).to_be_visible();

    // The first Escape closes the menu, the next one the Monitor.
    page.press("Escape");
    page.locator("[data-testid=\"task-detail-close\"]").click();
    expect(&window).to_have_count(0);
    page.press("Escape");
    expect(&cards).to_have_count(0);

    // A task that the search finds in another project opens there.
    page.press("Control+Shift+F");
    page.get_by_role(&Role::exactly("button", "All projects"))
        .click();
    page.get_by_test_id("search-palette-input")
        .fill("zebrafish");
    page.locator("[data-testid=\"search-palette-result\"][data-result-kind=\"task\"]")
        .having_text(title)
        .click();
    poll(|| project_id(&page))
        .timeout(15_000)
        .to_be(far_id.as_str());
    expect(&window).timeout(15_000).to_contain_text(title);
    expect(&window).not().to_contain_text(near_title);
}
