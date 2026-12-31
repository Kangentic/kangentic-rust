//! A project that a user takes off the list leaves their repository as it was. The program removes only what it put there: its folder, its
//! lines in git's list of ignored files, and the sessions. The user's own files stay, and the next project begins with nothing of the last.
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::agents::settings;
use crate::board::{
    create_project, create_task, drag_task, project_id, session_on_card, task_id, wait_for_board,
};
use crate::expect::poll;
use crate::folders::{Data, Project};
use crate::page::Page;
use crate::program::App;
use crate::runner::File;
use crate::sessions::{sessions, wait_for_session_of};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Project Delete Cleanup > a deleted project takes its own files and sessions with it and nothing of the user, and the next one starts empty",
    takes_only_its_own,
)]);

/// Files that the user has beside those of the program.
const OF_THE_USER: [(&str, &str); 2] = [
    (".claude/CLAUDE.md", "# My project instructions\n"),
    (
        ".claude/settings.json",
        "{\"permissions\":{\"allow\":[\"Read\"]}}\n",
    ),
];

/// The lines of the list by which git ignores files in this copy of the repository alone.
fn ignored_here(project: &Path) -> Vec<String> {
    let text =
        fs::read_to_string(project.join(".git/info/exclude")).expect("git's list of ignored files");
    text.lines().map(|line| line.trim().to_owned()).collect()
}

fn names_the_program(lines: &[String]) -> bool {
    lines.iter().any(|line| line == ".kangentic/")
}

/// Takes the open project off the list.
fn delete_project(page: &Page) {
    page.evaluate_with(
        "(id) => window.electronAPI.projects.delete(id)",
        project_id(page),
    );
}

fn takes_only_its_own() {
    set_timeout(135_000);
    let data = Data::new("project-delete");
    let project = Project::new("project-delete-clean");
    let next = Project::new("project-delete-next");
    data.write_settings(&settings(&["claude"], "default"));
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    let folder = project.path();
    fs::create_dir_all(folder.join(".claude")).expect("the user's folder");
    for (name, text) in OF_THE_USER {
        fs::write(folder.join(name), text).expect("a file of the user");
    }
    let title = "Goes with its project";
    create_task(&page, title, "Has an agent");
    drag_task(&page, title, "Code Review");
    let session = wait_for_session_of(&page, title, 15_000);
    let task = task_id(&page, title);
    poll(|| session_on_card(&page, &task)).to_be(Some(session.clone()));

    // The program hides its files from git, and writes no `.gitignore` into the repository.
    let own = folder.join(".kangentic");
    assert!(own.exists());
    poll(|| ignored_here(folder)).until(|lines| names_the_program(lines));
    assert!(own.join(".gitignore").exists());
    assert!(!folder.join(".gitignore").exists());

    delete_project(&page);
    poll(|| own.exists()).to_be(false);
    let lines = ignored_here(folder);
    assert!(!names_the_program(&lines), "{lines:?}");
    let heading = "# kangentic: local project files";
    assert!(
        !lines.iter().any(|line| line.starts_with(heading)),
        "{lines:?}"
    );
    assert!(!folder.join(".gitignore").exists());
    assert!(!sessions(&page).iter().any(|row| row.id == session));
    assert!(folder.join(".git").exists());
    for (name, text) in OF_THE_USER {
        let now = fs::read_to_string(folder.join(name)).expect("a file of the user");
        assert_eq!(now, text, "{name}");
    }

    create_project(&app, &next);
    let left = sessions(&page);
    assert!(left.is_empty(), "{left:?}");
    wait_for_board(&page);
    let tasks: Vec<Value> = page.read("() => window.electronAPI.tasks.list()", Value::Null);
    assert!(tasks.is_empty(), "{tasks:?}");

    // Its user has no files of Claude in it, and gets none.
    let own = next.path().join(".kangentic");
    assert!(own.exists());
    delete_project(&page);
    poll(|| own.exists()).to_be(false);
    assert!(!next.path().join(".claude").exists());
}
