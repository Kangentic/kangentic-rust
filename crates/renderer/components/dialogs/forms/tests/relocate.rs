//! What locating the folder of a project does, by the cases of "Project Relocation" in
//! `tests/ui/project-sidebar-actions.spec.ts` and the branches of the original's `handleLocate`.

#![expect(
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use kangentic_ui_dialogs::project_path_missing_dialog::locate_project;
use kangentic_ui_stores::Shared;
use serde_json::{Value, json};
use shared::{FakeApp, Queue, project};

mod shared;

/// Two projects. The folder of the second is gone, and the first may be open.
fn gone(queue: &Queue, open: Option<&str>) -> FakeApp {
    let app = queue.app();
    let (first, second) = (
        project("a", "First", "/work/a"),
        project("b", "Second", "/work/b"),
    );
    app.app.projects.set(|projects| {
        projects.current_project = [&first, &second]
            .into_iter()
            .find(|project| Some(project.id.as_str()) == open)
            .cloned();
        projects.set_missing_path_project(Some(second.clone()));
        projects.projects = Shared::new(vec![first.clone(), second.clone()]);
    });
    app.window
        .answer("dialog.selectFolder", json!("/work/moved"));
    let moved = project("b", "Second", "/work/moved");
    let relocated = json!({ "project": *moved, "warnings": [] });
    app.window.answer("projects.relocate", relocated);
    app.window.answer("projects.open", json!(null));
    app
}

fn locate(queue: &Queue, app: &FakeApp) {
    drop(
        app.app
            .start(locate_project(app.app.clone(), "b".to_owned())),
    );
    queue.run();
}

fn asked_methods(app: &FakeApp) -> Vec<Value> {
    app.asked()
        .into_iter()
        .map(|line| line[0].clone())
        .collect()
}

#[test]
fn a_project_that_was_not_open_opens_from_its_new_folder() {
    let queue = Queue::default();
    let app = gone(&queue, Some("a"));
    locate(&queue, &app);
    let asked = app.asked();
    assert_eq!(asked[0], json!(["dialog.selectFolder", [{}]]));
    assert_eq!(
        asked[1],
        json!(["projects.relocate", ["b", "/work/moved", null]])
    );
    assert!(
        asked.contains(&json!(["projects.open", ["b"]])),
        "{asked:?}"
    );
    let body = "\"Second\" now points at /work/moved.";
    assert_eq!(
        app.shown_toasts(),
        [json!(["success", "Project relocated", body])]
    );
}

/// The store opens it again from its new folder, so the dialog does not.
#[test]
fn the_open_project_is_opened_once() {
    let queue = Queue::default();
    let app = gone(&queue, Some("b"));
    locate(&queue, &app);
    let asked = asked_methods(&app);
    let opened = asked
        .iter()
        .filter(|method| **method == json!("projects.open"));
    assert_eq!(opened.count(), 1, "{asked:?}");
    let body = "\"Second\" now points at /work/moved.";
    assert_eq!(
        app.shown_toasts(),
        [json!(["success", "Project relocated", body])]
    );
}

#[test]
fn a_project_that_does_not_open_gets_no_word_of_success() {
    let queue = Queue::default();
    let app = gone(&queue, Some("a"));
    app.window.fail("projects.open", "no such folder");
    locate(&queue, &app);
    assert!(asked_methods(&app).contains(&json!("projects.open")));
    let shown = app.shown_toasts();
    assert!(
        shown.iter().all(|toast| toast[1] != "Project relocated"),
        "{shown:?}"
    );
}

#[test]
fn a_folder_that_cannot_be_used_says_why() {
    let queue = Queue::default();
    let app = gone(&queue, None);
    app.window
        .fail("projects.relocate", "The folder is not a project");
    locate(&queue, &app);
    let toast = json!([
        "error",
        "Couldn't relocate project",
        "The folder is not a project."
    ]);
    assert_eq!(app.shown_toasts(), [toast]);
    assert_eq!(
        asked_methods(&app),
        ["dialog.selectFolder", "projects.relocate"]
    );
}

/// Main marks the text of a failure it has reported.
#[test]
fn a_failure_that_was_reported_says_so() {
    for (message, is_reported) in [
        ("disk I/O error (kangentic:reported)", true),
        ("disk I/O error", false),
    ] {
        let queue = Queue::default();
        let app = gone(&queue, None);
        app.window.fail("projects.relocate", message);
        locate(&queue, &app);
        let shown = app.toasts.get();
        assert_eq!(shown.toasts[0].message, "Disk I/O error.");
        assert_eq!(shown.toasts[0].reported, is_reported);
    }
}

#[test]
fn an_error_without_words_gets_the_usual_ones() {
    let queue = Queue::default();
    let app = gone(&queue, None);
    app.window.fail("projects.relocate", "");
    locate(&queue, &app);
    let toast = json!([
        "error",
        "Couldn't relocate project",
        "The folder could not be used."
    ]);
    assert_eq!(app.shown_toasts(), [toast]);
}

#[test]
fn choosing_no_folder_changes_nothing() {
    for answer in [json!(null), json!("")] {
        let queue = Queue::default();
        let app = gone(&queue, None);
        app.window.answer("dialog.selectFolder", answer);
        locate(&queue, &app);
        assert_eq!(asked_methods(&app), ["dialog.selectFolder"]);
        assert!(app.app.projects.get().missing_path_project.is_some());
    }
}
