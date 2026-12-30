//! An agent can have a page that is in no pane. Without these the user may not see that it is there, or may press Close and leave it
//! running.
//! Each case also looks at the mark when it has to be dark, because one that is always lit would pass all else.
use serde_json::{Value, json};

use crate::app::{launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the task card globe > lights for an offscreen surface and goes dark when it is closed",
        globe_lights,
    ),
    (
        "the task card globe > lights only the task that holds the surface",
        only_its_task,
    ),
    (
        "the task card globe > reads the set on mount, for a surface that predates this renderer",
        read_on_load,
    ),
    (
        "the task-detail Browser pill > shows its badge for an offscreen surface, with no pane mounted",
        badge_without_a_pane,
    ),
    (
        "the task-detail Browser pill > shows Play while an agent drives an offscreen surface, and goes dark when the page closes mid-drive",
        badge_while_driven,
    ),
    (
        "the task-detail Browser pill > stays dark, with the card globe, for the hidden page of the task's Design agent",
        dark_for_the_design_agent,
    ),
    (
        "closing an offscreen surface > the kebab reaches it, naming this task and its project",
        close_reaches_it,
    ),
    (
        "closing an offscreen surface > is not attempted for a task whose surface is a real pane",
        close_of_a_pane,
    ),
]);

const PROJECT_ID: &str = "proj-offscreen";
const TASK_ID: &str = "task-offscreen";
const OTHER_TASK_ID: &str = "task-offscreen-other";
/// The key under which the page of the task's Design agent is kept.
const DESIGN_AGENT_OWNER: &str = "design-agent::task-offscreen";
const TITLE: &str = "Offscreen Surface Task";

/// Two tasks in Code Review, the first with an agent. `more` runs before the app too.
#[track_caller]
fn open_with(more: &str) -> Page {
    let seed = include_str!("seeds/browser_offscreen_surface.js");
    let page = launch_seeded(&format!("{seed}{more}"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

#[track_caller]
fn open() -> Page {
    open_with("")
}

/// Tells the page which tasks have such a page, all of them, as the core does.
#[track_caller]
fn push_surfaces(page: &Page, tasks: &[&str]) {
    push(page, tasks, false);
}

#[track_caller]
fn push(page: &Page, tasks: &[&str], driving: bool) {
    let surfaces: Vec<Value> = tasks
        .iter()
        .map(|task| json!({ "taskId": task, "driving": driving }))
        .collect();
    page.evaluate_with(
        "(surfaces) => { window.__mockBrowser.emitOffscreenSurfaces(surfaces); }",
        surfaces,
    );
}

fn card(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator(&format!("text={TITLE}"))
        .first()
}

fn globes(page: &Page) -> Locator {
    page.get_by_test_id("task-card-browser-alive")
}

/// Opens the window of the first task.
#[track_caller]
fn open_dialog(page: &Page) -> Locator {
    card(page).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
}

/// The mark on the Browser button.
fn badge(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("browser-toggle-alive")
}

/// Close browser in the window's menu.
#[track_caller]
fn close_browser(page: &Page, dialog: &Locator) {
    dialog
        .locator(r#"button[aria-label="Actions"]"#)
        .first()
        .click();
    page.get_by_test_id("kebab-close-browser").click();
}

/// The kinds of all that the page asked the core to do with a browser.
#[track_caller]
fn pane_calls(page: &Page) -> Vec<String> {
    page.read(
        "() => window.__mockBrowser.getPaneCalls().map((call) => call.type)",
        (),
    )
}

fn globe_lights() {
    let page = open();
    let globe = globes(&page).first();
    expect(&globe).to_have_count(0);
    push_surfaces(&page, &[TASK_ID]);
    expect(&globe).to_have_count(1);
    push_surfaces(&page, &[]);
    expect(&globe).to_have_count(0);
}

fn only_its_task() {
    let page = open();
    push_surfaces(&page, &[OTHER_TASK_ID]);
    expect(&globes(&page)).to_have_count(1);
    let whole_card = card(&page).locator("xpath=ancestor::*[@data-task-id][1]");
    expect(&whole_card.get_by_test_id("task-card-browser-alive")).to_have_count(0);
}

/// Such a page can be there for hours without a change. After a reload nothing tells the window of it, so it has to ask.
fn read_on_load() {
    let page = open_with(&format!(
        "window.__mockBrowser.seedOffscreenSurfaces([{{ taskId: '{TASK_ID}', driving: false }}]);"
    ));
    expect(&globes(&page)).to_have_count(1);
}

fn badge_without_a_pane() {
    let page = open();
    let dialog = open_dialog(&page);
    expect(&badge(&dialog)).to_have_count(0);

    push_surfaces(&page, &[TASK_ID]);
    expect(&badge(&dialog)).to_have_count(1);
    expect(&dialog.get_by_test_id("browser-pane")).to_have_count(0);

    push_surfaces(&page, &[]);
    expect(&badge(&dialog)).to_have_count(0);
}

fn badge_while_driven() {
    let page = open();
    let dialog = open_dialog(&page);
    let badge = badge(&dialog);
    // A screen reader is not told of the mark, so the button says the same in words.
    let toggle = dialog.get_by_test_id("browser-toggle");

    push_surfaces(&page, &[TASK_ID]);
    expect(&badge).to_have_attribute("data-badge", "idle");
    expect(&toggle).to_have_accessible_description(pattern("Page kept", ""));

    push(&page, &[TASK_ID], true);
    expect(&badge).to_have_attribute("data-badge", "running");
    expect(&toggle).to_have_accessible_description(pattern("Agent is driving", ""));

    // The task gets another session while its agent drives. The drive belongs to the task, so nothing tells of it again.
    page.evaluate_with(
        "(task) => {
          const store = window.__zustandStores.session;
          const sessions = store.getState().sessions.map((session) => (
            session.taskId === task ? { ...session, id: 'sess-offscreen-next' } : session
          ));
          store.setState({
            sessions,
            _sessionByTaskId: new Map(sessions.map((session) => [session.taskId, session])),
          });
        }",
        TASK_ID,
    );
    // The mark still shows what was drawn before, so a look at once would say nothing.
    settle_frames(&page, 2);
    expect(&badge).to_have_attribute("data-badge", "running");
    expect(&toggle).to_have_accessible_description(pattern("Agent is driving", ""));

    // The page closes in the middle of it, and nothing says that the drive has ended.
    push_surfaces(&page, &[]);
    expect(&badge).to_have_count(0);

    // A drive is taken for over 5 seconds after its last sign. Then another page counts as one that nobody drives.
    push_surfaces(&page, &[TASK_ID]);
    expect(&badge)
        .timeout(10_000)
        .to_have_attribute("data-badge", "idle");
    expect(&toggle).to_have_accessible_description(pattern("Page kept", ""));
}

/// The marks are about the task's own browser. The Design agent has one of its own, whose key also has the task's id in it.
fn dark_for_the_design_agent() {
    let page = open();
    let dialog = open_dialog(&page);
    // The task's own key lights both. So it is the other key that leaves them dark.
    push_surfaces(&page, &[TASK_ID]);
    expect(&badge(&dialog)).to_have_count(1);
    expect(&globes(&page)).to_have_count(1);

    push_surfaces(&page, &[DESIGN_AGENT_OWNER]);
    expect(&badge(&dialog)).to_have_count(0);
    expect(&globes(&page)).to_have_count(0);
}

fn close_reaches_it() {
    let page = open();
    let dialog = open_dialog(&page);
    push_surfaces(&page, &[TASK_ID]);
    expect(&badge(&dialog)).to_have_count(1);

    close_browser(&page, &dialog);
    let closed = || {
        page.evaluate(
            "() => window.__mockBrowser.getPaneCalls()
              .filter((call) => call.type === 'offscreen-close')",
        )
    };
    poll(closed).to_be(json!([
        { "type": "offscreen-close", "taskId": TASK_ID, "projectId": PROJECT_ID }
    ]));
    // The core says that it is gone, and the mark needs nothing more.
    expect(&badge(&dialog)).to_have_count(0);
}

/// A page in a pane is closed another way. Both at once would close it twice.
fn close_of_a_pane() {
    let page = open();
    let dialog = open_dialog(&page);
    page.evaluate_with(
        "(task) => { window.__mockBrowser.seedTaskUrl(task, 'http://localhost:5173/'); }",
        TASK_ID,
    );
    page.get_by_test_id("browser-toggle").click();
    dialog
        .get_by_test_id("browser-webview")
        .wait_attached(5_000);
    page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          element.getWebContentsId = () => 8181;
          element.getURL = () => 'http://localhost:5173/';
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
    );
    expect(&badge(&dialog)).to_have_count(1);

    close_browser(&page, &dialog);
    poll(|| pane_calls(&page)).until(|calls| calls.iter().any(|call| call == "user-close"));
    let calls = pane_calls(&page);
    assert!(
        !calls.iter().any(|call| call == "offscreen-close"),
        "{calls:?}"
    );
}
