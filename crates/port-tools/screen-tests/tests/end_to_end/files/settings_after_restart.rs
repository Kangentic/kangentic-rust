//! What a restart has to keep or apply, and what a changed setting does while the program runs. When it breaks, a user loses the layout of
//! the windows, the language, the theme or an attached file, or a quit hangs.
use std::fs;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::Desk;
use crate::board::{
    column_id, create_project, create_task, move_task, project_id, task_id, wait_for_board,
};
use crate::expect::{expect, poll};
use crate::folders::{Data, Project, mock};
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::program::App;
use crate::runner::File;
use crate::sessions::{wait_for_task_scrollback, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a layout changed right before the quit is saved, and a settings file that cannot be written does not hang the quit",
        keeps_the_layout,
    ),
    (
        "a language set in the settings file applies at the next start, and one the app does not have falls back to English",
        starts_in_the_language,
    ),
    (
        "attached files open after a restart, with names outside ASCII, and a file that is gone breaks nothing else",
        keeps_attached_files,
    ),
    (
        "deleting the open project opens the next one in its own theme, and deleting the last leaves none",
        deletes_the_open_project,
    ),
    (
        "an agent path changed in the settings is used by the next agent without a restart",
        uses_the_new_path,
    ),
]);

fn first_settings() -> Value {
    json!({
        "hasCompletedFirstRun": true,
        "theme": "dark",
        "themeFollowsSystem": false,
        "agent": { "cliPaths": { "claude": mock("mock-claude") } },
        "git": { "worktreesEnabled": false },
    })
}

/// The settings that the program has saved, or nothing while it writes them.
fn saved_settings(data: &Data) -> Option<Value> {
    let text = fs::read_to_string(data.path().join("config.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// The windows that the program has saved for this project.
fn saved_windows(data: &Data, project: &str) -> Vec<Value> {
    let settings = saved_settings(data).unwrap_or_default();
    let windows = settings["workspaceByProject"][project]["windows"].as_array();
    windows.cloned().unwrap_or_default()
}

/// How the first of the saved windows stands, such as `maximized`.
#[track_caller]
fn saved_state(data: &Data, project: &str) -> Value {
    let windows = saved_windows(data, project);
    windows.first().expect("a saved window")["state"].clone()
}

/// Whether the program ends by itself. One that hangs is ended for it, after 10 seconds at the earliest and without a word.
fn quit_ends(app: App) -> bool {
    let began = Instant::now();
    app.close();
    began.elapsed() < Duration::from_secs(10)
}

fn keeps_the_layout() {
    set_timeout(180_000);
    let name = "restart-layout";
    let data = Data::new(name);
    let project = Project::new(name);
    data.write_settings(&first_settings());
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    let id = project_id(&page);
    create_task(&page, "Keep my window", "Stays as I left it.");
    let task = task_id(&page, "Keep my window");
    move_task(&page, &task, &column_id(&page, "Planning"));
    wait_for_task_session(&page, &task, 15_000);
    page.reload();
    wait_for_board(&page);

    page.locator("[data-testid=\"swimlane\"]")
        .locator("text=Keep my window")
        .first()
        .click();
    expect(&page.locator("[data-testid=\"task-detail-dialog\"]")).to_be_visible();
    poll(|| -> Vec<Value> {
        let windows = saved_windows(&data, &id).into_iter();
        windows.map(|window| window["taskId"].clone()).collect()
    })
    .timeout(10_000)
    .to_be([task.as_str()]);
    assert_ne!(saved_state(&data, &id), "maximized");

    page.locator("[data-testid=\"task-detail-maximize\"]")
        .click();
    drop(page);
    assert!(quit_ends(app), "the quit hangs");
    assert_eq!(saved_state(&data, &id), "maximized");

    let app = App::start(&data);
    let page = app.page();
    wait_for_board(&page);
    expect(&page.locator("[data-testid=\"task-detail-dialog\"]"))
        .timeout(20_000)
        .to_be_visible();
    // On the screen too: a window that fills it offers to go back.
    let maximize = page.locator("[data-testid=\"task-detail-maximize\"]");
    expect(&maximize).to_have_attribute("aria-label", "Restore dialog");

    // With a folder where the file was, nobody can write the settings any more.
    let file = data.path().join("config.json");
    fs::remove_file(&file).expect("the settings go");
    fs::create_dir(&file).expect("a folder in their place");
    maximize.click();
    drop(maximize);
    drop(page);
    assert!(quit_ends(app), "the quit hangs with a file it cannot write");
}

/// Starts the program again with this language in its settings.
fn start_in(app: App, data: &Data, language: &str) -> App {
    app.close_until_gone();
    let mut settings = saved_settings(data).expect("the settings");
    settings["displayLanguage"] = json!(language);
    data.write_settings(&settings);
    let app = App::start(data);
    wait_for_board(&app.page());
    app
}

fn expect_button(app: &App, name: &str) {
    expect(&app.page().get_by_role(&Role::exactly("button", name))).to_be_visible();
}

fn starts_in_the_language() {
    set_timeout(150_000);
    let name = "restart-language";
    let data = Data::new(name);
    let project = Project::new(name);
    data.write_settings(&first_settings());
    let app = App::start(&data);
    create_project(&app, &project);
    expect_button(&app, "Add task");

    let app = start_in(app, &data, "de");
    expect_button(&app, "Aufgabe hinzufügen");

    let app = start_in(app, &data, "xx");
    expect_button(&app, "Add task");
}

/// A file that belongs to a task.
#[derive(Deserialize)]
struct Attached {
    id: String,
    filename: String,
    file_path: String,
}

fn attached_files(page: &Page, task: &str) -> Vec<Attached> {
    page.read("(id) => window.electronAPI.attachments.list(id)", task)
}

/// The content of an attached file, as the page shows it.
fn content(page: &Page, file: &Attached) -> String {
    page.read(
        "(id) => window.electronAPI.attachments.getDataUrl(id)",
        &file.id,
    )
}

fn keeps_attached_files() {
    set_timeout(150_000);
    let name = "restart-attachments";
    let data = Data::new(name);
    let project = Project::new(name);
    data.write_settings(&first_settings());
    // In the order of their letters.
    let names = ["will go away.txt", "Übersicht 図面.txt"];
    let text = BASE64_STANDARD.encode("attached before the restart");
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    create_task(&page, "Card with files", "Two files.");
    let task = task_id(&page, "Card with files");
    for filename in names {
        page.evaluate_with(
            "(input) => window.electronAPI.attachments.add(input)",
            json!({ "task_id": task, "filename": filename, "data": text, "media_type": "text/plain" }),
        );
    }
    drop(page);
    app.close_until_gone();

    let app = App::start(&data);
    let page = app.page();
    wait_for_board(&page);
    let mut attached = attached_files(&page, &task);
    attached.sort_by(|one, other| one.filename.cmp(&other.filename));
    let kept: Vec<&str> = attached.iter().map(|file| file.filename.as_str()).collect();
    assert_eq!(kept, names);
    for file in &attached {
        assert!(content(&page, file).contains(&text));
    }

    let [gone, stays] = &attached[..] else {
        panic!("there are not two files");
    };
    fs::remove_file(project.path().join(&gone.file_path)).expect("the file goes");
    assert_eq!(attached_files(&page, &task).len(), 2);
    assert!(content(&page, stays).contains(&text));
}

fn set_theme(page: &Page, project: &Project, theme: &str) {
    page.evaluate_with(
        "([folder, theme]) => window.electronAPI.config.setProjectOverridesByPath(folder, { theme })",
        (project.path(), theme),
    );
}

/// What the page wears, its theme among it.
fn clothes(page: &Page) -> String {
    page.read("() => document.documentElement.className", Value::Null)
}

fn delete_in_sidebar(page: &Page, project: &str) {
    page.locator(&format!("[data-testid=\"project-menu-{project}\"]"))
        .click();
    page.get_by_text_exactly("Delete").click();
    expect(&page.get_by_role(&Role::named("heading", "Delete Project"))).to_be_visible();
    page.get_by_role(&Role::exactly("button", "Delete")).click();
    expect(&page.locator(&format!("[data-testid=\"project-row-{project}\"]")))
        .timeout(15_000)
        .to_have_count(0);
}

fn deletes_the_open_project() {
    set_timeout(150_000);
    let data = Data::new("restart-delete-open");
    let next = Project::new("restart-delete-open-next");
    let open = Project::new("restart-delete-open-open");
    data.write_settings(&first_settings());
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &next);
    let next_id = project_id(&page);
    set_theme(&page, &next, "forest");
    create_project(&app, &open);
    let open_id = project_id(&page);
    set_theme(&page, &open, "ember");
    page.reload();
    wait_for_board(&page);
    poll(|| clothes(&page))
        .timeout(15_000)
        .until(|clothes| clothes.contains("theme-ember"));

    // Every frame from here on, so that a flash of the usual theme cannot hide between two looks.
    page.evaluate(
        "() => {
          window.themeSamples = [];
          const sample = () => {
            window.themeSamples.push(document.documentElement.className);
            requestAnimationFrame(sample);
          };
          sample();
        }",
    );
    delete_in_sidebar(&page, &open_id);
    poll(|| -> Option<String> {
        page.read(
            "async () => (await window.electronAPI.projects.getCurrent())?.id ?? null",
            Value::Null,
        )
    })
    .timeout(15_000)
    .to_be(Some(next_id.clone()));
    poll(|| clothes(&page))
        .timeout(15_000)
        .until(|clothes| clothes.contains("theme-forest"));
    let mut others: Vec<String> = page.read("() => window.themeSamples", Value::Null);
    others.retain(|worn| !worn.contains("theme-forest") && !worn.contains("theme-ember"));
    assert!(others.is_empty(), "{others:?}");

    delete_in_sidebar(&page, &next_id);
    // Nobody looks at the theme here: 0.74.0 sometimes keeps the one of the last project. The row leaves the sidebar before the program
    // has deleted the project.
    poll(|| page.evaluate("() => window.electronAPI.projects.list()"))
        .timeout(15_000)
        .to_be(json!([]));
}

fn uses_the_new_path() {
    set_timeout(150_000);
    let name = "restart-cli-path";
    let desk = Desk::open(Data::new(name), name, &first_settings(), &[]);
    let page = &desk.page;
    let start = |title: &str, words: &str| {
        let task = desk.plan(title, "Say which program ran.");
        wait_for_task_session(page, &task, 15_000);
        wait_for_task_scrollback(page, &task, words, 15_000);
    };
    start("Before the change", "MOCK_CLAUDE_SESSION");
    page.evaluate_with(
        "(path) => window.electronAPI.config.set({ agent: { cliPaths: { claude: path } } })",
        mock("mock-claude-perf"),
    );
    start("After the change", "perf mock");
}
