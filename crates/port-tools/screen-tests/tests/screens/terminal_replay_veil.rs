//! A terminal that opens is covered until all that it said before is in it, so that nobody sees it fill up. The cover comes once and
//! never again. And what an agent prints while the page still says that it starts is not lost.
use serde_json::{Value, json};

use crate::app::{WINDOW, mark_first_output, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::fire_session_data;

pub const FILE: File = File::free(&[
    (
        "TerminalTab replay veil > covers a warm (already-ready) session mount until getScrollback settles, then lifts",
        covers_until_filled,
    ),
    (
        "TerminalTab replay veil > does not reappear across a later scrollback reload (ready-transition reload)",
        never_comes_back,
    ),
    (
        "TerminalTab replay veil > what an agent prints under its \"Starting agent\" cover is in the terminal once the cover is gone",
        keeps_what_was_printed,
    ),
]);

/// The core gives what a terminal said before only when the test lets it.
const HOLD_SCROLLBACK: &str = "
  window.__heldScrollbacks = [];
  window.electronAPI.sessions.getScrollback = () => new Promise((resolve) => {
    window.__heldScrollbacks.push(() => resolve(''));
  });
";
/// The same for the answer to a new size.
const HOLD_RESIZE: &str = "
  window.__heldResizes = [];
  window.electronAPI.sessions.resize = () => new Promise((resolve) => {
    window.__heldResizes.push(() => resolve({ colsChanged: false }));
  });
";
/// The core keeps what an agent prints, and the page tells it how much it took.
const KEEP_OUTPUT: &str = "
  window.__keptOutput = '';
  window.electronAPI.sessions.getScrollback = async () => window.__keptOutput;
  window.__takenBytes = 0;
  window.electronAPI.sessions.ackData = (session, bytes) => { window.__takenBytes += bytes; };
";
const SCROLLBACKS: &str = "__heldScrollbacks";
const RESIZES: &str = "__heldResizes";

/// A task in Code Review whose agent runs, and a core changed by these scripts.
#[track_caller]
fn open(switches: &'static [&'static str], scripts: &[&str]) -> Page {
    let agent = OneAgent {
        lane: Some("Code Review"),
        ..OneAgent::default()
    };
    let how = Open {
        switches,
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[&agent.seed(), &scripts.concat()]);
    page.wait_for_selector("text=Kangentic", 15_000);
    lane(&page).wait_visible(15_000);
    page
}

fn lane(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
}

/// Opens the window of the task by its card.
#[track_caller]
fn open_task(page: &Page) -> Locator {
    lane(page).locator("text=The one task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
}

/// Waits until the page has asked the core for one of these and stands still for the answer.
#[track_caller]
fn expect_held(page: &Page, list: &str) {
    poll(|| page.read::<usize>("(list) => window[list].length", list)).until(|count| *count > 0);
}

#[track_caller]
fn answer_all(page: &Page, list: &str) {
    page.evaluate_with(
        "(list) => { window[list].splice(0).forEach((answer) => answer()); }",
        list,
    );
}

fn covers_until_filled() {
    let page = open(&[], &[HOLD_SCROLLBACK]);
    // An agent that has said something already. Only then the terminal asks for it as it opens.
    mark_first_output(&page, SESSION);
    let dialog = open_task(&page);
    let veil = dialog.get_by_test_id("terminal-replay-veil");
    expect_held(&page, SCROLLBACKS);

    // Nothing else lies over the terminal, so only this can hide it.
    expect(&veil).to_be_visible();
    expect(&dialog.get_by_test_id("launch-overlay")).to_have_count(0);
    // The ground of the terminal shows through as one area, also in the strip at the end that no letter fills.
    let background = dialog
        .locator(".xterm-viewport")
        .first()
        .evaluate("(element) => getComputedStyle(element).backgroundColor");
    assert_eq!(background, "rgba(0, 0, 0, 0)");

    answer_all(&page, SCROLLBACKS);
    veil.wait_hidden(5_000);
}

fn never_comes_back() {
    let page = open(&[], &[HOLD_RESIZE, HOLD_SCROLLBACK]);
    // The agent has said nothing yet, so the terminal waits for the answer to its size alone.
    let dialog = open_task(&page);
    let veil = dialog.get_by_test_id("terminal-replay-veil");
    expect_held(&page, RESIZES);
    expect(&veil).to_be_visible();
    answer_all(&page, RESIZES);
    veil.wait_hidden(5_000);

    // Its first output makes the terminal load all again: first its size, then what was said.
    mark_first_output(&page, SESSION);
    expect_held(&page, RESIZES);
    expect(&veil).to_have_count(0);
    answer_all(&page, RESIZES);
    expect_held(&page, SCROLLBACKS);
    expect(&veil).to_have_count(0);
    answer_all(&page, SCROLLBACKS);

    // That ends in a write and a frame after it. Several turns of both are surely later.
    page.evaluate(
        "async () => {
          for (let turn = 0; turn < 5; turn += 1) {
            await new Promise((resolve) => setTimeout(() => requestAnimationFrame(() => resolve()), 0));
          }
        }",
    );
    expect(&veil).to_have_count(0);
}

fn keeps_what_was_printed() {
    let page = open(TERMINAL_TEXT, &[KEEP_OUTPUT]);
    let dialog = open_task(&page);
    let cover = dialog.get_by_test_id("launch-overlay");
    let rows = dialog.locator(".xterm-rows");
    expect(&cover).to_be_visible();
    // The terminal stands ready under the cover, so only its end can bring the text in.
    expect(&rows).to_be_attached();
    expect(&dialog.get_by_test_id("terminal-replay-veil")).to_have_count(0);

    let printed = "printed under the cover";
    let line = format!("{printed}\r\n");
    page.evaluate_with("(text) => { window.__keptOutput = text; }", &line);
    fire_session_data(&page, SESSION, &line);
    poll(|| page.read::<usize>("() => window.__takenBytes", Value::Null))
        .until(|taken| *taken >= printed.len());
    expect(&cover).to_be_visible();
    expect(&rows).not().to_contain_text(printed);

    page.evaluate_with(
        "(session) => { window.__mockFireFirstOutput(session); }",
        json!(SESSION),
    );
    expect(&cover).to_have_count(0);
    expect(&rows).to_contain_text(printed);
    // Once, and not a second time from what came live.
    assert_eq!(rows.inner_text().matches(printed).count(), 1);
}
