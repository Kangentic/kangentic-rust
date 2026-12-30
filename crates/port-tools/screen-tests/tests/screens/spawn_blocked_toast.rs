//! A task is kept when its agent cannot start because of its branch. On the board it looks as any other, so a toast names it and says
//! why. A task of another project says nothing here.
use serde_json::json;

use crate::board::toast_count_right_now;
use crate::counted::present;
use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "task:spawnBlocked push > toasts for the current project, naming the task and the reason",
        this_project,
    ),
    (
        "task:spawnBlocked push > stays silent for a background project",
        other_project,
    ),
    (
        "task:spawnBlocked push > wraps a long unbroken token instead of growing the toast past its width cap",
        long_word,
    ),
]);

const OTHER_PROJECT: &str = "project-two";
const REASON: &str = r#"Cannot switch branches in /mock/sample-app: "Task A" is already running an agent there. Stop that task, or enable worktree mode so each task gets its own checkout."#;

/// The board of one project, with a second project beside it.
#[track_caller]
fn launch() -> Page {
    OneAgent {
        without_session: true,
        after: "window.__mockPreConfigure((state) => {
          state.projects.push({ ...state.projects[0], id: 'project-two', name: 'Other app', path: '/mock/other-app' });
        });"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch()
}

/// Has the core say that the agent of this task did not start.
#[track_caller]
fn block(page: &Page, project: &str, title: &str, reason: &str) {
    page.evaluate_with(
        "([project, title, reason]) => {
          window.__mockFireTaskSpawnBlocked(`task-blocked-${title}`, title, reason, project);
        }",
        json!([project, title, reason]),
    );
}

fn this_project() {
    let page = launch();
    block(&page, PROJECT, "Task B", REASON);
    let toast = page.get_by_test_id("toast").having_text(r#""Task B""#);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Agent didn't start");
    let body = toast.get_by_test_id("toast-body");
    expect(&body).to_contain_text(r#""Task B": Cannot switch branches in /mock/sample-app"#);
    // Nobody can select the text of a toast, so one about an error can be copied.
    expect(&toast).to_have_attribute("data-variant", "error");
    expect(&toast.get_by_test_id("toast-copy")).to_be_visible();
    expect(&body).to_contain_text("is already running an agent there.");
}

fn other_project() {
    let page = launch();
    block(&page, OTHER_PROJECT, "Background Task", REASON);
    // Both come the same way and in their order. Once the second one is drawn, the first has been dealt with.
    block(&page, PROJECT, "Foreground Task", REASON);
    let toast = page
        .get_by_test_id("toast")
        .having_text(r#""Foreground Task""#);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Agent didn't start");
    assert_eq!(toast_count_right_now(&page, "Background Task"), 0);
}

fn long_word() {
    let page = launch();
    // No space, slash or hyphen is in it. A line can end at each of those, whatever the style says.
    let word = "a1b2c3d4e5f6".repeat(30);
    let reason = format!(
        "Cannot switch branches in a checkout named {word}: \"Task A\" is already running an agent there. \
         Stop that task, or enable worktree mode so each task gets its own checkout."
    );
    block(&page, PROJECT, "Long Path Task", &reason);
    let toast = page.get_by_test_id("toast").having_text("Long Path Task");
    expect(&toast).to_be_visible();

    // A toast is 380 pixels wide.
    let area = present(toast.try_bounding_box(), "toast");
    assert!(area.width < 400.0, "{}", area.width);
    // What is too wide inside is cut off, so the box alone does not show it.
    let widths = toast.evaluate("(toast) => [toast.scrollWidth, toast.clientWidth]");
    let (content, visible): (i64, i64) = serde_json::from_value(widths).expect("two widths");
    assert!(
        content <= visible + 2,
        "{content} pixels in {visible} pixels"
    );
}
