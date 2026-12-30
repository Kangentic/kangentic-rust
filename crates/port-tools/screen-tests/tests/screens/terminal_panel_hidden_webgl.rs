//! A page has only a few places for terminals that draw with WebGL, and the panel below the board comes first. A panel that is not on the
//! screen must not keep its place. Else a window that is there draws with text, whose letters are wider, so its agent gets fewer columns.
use serde_json::{Value, json};

use crate::app::mark_first_output;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::ensure_command_terminal;

pub const FILE: File = File::free(&[
    (
        "a hidden bottom panel leaves its WebGL slot to the open detail window",
        panel_switched_off,
    ),
    (
        "a bottom panel on the Backlog view leaves its WebGL slot to the open Command Terminal",
        panel_behind_the_backlog,
    ),
]);

const TITLE: &str = "Window Task";
/// The agent that has no window. The seed names it.
const OTHER_SESSION: &str = "session-two";
/// How many of the 8 places a test takes away, so that the terminals have one to share.
const TAKEN: u32 = 7;

/// Two tasks with a running agent. The page keeps its WebGL, which most tests of terminals switch off. It starts slowly here.
#[track_caller]
fn launch(is_panel_visible: bool) -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        activity: Some("thinking"),
        task: json!({ "title": TITLE }),
        config: json!({ "terminalPanelVisible": is_panel_visible }),
        after: include_str!("seeds/terminal_panel_hidden_webgl.js").to_owned(),
        size: Some((1600, 1000)),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(15_000);
    page
}

fn panel(page: &Page) -> Locator {
    page.get_by_test_id("terminal-panel-container")
}

/// Takes the places as the Knowledge Graph does it for its canvas.
#[track_caller]
fn leave_one_place(page: &Page) {
    page.evaluate_with(
        "(count) => {
          const { terminalWebgl } = window.__kangenticTestModules;
          for (let index = 0; index < count; index += 1) terminalWebgl.reserveWebglContext(`hidden-panel-${index}`);
        }",
        TAKEN,
    );
}

/// How the terminal of a session draws, or null when there is none.
#[track_caller]
fn renderer(page: &Page, session: &str) -> Value {
    page.evaluate_with(
        "(session) => {
          const status = window.__kangenticTestModules.terminalWebgl.getTerminalRendererReport()[session];
          return status ? { renderer: status.renderer, suspendedByBudget: status.suspendedByBudget } : null;
        }",
        session,
    )
}

/// The places are given out once more after a terminal has come, so this waits.
#[track_caller]
fn expect_has_the_place(page: &Page, session: &str) {
    poll(|| renderer(page, session))
        .timeout(10_000)
        .to_be(json!({ "renderer": "webgl", "suspendedByBudget": false }));
}

fn panel_switched_off() {
    set_timeout(45_000);
    let page = launch(false);
    expect(&panel(&page)).to_have_count(0);
    leave_one_place(&page);

    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .locator(&format!("text={TITLE}"))
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
        .locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);

    // It is the only terminal on the screen.
    expect_has_the_place(&page, SESSION);
    assert_eq!(renderer(&page, OTHER_SESSION), Value::Null);
}

fn panel_behind_the_backlog() {
    set_timeout(45_000);
    let page = launch(true);
    // The panel has had its terminal on the board, and the backlog does not close it.
    let terminal = page.get_by_test_id("terminal-session-pane");
    terminal.wait_visible(10_000);
    let panel_session = terminal.get_attribute("data-session-id");
    let panel_session = present(panel_session, "session in the panel");

    // The place becomes scarce only here, and the Command Terminal comes after that. So the places are given out for it, and it does not
    // keep one from before.
    page.get_by_test_id("view-toggle-backlog").click();
    expect(&panel(&page)).to_have_count(0);
    leave_one_place(&page);
    page.get_by_test_id("board-command-terminal").click();
    ensure_command_terminal(&page);
    let window = page.get_by_test_id("command-terminal-window");
    expect(&window).to_be_visible();

    // The mock makes up the session of this terminal, and writes nothing to it.
    let sessions =
        "Object.values(window.__zustandStores?.session.getState().transientSessions ?? {})";
    page.wait_for_function(&format!("() => {sessions}.length > 0"), (), 10_000);
    let session: String = page.read(&format!("() => {sessions}[0].sessionId"), ());
    assert_ne!(session, panel_session);
    mark_first_output(&page, &session);
    window
        .locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);

    expect_has_the_place(&page, &session);
}
