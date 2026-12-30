//! A project that the core no longer knows: a click on it says so in a toast, and its row leaves the sidebar.
use serde_json::json;

use crate::app::{launch_seeded, settle_frames};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "clicking a stale sidebar project > shows a toast, drops the row, and produces no unhandled rejection",
        click_a_project_that_is_gone,
    ),
    (
        "clicking a stale sidebar project > PROJECT_LIST_CHANGED refetches the list without a click",
        list_changed,
    ),
]);

const KNOWN: &str = "onf-proj-a";
const GONE: &str = "onf-proj-b";
/// How the core's answer begins when it does not know a project. Its id comes after it.
const PROJECT_NOT_FOUND_PREFIX: &str = "PROJECT_NOT_FOUND:";

#[track_caller]
fn open_board() -> Page {
    let page = launch_seeded(include_str!("seeds/project_open_not_found.js"));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn row(page: &Page, project: &str) -> Locator {
    page.get_by_test_id(&format!("project-row-{project}"))
}

fn click_a_project_that_is_gone() {
    let page = open_board();
    let errors_before = unexpected_errors().len();
    page.evaluate_with(
        "(prefix) => {
          const { projects } = window.electronAPI;
          projects.__openCalls.length = 0;
          projects.open = async (id) => {
            projects.__openCalls.push(id);
            throw new Error(`Error invoking remote method 'project:open': Error: ${prefix}${id}`);
          };
          window.__forgetSecondProject();
        }",
        PROJECT_NOT_FOUND_PREFIX,
    );
    row(&page, GONE).click();

    let toast = page
        .get_by_test_id("toast")
        .having_text("Project not available");
    expect(&toast).timeout(5_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("The list has been refreshed.");
    let opened = page.evaluate("() => window.electronAPI.projects.__openCalls");
    assert_eq!(opened, json!([GONE]));

    expect(&row(&page, GONE)).to_have_count(0);
    expect(&row(&page, KNOWN)).to_be_visible();

    // The failure is told in the toast, and is no error of the page.
    settle_frames(&page, 2);
    let errors = unexpected_errors().split_off(errors_before);
    assert_eq!(errors, Vec::<String>::new());
}

fn list_changed() {
    let page = open_board();
    expect(&row(&page, GONE)).to_be_visible();
    page.evaluate(
        "() => {
          window.__forgetSecondProject();
          window.__mockFireProjectListChanged();
        }",
    );
    expect(&row(&page, GONE)).timeout(5_000).to_have_count(0);
    expect(&row(&page, KNOWN)).to_be_visible();
}
