//! Without these a page that stopped can go unseen outside of its task's window, or the mark can show on the wrong task or terminal.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::expect::expect;
use crate::locator::{Find, Locator, Text, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "a Command Terminal turns its Running row globe and Browser pill red from its slot key",
        in_the_terminal,
    ),
    (
        "the Agent Monitor card marks a task by its id and a Command Terminal by its slot key",
        in_the_monitor,
    ),
]);

const TASK_ID: &str = "task-crash-a";
/// The id that the Command Terminal has as a task. The core never names its page by it.
const TERMINAL_TASK_ID: &str = "transient-crash-1";
/// The core names a task's page by the task's id, and a Command Terminal's by its place in the panel.
const OWNER_KEY: &str = "command-terminal::proj-crash-marks::slot-1";
const OTHER_OWNER_KEY: &str = "command-terminal::proj-crash-marks::slot-9";

#[track_caller]
fn open(more: &str) -> Page {
    let how = Open {
        size: Some((2560, 1440)),
        ..Open::default()
    };
    let page = open_app(
        &how,
        &[include_str!("seeds/browser_crashed_marks.js"), more],
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// Tells the page whose pages have stopped, all of them, as the core does.
#[track_caller]
fn crashed_surfaces(page: &Page, surfaces: &Value) {
    page.evaluate_with(
        "(surfaces) => { window.__mockBrowser.emitCrashedSurfaces(surfaces); }",
        surfaces,
    );
}

#[track_caller]
fn expect_no_crash(globe: &Locator) {
    expect(globe)
        .not()
        .to_have_attribute("data-crash-kind", pattern(".+", ""));
}

fn out_of_memory_in_a_terminal() -> Text {
    pattern(
        r"The page in this terminal's browser ran out of memory\. Open the terminal to reload it\.",
        "",
    )
}

fn in_the_terminal() {
    let page = open(&format!(
        "window.__mockBrowser.seedTaskUrl('{OWNER_KEY}', 'http://localhost:5173/');"
    ));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    open_command_terminal(&page);
    expect(&page.get_by_test_id("command-terminal-window"))
        .timeout(10_000)
        .to_be_visible();
    let pill = page.get_by_test_id("command-bar-browser-toggle");
    pill.click();

    // The page inside the pane says that it is there, so that the terminal has one to mark.
    page.get_by_test_id("browser-webview").wait_attached(10_000);
    page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          element.getWebContentsId = () => 4344;
          element.getURL = () => 'http://localhost:5173/';
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
    );
    let globe = page.get_by_test_id("command-terminal-running-browser");
    let badge = page.get_by_test_id("command-bar-browser-toggle-alive");
    expect(&globe).to_be_visible();
    expect(&badge).to_have_attribute("data-badge", "idle");
    expect_no_crash(&globe);

    crashed_surfaces(&page, &json!({ OWNER_KEY: "out-of-memory" }));
    expect(&globe).to_have_attribute("data-crash-kind", "out-of-memory");
    expect(&globe).to_have_accessible_description(out_of_memory_in_a_terminal());
    expect(&badge).to_have_attribute("data-badge", "problems");
    expect(&pill).to_have_accessible_description(pattern("Page ran out of memory", ""));

    // The page of another terminal.
    crashed_surfaces(&page, &json!({ OTHER_OWNER_KEY: "crashed" }));
    expect_no_crash(&globe);
    expect(&badge).to_have_attribute("data-badge", "idle");

    // Nobody's.
    crashed_surfaces(&page, &json!({ OWNER_KEY: "out-of-memory" }));
    expect(&badge).to_have_attribute("data-badge", "problems");
    crashed_surfaces(&page, &json!({}));
    expect_no_crash(&globe);
    expect(&badge).to_have_attribute("data-badge", "idle");
}

fn in_the_monitor() {
    let page = open(include_str!("seeds/browser_crashed_marks_monitor.js"));
    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-grid").wait_visible(10_000);
    let globe_of = |session: &str| {
        page.locator(&format!(
            r#"[data-session-id="{session}"] [data-testid="monitor-card-browser-alive"]"#
        ))
    };
    let task = globe_of("sess-crash-a");
    let terminal = globe_of("sess-crash-ct");
    expect(&task).to_be_visible();
    expect(&terminal).to_be_visible();

    // The task's page stopped before the window was there, and nothing was told since.
    expect(&task).to_have_attribute("data-crash-kind", "crashed");
    expect_no_crash(&terminal);

    crashed_surfaces(&page, &json!({ TASK_ID: "crashed" }));
    expect(&task).to_have_attribute("data-crash-kind", "crashed");
    expect(&task)
        .to_have_accessible_description(pattern(r"crashed\. Open the task to reload it\.", ""));
    expect_no_crash(&terminal);

    crashed_surfaces(&page, &json!({ TERMINAL_TASK_ID: "crashed" }));
    expect_no_crash(&terminal);
    expect_no_crash(&task);

    crashed_surfaces(&page, &json!({ OWNER_KEY: "out-of-memory" }));
    expect(&terminal).to_have_attribute("data-crash-kind", "out-of-memory");
    expect(&terminal).to_have_accessible_description(out_of_memory_in_a_terminal());
    expect_no_crash(&task);

    crashed_surfaces(&page, &json!({}));
    expect_no_crash(&terminal);
    expect_no_crash(&task);
}
