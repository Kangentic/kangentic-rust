//! Moving a project's folder from its settings: the question before it, the card while files are copied, and the notice after it.
//!
//! The folder dialog gives the folder to move into. The app adds the project's own folder name, and the core is asked for a `move`.
use serde_json::Value;

use crate::app::{WINDOW, fill, open_app};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Project Move > lists the active session by task title and computes the destination, and cancel aborts without calling relocate",
        asks_first,
    ),
    (
        "Project Move > confirm calls relocate with move mode and the computed path",
        confirms,
    ),
    (
        "Project Move > shows the progress card during a move then hides it",
        shows_progress,
    ),
    (
        "Project Move > a move failure surfaces an error toast and hides the progress card",
        fails,
    ),
    (
        "Project Move > a source-delete-failed warning surfaces a warning toast",
        leaves_the_old_folder,
    ),
    (
        "Project Move - no active sessions > dialog shows \"No active agent sessions.\" and omits the active-sessions list",
        no_session,
    ),
]);

/// What the core answers when nothing goes wrong. The path stays, so that nothing else on the page changes.
const DONE: &str = "return { project, warnings: [] };";

/// Opens the General tab of a project's settings. `answer` is what the core does when it is asked to move the folder.
#[track_caller]
fn open(name: &str, has_session: bool, answer: &str) -> Page {
    set_timeout(45_000);
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let has_session = has_session.to_string();
    let seed = fill(
        include_str!("seeds/project_move.js"),
        &[("NAME", name), ("HAS_SESSION", &has_session)],
    );
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 30_000);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(30_000);
    page.locator(&format!(r#"[data-testid^="project-name-"]:text("{name}")"#))
        .first()
        .right_click();
    page.locator(".fixed.bg-surface-raised")
        .locator("text=Project settings")
        .click();
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_visible(5_000);
    page.get_by_role(&Role::exactly("button", "General"))
        .click();
    page.get_by_test_id("project-location-move")
        .wait_visible(5_000);
    page.evaluate(&format!(
        "() => {{
          window.__relocations = [];
          window.electronAPI.projects.relocate = async (id, newPath, options) => {{
            window.__relocations.push({{ newPath, mode: options?.mode }});
            const project = {{ id, name: '{name}', path: '/mock/projects/{name}' }};
            {answer}
          }};
        }}"
    ));
    page
}

fn heading(page: &Page) -> Locator {
    page.get_by_role(&Role::named("heading", "Move Project Folder"))
}

fn progress(page: &Page) -> Locator {
    page.get_by_test_id("project-move-progress")
}

#[track_caller]
fn press(page: &Page, button: &str) {
    page.get_by_role(&Role::exactly("button", button)).click();
}

/// Picks the folder to move into, and waits for the question.
#[track_caller]
fn ask(page: &Page) {
    page.evaluate("() => { window.__mockFolderPath = '/mock/new-home'; }");
    page.get_by_test_id("project-location-move").click();
    expect(&heading(page)).to_be_visible();
}

fn asks_first() {
    let page = open("Mover", true, DONE);
    ask(&page);
    expect(&page.locator("p").having_text("To:")).to_contain_text("/mock/new-home/Mover");
    expect(&page.get_by_test_id("project-move-active-sessions"))
        .to_contain_text("Refactor the parser");

    press(&page, "Cancel");
    expect(&heading(&page)).to_be_hidden();
    assert_eq!(page.evaluate("() => window.__relocations.length"), 0);
}

fn confirms() {
    let page = open("Mover", true, DONE);
    ask(&page);
    press(&page, "Move Folder");
    expect(&heading(&page)).to_be_hidden();
    let asked: Value = page.evaluate("() => window.__relocations.at(-1)");
    assert_eq!(asked["newPath"], "/mock/new-home/Mover");
    assert_eq!(asked["mode"], "move");
}

fn shows_progress() {
    let page = open(
        "Mover",
        true,
        "return new Promise((resolve) => { window.__finishMove = () => resolve({ project, warnings: [] }); });",
    );
    ask(&page);
    press(&page, "Move Folder");
    let progress = progress(&page);
    expect(&progress).to_be_visible();
    page.evaluate(
        "() => {
          window.__mockFireProjectMoveProgress({
            projectId: 'proj-move', phase: 'copying', copiedEntries: 3, totalEntries: 10,
          });
        }",
    );
    expect(&progress).to_contain_text("Copying");
    expect(&progress).to_contain_text("10");

    page.evaluate("() => { window.__finishMove(); }");
    expect(&progress).to_be_hidden();
}

fn fails() {
    let page = open(
        "Mover",
        true,
        "throw new Error('Destination already exists: /mock/new-home/Mover');",
    );
    ask(&page);
    press(&page, "Move Folder");
    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't move project");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("Destination already exists: /mock/new-home/Mover.");
    // The card must not stay after a failure either.
    expect(&progress(&page)).to_be_hidden();
}

fn leaves_the_old_folder() {
    let page = open(
        "Mover",
        true,
        "return { project, warnings: ['source-delete-failed'] };",
    );
    ask(&page);
    press(&page, "Move Folder");
    let toast = page
        .get_by_test_id("toast")
        .having_text("Old folder not removed");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("The original copy remains at /mock/projects/Mover.");
}

fn no_session() {
    let page = open("Quiet", false, DONE);
    ask(&page);
    let nobody = page
        .locator("p.text-xs.text-fg-muted")
        .having_text("No active agent sessions.");
    expect(&nobody).to_be_visible();
    expect(&page.get_by_test_id("project-move-active-sessions")).to_be_hidden();

    press(&page, "Cancel");
    expect(&heading(&page)).to_be_hidden();
}
