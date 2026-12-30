//! What the page reports when one of its own parts fails: one report with fixed words, and never a word of the user. Each case makes one
//! thing fail, does what a user does, and looks at the report and at what the user sees.
//!
//! Where the failure is a fault in the page's code, its message quotes the user's text, as a browser does. Without that, a report that
//! sends messages would pass.
mod board;
mod task;
mod viewer;

use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::from_script;

pub const FILE: File = File::free(&[
    (
        "failure reports from the renderer, on a board with a project > New Task: a failed create, a refusal main saw, and an unreadable attachment",
        board::new_task_fails,
    ),
    (
        "failure reports from the renderer, on a board with a project > New Task: a paste whose HTML the converter refuses lands as plain text and is reported",
        board::paste_is_refused,
    ),
    (
        "failure reports from the renderer, on a board with a project > Settings: a write that never reached a handler reports, and the knowledge graph rebuild toasts",
        board::settings_fail,
    ),
    (
        "failure reports from the renderer, on a board with a project > Updates: config/seen_update_version reports a toast marker that was not saved, and still toasts",
        board::seen_update_is_not_saved,
    ),
    (
        "failure reports from the renderer, on a board with a project > Command Terminal: command_terminal/spawn reports a start that never reached a handler",
        board::command_terminal_does_not_start,
    ),
    (
        "failure reports from the renderer, on a board with a project > Projects: a config load that throws in the renderer reports projects/switch_load, and the new board still paints",
        board::settings_of_a_project_fail,
    ),
    (
        "failure reports from the renderer, on a running task > Browser pane and task window: annotations_load keeps the draft, toggle_session reports",
        task::draft_and_pause_fail,
    ),
    (
        "failure reports from the renderer, on a running task > Task window: a frame hold whose resize fails reports terminal/frame_hold_answer, and the terminal is let go",
        task::resize_fails,
    ),
    (
        "failure reports from the renderer, on a running task > Browser pane: a Mark pick and, on 0.74.0 only, a Mark stroke each report their own failure and keep the user in the pane",
        task::mark_fails,
    ),
    (
        "failure reports from the renderer, on a running task > Browser pane: a Send that never reached a handler toasts, shows why in the pane and is reported",
        task::send_fails,
    ),
    (
        "failure reports from the renderer, on a running task > Changes panel: a markdown preview shows the text with its pipeline stopped (reported on 0.74.0 only), reports a colorizer that throws (0.74.0 only) and an image it cannot read",
        task::preview_fails,
    ),
    (
        "failure reports from the renderer, on a running task > Artifacts view: each way the viewer page fails reports its own words, and the expected ones report nothing",
        viewer::viewer_page_fails,
    ),
    (
        "failure reports from the renderer, on a running task > Conversation viewer: a live poll that throws in the renderer reports conversation/live_poll",
        task::conversation_fails,
    ),
    (
        "failure reports from the renderer, on a running task > Command Terminal: a resume, its fresh start and a branch switch each report their own failure",
        task::command_terminal_fails,
    ),
    (
        "failure reports from the renderer, on a first launch > language/suggestion reports a system language that could not be read, and the app starts as it was",
        board::language_is_not_known,
    ),
]);

const PROJECT: &str = "proj-renderer-failure";
const TASK: &str = "task-renderer-failure";
const SESSION: &str = "sess-renderer-failure";
/// A title only a user would write, so that nobody can miss it in a report.
const USER_TEXT: &str = "Fix Acme billing";
/// What a browser says of a value it could not read. It quotes the user's text.
const LEAKY: &str = "Cannot read properties of undefined (reading 'Fix Acme billing')";

/// The Rust app loads no part of itself late, and has no call that throws half way. So a few steps are for 0.74.0 alone.
fn is_original() -> bool {
    from_script("PORT_SPEC_PROGRAM") != "port"
}

/// The words of a message that never reached a handler. The core has not seen it, so the page reports it.
fn no_handler(channel: &str) -> String {
    format!(
        "Error invoking remote method '{channel}': Error: No handler registered for '{channel}'"
    )
}

/// Keeps every report of the page. It comes after the start, so that nothing else takes its place.
#[track_caller]
fn install_sink(page: &Page) {
    page.wait_for_function(
        "() => Boolean(window.__kangenticTestModules?.rendererFailure)",
        Value::Null,
        15_000,
    );
    page.evaluate(
        "() => {
          window.__failureReports = [];
          window.__kangenticTestModules.rendererFailure
            .setRendererFailureSink((error, tags, contexts, fingerprint) => {
              const { message, name, stack } = error;
              window.__failureReports.push({ message, name, stack: stack ?? '', tags, contexts, fingerprint });
            });
        }",
    );
}

/// Forgets what was reported. Each failure is reported once, and after this it is new again.
#[track_caller]
fn clear_reports(page: &Page) {
    page.evaluate(
        "() => {
          window.__failureReports = [];
          window.__kangenticTestModules.rendererFailure.resetRendererFailureReports();
        }",
    );
}

#[track_caller]
fn read_reports(page: &Page) -> Vec<Value> {
    page.read("() => window.__failureReports", Value::Null)
}

/// Closes every toast, so that the next one is the only one, and none covers a button.
#[track_caller]
fn clear_toasts(page: &Page) {
    page.evaluate(
        "() => {
          const { toast } = window.__zustandStores;
          for (const { id } of toast.getState().toasts) toast.getState().dismissToast(id);
        }",
    );
}

fn toast_titled(page: &Page, title: &str) -> Locator {
    let title = page.get_by_test_id("toast-title").having_text(title);
    page.locator(r#"[data-testid="toast"]"#).having(&title)
}

#[track_caller]
fn expect_toast(page: &Page, title: &str) {
    expect(&toast_titled(page, title)).to_be_visible();
}

/// A report by its area, what was done there, and the name of the error.
type Wanted<'a> = (&'a str, &'a str, &'a str);

/// Its fixed words, and none of the user's.
#[track_caller]
fn assert_report(report: &Value, (area, operation, error_name): Wanted) {
    let tags = json!({
        "source": "renderer", "area": area, "op": operation, "error_name": error_name,
    });
    assert_eq!(report["tags"], tags);
    let message = format!("Handled {area}_{operation} failure: {error_name}");
    assert_eq!(report["message"], message);
    assert_eq!(
        report["fingerprint"],
        json!(["renderer", area, operation, error_name])
    );
    assert!(!report.to_string().to_lowercase().contains("acme"));
}

/// Exactly these, in this order.
#[track_caller]
fn expect_reports(page: &Page, wanted: &[Wanted]) {
    poll(|| read_reports(page).len()).to_be(wanted.len());
    let reports = read_reports(page);
    for (report, wanted) in reports.iter().zip(wanted) {
        assert_report(report, *wanted);
    }
}

#[track_caller]
fn expect_one_report(page: &Page, area: &str, operation: &str, error_name: &str) {
    expect_reports(page, &[(area, operation, error_name)]);
}

#[track_caller]
fn assert_nothing_reported(page: &Page) {
    assert_eq!(read_reports(page), Vec::<Value>::new());
}

/// Has each later call of `electronAPI.<area>.<name>` throw an error of this kind, `Error` or `TypeError`, with these words.
#[track_caller]
fn fail_call(page: &Page, area: &str, name: &str, kind: &str, words: &str) {
    page.evaluate_with(
        "([area, name, kind, words]) => {
          window.electronAPI[area][name] = async () => { throw new window[kind](words); };
        }",
        [area, name, kind, words],
    );
}

/// The board with the task whose agent runs.
#[track_caller]
fn open_running_task() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/renderer_failure_reports.js"),
        &[
            ("PROJECT", PROJECT),
            ("TASK", TASK),
            ("SESSION", SESSION),
            ("USER_TEXT", USER_TEXT),
        ],
    );
    let page = open_app(&how, &[&seed]);
    column(&page).wait_visible(15_000);
    // The address of the Browser pane. Nothing loads it.
    page.evaluate_with(
        "(task) => {
          window.__mockBrowser?.reset();
          window.__mockBrowser?.seedTaskUrl(task, 'http://localhost:5173/');
        }",
        TASK,
    );
    install_sink(&page);
    page
}

fn column(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
}

fn task_window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

#[track_caller]
fn open_task_window(page: &Page) -> Locator {
    column(page)
        .locator(&format!("text={USER_TEXT}"))
        .first()
        .click();
    let window = task_window(page);
    window.wait_visible(5_000);
    window
}

/// Closes it by its keys. A terminal inside of it keeps Escape for itself.
#[track_caller]
fn close_task_window(page: &Page) {
    page.press("Control+Shift+W");
    expect(&task_window(page)).timeout(8_000).to_be_hidden();
}
