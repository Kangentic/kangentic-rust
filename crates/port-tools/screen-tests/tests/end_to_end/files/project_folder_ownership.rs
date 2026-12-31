//! A project's folder and the data of the program can come apart between two starts: a work tree was removed by hand, or a second copy of
//! the program opens the same project with data that knows nothing of it. Neither may cost a user a card or a file.
//!
//! The second case goes on with the folder and the data that the first one left.
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::json;

use crate::agents::settings;
use crate::board::{column_id, create_project, create_task, move_task, task_id};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::folders::{Data, Project, old_folder};
use crate::locator::Find;
use crate::page::Page;
use crate::program::App;
use crate::runner::{File, shared};
use crate::sessions::{resume, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::in_order(&[
    (
        "a project folder across launches > a worktree that went while the app was closed keeps its card, and Resume makes it again",
        a_lost_work_tree_keeps_its_card,
    ),
    (
        "a project folder across launches > a second instance on a copy of the index sweeps nothing, and the owner still does",
        only_the_owner_sweeps,
    ),
]);

const NAME: &str = "project-folder-ownership";

/// What stays from one start of the program to the next.
struct Kept {
    data: Data,
    project: Project,
}

fn kept() -> Rc<Kept> {
    shared(|| {
        let data = Data::new(NAME);
        write_settings(&data);
        Kept {
            data,
            project: Project::new(NAME),
        }
    })
}

fn write_settings(data: &Data) {
    let mut settings = settings(&["claude"], "default");
    settings["git"]["worktreesEnabled"] = json!(true);
    data.write_settings(&settings);
}

/// Starts the program and shows the project.
fn start(data: &Data, project: &Project) -> (App, Page) {
    let app = App::start(data);
    let page = app.page();
    create_project(&app, project);
    (app, page)
}

fn close(app: App, page: Page) {
    drop(page);
    app.close_until_gone();
}

/// The folder of a task's work tree, and its branch.
fn work_tree(page: &Page, task: &str) -> (Option<String>, Option<String>) {
    page.read(
        "async (id) => {
          const task = (await window.electronAPI.tasks.list()).find((task) => task.id === id);
          return [task?.worktree_path ?? null, task?.branch_name ?? null];
        }",
        task,
    )
}

/// What the task's session does, and why it does not start.
fn blocked(page: &Page, task: &str) -> Option<(String, Option<String>)> {
    page.read(
        "async (id) => {
          const row = (await window.electronAPI.sessions.list()).find((session) => session.taskId === id);
          return row ? [row.status, row.startBlockedReason ?? null] : null;
        }",
        task,
    )
}

fn a_lost_work_tree_keeps_its_card() {
    set_timeout(150_000);
    let kept = kept();
    let app = App::start(&kept.data);
    let page = app.page();
    create_project(&app, &kept.project);
    let title = "Survives losing its folder";
    create_task(&page, title, "Has a work tree");
    let task = task_id(&page, title);
    move_task(&page, &task, &column_id(&page, "Planning"));
    wait_for_task_session(&page, &task, 30_000);
    let before = work_tree(&page, &task);
    let folder = PathBuf::from(present(before.0.as_deref(), "folder of the work tree"));
    present(before.1.as_deref(), "branch of the work tree");
    close(app, page);
    fs::remove_dir_all(&folder).expect("a work tree that goes");

    let (app, page) = start(&kept.data, &kept.project);
    poll(|| blocked(&page, &task)).timeout(30_000).to_be(Some((
        "suspended".to_owned(),
        Some("worktree-missing".to_owned()),
    )));
    let card = page.locator(&format!("[data-task-id=\"{task}\"]"));
    expect(&card.locator("[data-testid=\"status-bar\"]"))
        .timeout(15_000)
        .to_have_text("Worktree missing");
    assert_eq!(work_tree(&page, &task), before);
    assert!(!folder.exists());

    resume(&page, &task);
    wait_for_task_session(&page, &task, 30_000);
    assert!(folder.join(".git").exists());
    close(app, page);
}

/// The names in a folder, in the order of the alphabet.
fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).expect("a folder to list");
    let mut names: Vec<String> = entries
        .map(|entry| entry.expect("an entry of the folder"))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The text of all logs in these folders. The program writes to the project's or to its own, by what is open at that moment.
fn logs(folders: &[PathBuf]) -> String {
    let folders = folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok());
    let files = folders.flat_map(Iterator::flatten);
    files
        .map(|file| fs::read(file.path()).unwrap_or_default())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

fn only_the_owner_sweeps() {
    set_timeout(150_000);
    let kept = kept();
    let own = kept.project.path().join(".kangentic");
    let of_no_task = old_folder(own.join("tasks/orphan-task"), "attachment.png");
    let of_no_branch = old_folder(own.join("worktrees/orphan-worktree"), "uncommitted.ts");
    let marker = own.join("project-owner.json");
    let read_marker = || fs::read_to_string(&marker).expect("the mark of the owner");
    let marker_before = read_marker();
    let sessions_before = names_in(&own.join("sessions"));

    // The second copy knows the project by its real id and its real path, and has no database of it.
    let second = Data::new("project-folder-ownership-second-instance");
    write_settings(&second);
    let list = "index.db";
    fs::copy(kept.data.path().join(list), second.path().join(list)).expect("a copy of the list");
    let (app, page) = start(&second, &kept.project);
    let places = [own.join("logs"), second.path().join("logs")];
    poll(|| logs(&places))
        .timeout(30_000)
        .until(|text| text.contains("belongs to another database"));
    close(app, page);

    assert!(of_no_task.join("attachment.png").exists());
    assert!(of_no_branch.join("uncommitted.ts").exists());
    assert_eq!(names_in(&own.join("sessions")), sessions_before);
    assert_eq!(read_marker(), marker_before);

    let (app, page) = start(&kept.data, &kept.project);
    poll(|| of_no_task.exists()).timeout(30_000).to_be(false);
    poll(|| of_no_branch.exists()).timeout(30_000).to_be(false);
    // The owner moves them aside and deletes nothing.
    let aside = own.join("set-aside/tasks");
    let moved = names_in(&aside);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert!(aside.join(&moved[0]).join("attachment.png").exists());
    close(app, page);
}
