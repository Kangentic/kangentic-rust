//! Adding a project from a folder. Without these a folder that is a project already becomes a second one, a folder that is gone or
//! cannot be written adds one that does not work, and a git setup that failed keeps the project shut or says nothing.
use serde_json::{Value, json};

use crate::app::{create_project, dismiss_onboarding_checklist, launch_page, wait_for_board};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Add project flow > reopens the existing project instead of creating a new one when probePath reports it already registered",
        already_registered,
    ),
    (
        "Add project flow > shows an error toast and creates nothing when the folder cannot be opened",
        folder_is_gone,
    ),
    (
        "Add project flow > opens the project anyway and shows a warning toast when git setup fails",
        git_setup_fails,
    ),
    (
        "Add project flow > opens the project and shows an info toast when a git repo is freshly created",
        git_repo_created,
    ),
    (
        "Add project flow > names the new project from probePath's suggestedName, not the folder's own basename",
        suggested_name,
    ),
    (
        "Add project flow > does not show the git-setup toasts when an already-registered reopen fails",
        reopen_fails,
    ),
    (
        "Add project flow > says the folder cannot be written and adds nothing when main refuses it",
        folder_not_writable,
    ),
    (
        "Add project flow > keeps the reason main wrote for any other failure to add the folder",
        other_failure,
    ),
]);

/// What the core puts before the reason when it may not write to the folder.
const NOT_WRITABLE: &str = "PROJECT_FOLDER_NOT_WRITABLE:";

/// Sets what the mock answers: the folder that is picked, what is known of it, and how the git setup ends.
#[track_caller]
fn set_mock(page: &Page, values: Value) {
    page.evaluate_with("(values) => { Object.assign(window, values); }", values);
}

/// The button of the first screen, which is there while there is no project.
fn welcome(page: &Page) -> Locator {
    page.get_by_test_id("welcome-open-project")
}

#[track_caller]
fn click_add_project(page: &Page) {
    page.get_by_test_id("sidebar-new-project-button").click();
}

fn toast(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("toast").having_text(words)
}

fn body(toast: &Locator) -> Locator {
    toast.get_by_test_id("toast-body")
}

#[track_caller]
fn project_count(page: &Page) -> usize {
    page.read(
        "async () => (await window.electronAPI.projects.list()).length",
        (),
    )
}

#[track_caller]
fn current_project(page: &Page) -> Option<String> {
    page.read(
        "async () => (await window.electronAPI.projects.getCurrent())?.id ?? null",
        (),
    )
}

fn already_registered() {
    let page = launch_page();
    create_project(&page, "add-project-existing-a");
    let first = current_project(&page);
    assert_ne!(first, None, "the first project is not open");

    // With a second project, a wrong new one is seen in the count.
    create_project(&page, "add-project-existing-b");
    assert_eq!(project_count(&page), 2);

    // The picked path is not the one of the first project, as with a link to its folder. Only what the core says of it counts.
    set_mock(
        &page,
        json!({
            "__mockProbePathOverrides": { "alreadyRegisteredProjectId": first },
            "__mockFolderPath": "/mock/projects/add-project-existing-a-reselected",
        }),
    );
    click_add_project(&page);

    poll(|| current_project(&page)).to_be(first);
    assert_eq!(project_count(&page), 2);
}

fn folder_is_gone() {
    let page = launch_page();
    expect(&welcome(&page)).to_be_visible();
    set_mock(
        &page,
        json!({
            "__mockProbePathOverrides": { "exists": false },
            "__mockFolderPath": "/mock/projects/add-project-moved-away",
        }),
    );
    welcome(&page).click();

    let error = toast(&page, "Couldn't open that folder");
    expect(&error).to_be_visible();
    expect(&body(&error)).to_have_text("It may have been moved or renamed.");
    expect(&error).to_have_class(pattern("border-red-500", ""));

    assert_eq!(project_count(&page), 0);
    expect(&welcome(&page)).to_be_visible();
}

fn git_setup_fails() {
    let page = launch_page();
    set_mock(
        &page,
        json!({
            "__mockEnsureGitResult": { "ok": false, "created": false, "error": "git not found" },
            "__mockFolderPath": "/mock/projects/add-project-git-fail",
        }),
    );
    welcome(&page).click();
    // A project opens without git too.
    wait_for_board(&page);

    let warning = toast(&page, "Git setup failed");
    expect(&warning).to_be_visible();
    expect(&body(&warning)).to_have_text("Tasks will share one working tree in this folder.");
    expect(&warning).to_have_class(pattern("border-yellow-500", ""));

    assert_eq!(project_count(&page), 1);
    dismiss_onboarding_checklist(&page);
}

fn git_repo_created() {
    let page = launch_page();
    set_mock(
        &page,
        json!({
            "__mockEnsureGitResult": { "ok": true, "created": true, "error": null },
            "__mockFolderPath": "/mock/projects/add-project-git-created",
        }),
    );
    welcome(&page).click();
    wait_for_board(&page);

    let info = toast(&page, "Started a git repo");
    expect(&info).to_be_visible();
    expect(&body(&info)).to_have_text("Make a first commit so each task gets its own worktree.");
    expect(&info).to_have_class(pattern("border-accent", ""));
    dismiss_onboarding_checklist(&page);
}

fn suggested_name() {
    let page = launch_page();
    set_mock(
        &page,
        json!({
            "__mockProbePathOverrides": { "suggestedName": "Custom Name" },
            "__mockFolderPath": "/mock/projects/add-project-suggested-name",
        }),
    );
    welcome(&page).click();
    wait_for_board(&page);

    let name =
        page.evaluate("async () => (await window.electronAPI.projects.getCurrent())?.name ?? null");
    assert_eq!(name, "Custom Name");
    let rows = page.locator(r#"[role="button"]"#);
    expect(&rows.having_text("Custom Name")).to_be_visible();
    expect(&rows.having_text("add-project-suggested-name")).to_have_count(0);
    dismiss_onboarding_checklist(&page);
}

fn reopen_fails() {
    let page = launch_page();
    create_project(&page, "add-project-reopen-fail-existing");
    // The core does not say that it knows the folder, though the path is that of the project. So the page finds that out by itself,
    // and only after the git setup.
    set_mock(
        &page,
        json!({
            "__mockProbePathOverrides": { "alreadyRegisteredProjectId": null },
            "__mockEnsureGitResult": { "ok": true, "created": true, "error": null },
            "__mockFolderPath": "/mock/projects/add-project-reopen-fail-existing",
        }),
    );
    page.evaluate(
        "() => {
          window.electronAPI.projects.open = async () => { throw new Error('Simulated reopen failure'); };
        }",
    );
    click_add_project(&page);

    // This one shows that the project was opened again and that it failed. Without it no toast could mean that nothing ran yet.
    let failed = toast(&page, "Couldn't open project");
    expect(&failed).to_be_visible();
    expect(&body(&failed)).to_have_text("Simulated reopen failure.");

    assert_eq!(toast_count_right_now(&page, "Started a git repo"), 0);
    assert_eq!(toast_count_right_now(&page, "Git setup failed"), 0);
}

fn folder_not_writable() {
    let page = launch_page();
    expect(&welcome(&page)).to_be_visible();
    // In a folder that cannot be written the git setup fails too, and its warning must not come.
    set_mock(
        &page,
        json!({
            "__mockEnsureGitResult": { "ok": false, "created": false, "error": "git init failed" },
            "__mockFolderPath": "/mock/projects/add-project-refused",
        }),
    );
    // The error has words before the mark, as an error that comes from the core can have.
    page.evaluate_with(
        "(mark) => {
          window.electronAPI.projects.openByPath = async (folder) => {
            throw new Error(`Error invoking remote method 'project:openByPath': Error: ${mark}EPERM: ${folder}`);
          };
        }",
        NOT_WRITABLE,
    );
    welcome(&page).click();

    let error = toast(&page, "Couldn't add project");
    expect(&error).to_be_visible();
    expect(&body(&error)).to_have_text("Kangentic can't write to that folder.");
    expect(&error).to_have_class(pattern("border-red-500", ""));

    assert_eq!(toast_count_right_now(&page, "Git setup failed"), 0);
    assert_eq!(toast_count_right_now(&page, "Started a git repo"), 0);
    assert_eq!(project_count(&page), 0);
    expect(&welcome(&page)).to_be_visible();
}

fn other_failure() {
    let page = launch_page();
    expect(&welcome(&page)).to_be_visible();
    set_mock(
        &page,
        json!({ "__mockFolderPath": "/mock/projects/add-project-other-failure" }),
    );
    page.evaluate(
        "() => {
          window.electronAPI.projects.openByPath = async () => { throw new Error('Simulated open failure'); };
        }",
    );
    welcome(&page).click();

    let error = toast(&page, "Couldn't add project");
    expect(&error).to_be_visible();
    expect(&body(&error)).to_have_text("Simulated open failure.");
}
