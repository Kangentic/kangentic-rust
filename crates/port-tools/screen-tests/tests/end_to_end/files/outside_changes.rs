//! Files of a board and folders of projects that change outside of the program, while it runs or while it is closed. Without this a change of
//! a teammate is lost or asked about again and again, and a folder that was moved costs a project its cards.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agents::settings;
use crate::board::{
    create_project, create_task, project_id, switch_project, task_id, wait_for_board,
};
use crate::expect::{expect, poll, until_it_passes};
use crate::folders::{Data, Project};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::program::App;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a board file changed while the app runs is applied at once, with no question",
        applies_at_once,
    ),
    (
        "with Auto-apply off, a team file change asks once and the app never asks about its own write",
        asks_first,
    ),
    (
        "a team file changed while closed is applied at start, and a folder that is gone costs no cards",
        changes_while_closed,
    ),
]);

/// The settings of a program that asks before it applies a change. The second one keeps the program from turning Auto-apply on again, as it
/// does once for each old data folder.
fn settings_that_ask() -> Value {
    let mut settings = settings(&["claude"], "default");
    settings["skipBoardConfigConfirm"] = json!(false);
    settings["hasMigratedSkipBoardConfigConfirmDefault"] = json!(true);
    settings
}

/// The file that a team shares.
fn team_file(project: &Path) -> PathBuf {
    project.join("kangentic.json")
}

/// The file of one person.
fn local_file(project: &Path) -> PathBuf {
    project.join("kangentic.local.json")
}

/// Nothing when it is not there, or when the program is writing it.
fn read_board(file: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(file).ok()?).ok()
}

fn write_board(file: &Path, board: &Value) {
    fs::write(file, format!("{board:#}")).expect("a board file");
}

fn columns_of(file: &Path) -> Vec<Value> {
    let columns = read_board(file).and_then(|board| board["columns"].as_array().cloned());
    columns.unwrap_or_default()
}

/// The program writes the team file when a project opens.
fn wait_for_team_file(project: &Path) {
    poll(|| !columns_of(&team_file(project)).is_empty())
        .timeout(15_000)
        .to_be(true);
}

/// What the pull of a teammate's change does: one column more, before Done.
fn add_team_column(project: &Path, name: &str) {
    let file = team_file(project);
    let mut board = read_board(&file).expect("a team file to change");
    let columns = board["columns"]
        .as_array_mut()
        .expect("columns of the team");
    let done = columns.iter().position(|column| column["role"] == "done");
    columns.insert(done.unwrap_or(columns.len()), json!({ "name": name }));
    write_board(&file, &board);
}

/// A column of one's own, written into the local file by hand.
fn add_local_column(project: &Path, name: &str) {
    let file = local_file(project);
    let mut board = if file.exists() {
        read_board(&file).expect("a local file to change")
    } else {
        json!({})
    };
    let mut columns = board["columns"].as_array().cloned().unwrap_or_default();
    columns.push(json!({ "name": name }));
    board["columns"] = json!(columns);
    write_board(&file, &board);
}

/// The columns with this text in them, also in a card.
fn column(page: &Page, text: &str) -> Locator {
    page.locator("[data-testid=\"swimlane\"]").having_text(text)
}

/// The question whether a change of a file is to be applied.
fn question(page: &Page) -> Locator {
    page.locator("[data-testid=\"config-change-dialog\"]")
}

/// The column shows, and the program has written its id into the local file. That comes half a second later, and a change by hand in the same
/// moment could be lost. So the next change waits for it.
fn expect_local_column(page: &Page, project: &Path, name: &str) {
    expect(&column(page, name)).timeout(15_000).to_be_visible();
    let has_id = || {
        let columns = columns_of(&local_file(project));
        let mut same = columns.iter().filter(|column| column["name"] == name);
        same.any(|column| column["id"].as_str().is_some_and(|id| !id.is_empty()))
    };
    poll(has_id).timeout(15_000).to_be(true);
}

fn applies_at_once() {
    set_timeout(180_000);
    let data = Data::new("outside-auto-apply");
    let open = Project::new("outside-auto-apply-open");
    let other = Project::new("outside-auto-apply-other");
    data.write_settings(&settings(&["claude"], "default"));
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &other);
    wait_for_team_file(other.path());
    let other_id = project_id(&page);
    create_project(&app, &open);
    wait_for_team_file(open.path());
    let open_id = project_id(&page);
    let question = question(&page);

    // The program takes no notice of a change right after its own write, so another one comes until one shows.
    let mut attempt = 0;
    until_it_passes(30_000, || {
        attempt += 1;
        let name = format!("Pulled {attempt}");
        add_team_column(open.path(), &name);
        expect(&column(&page, &name)).timeout(3_000).to_be_visible();
    });
    expect(&question).to_have_count(0);

    add_local_column(open.path(), "Mine only");
    expect_local_column(&page, open.path(), "Mine only");
    expect(&question).to_have_count(0);

    // A project that is not open takes its change when it opens. A later change in the open one shows that there was time to see both.
    add_team_column(other.path(), "Changed while away");
    add_local_column(open.path(), "Later here");
    expect_local_column(&page, open.path(), "Later here");
    expect(&column(&page, "Changed while away")).to_have_count(0);
    expect(&question).to_have_count(0);
    switch_project(&page, &other_id);
    expect(&column(&page, "Changed while away"))
        .timeout(15_000)
        .to_be_visible();

    // The local file is still read after a switch away and back.
    switch_project(&page, &open_id);
    add_local_column(open.path(), "After the switch");
    expect_local_column(&page, open.path(), "After the switch");
}

fn asks_first() {
    set_timeout(180_000);
    let data = Data::new("outside-ask-first");
    let project = Project::new("outside-ask-first");
    data.write_settings(&settings_that_ask());
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    let folder = project.path();
    wait_for_team_file(folder);
    let question = question(&page);

    // Three writes one right after the other, as a tool that saves in steps does, make one question.
    let mut attempt = 0;
    until_it_passes(30_000, || {
        attempt += 1;
        for write in ["First", "Second", "Third"] {
            add_team_column(folder, &format!("{write} write {attempt}"));
        }
        expect(&question).timeout(3_000).to_be_visible();
    });
    let last = column(&page, &format!("Third write {attempt}"));
    expect(&last).to_have_count(0);
    expect(&question).to_have_count(1);
    question
        .get_by_role(&Role::exactly("button", "Apply"))
        .click();
    expect(&last).timeout(15_000).to_be_visible();
    expect(&question).to_have_count(0);

    // What the program writes itself asks nothing.
    page.evaluate_with(
        "(name) => window.electronAPI.swimlanes.create({ name })",
        "Made here",
    );
    let has_written =
        || fs::read_to_string(team_file(folder)).is_ok_and(|text| text.contains("Made here"));
    poll(has_written).timeout(15_000).to_be(true);
    add_local_column(folder, "Sentinel one");
    expect_local_column(&page, folder, "Sentinel one");
    expect(&question).to_have_count(0);

    // A file that is removed and written again, as a checkout does, still asks.
    let mut attempt = 0;
    until_it_passes(30_000, || {
        attempt += 1;
        let file = team_file(folder);
        let board = read_board(&file).expect("a team file to remove");
        fs::remove_file(&file).expect("a team file that goes");
        write_board(&file, &board);
        add_team_column(folder, &format!("Checked out {attempt}"));
        expect(&question).timeout(3_000).to_be_visible();
    });

    // Dismiss changes nothing, and the question does not come back.
    question
        .get_by_role(&Role::exactly("button", "Dismiss"))
        .click();
    expect(&question).to_have_count(0);
    expect(&column(&page, "Checked out")).to_have_count(0);
    add_local_column(folder, "Sentinel two");
    expect_local_column(&page, folder, "Sentinel two");
    expect(&question).to_have_count(0);
}

fn changes_while_closed() {
    set_timeout(180_000);
    let data = Data::new("outside-while-closed");
    let last = Project::new("outside-while-closed-last");
    let project = Project::inside("outside-while-closed-moved", &data);
    let moved = project.path();
    let away = moved.with_file_name("outside-while-closed-away");
    data.write_settings(&settings_that_ask());
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    let moved_id = project_id(&page);
    let title = "Card in the moved folder";
    create_task(&page, title, "It has to still be there.");
    let task = task_id(&page, title);
    create_project(&app, &last);
    wait_for_team_file(last.path());
    drop(page);
    app.close_until_gone();

    add_team_column(last.path(), "Pulled while closed");
    fs::rename(moved, &away).expect("a folder that moves away");

    // The program opens the last project by itself.
    let app = App::start(&data);
    let page = app.page();
    wait_for_board(&page);
    expect(&column(&page, "Pulled while closed"))
        .timeout(15_000)
        .to_be_visible();
    expect(&question(&page)).to_have_count(0);
    let row = page.locator(&format!("[data-testid=\"project-row-{moved_id}\"]"));
    expect(&row).to_be_visible();
    row.click();
    let heading = Role::named("heading", "Project Folder Not Found");
    expect(&page.get_by_role(&heading))
        .timeout(15_000)
        .to_be_visible();
    assert!(!moved.exists(), "a folder that is gone was made again");

    fs::rename(&away, moved).expect("a folder that comes back");
    page.reload();
    wait_for_board(&page);
    switch_project(&page, &moved_id);
    expect(&column(&page, title))
        .timeout(15_000)
        .to_be_visible();
    assert_eq!(task_id(&page, title), task);
}
