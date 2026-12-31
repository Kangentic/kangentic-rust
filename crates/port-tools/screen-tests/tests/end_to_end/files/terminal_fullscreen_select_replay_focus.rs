//! Keys and the wheel reach a question of the agent right after its window opens again.
//!
//! An agent that fills its terminal asks with a list, and the user chooses with the arrows. When the window closes and opens, the terminal is
//! new and gets the picture from the program. If it does not take the keyboard, or if the picture leaves out how the agent wants its keys and
//! its wheel, the list seems frozen until somebody clicks into it. The mock draws such a list, and moves its mark only by what reaches it.
use crate::agents::Desk;
use crate::board::column_id;
use crate::echoes::has_drawn;
use crate::expect::poll;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{scrollback, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Fullscreen TUI select prompt - input/focus survives a scrollback replay > arrow-key navigation reaches the PTY and tracks the highlight, including immediately after a dialog reattach with no manual re-focus",
    chooses_after_opening_again,
)]);

const FIRST: &str = "> First option";
const SECOND: &str = "> Second option";
const THIRD: &str = "> Third option";
/// What a terminal gets to change to the screen of a program that fills it.
const WHOLE_SCREEN: &str = "\u{1b}[?1049h";

/// Whether keys go to the terminal of the open window. That of the panel looks the same, so its place counts too.
const HAS_KEYS: &str = "() => document.activeElement
  ?.matches('[data-testid=\"task-detail-dialog\"] .xterm-helper-textarea') ?? false";

fn window(page: &Page) -> Locator {
    page.locator("[data-testid=\"task-detail-dialog\"]").first()
}

#[track_caller]
fn open_window(page: &Page, task: &str) {
    page.locator(&format!("[data-task-id=\"{task}\"]"))
        .first()
        .click();
    window(page).wait_visible(5_000);
}

/// Closes it with Escape. The key goes to the page itself, because the terminal would take it for the agent.
#[track_caller]
fn close_window(page: &Page) {
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    window(page).wait_detached(5_000);
}

/// Waits until the terminal shows this. It gives only what it shows now, so a mark that has moved on is not in it.
#[track_caller]
fn wait_until_shown(page: &Page, session: &str, words: &str) {
    poll(|| scrollback(page, session))
        .timeout(10_000)
        .until(|text| text.contains(words));
}

/// Turns the wheel over the terminal further than the list is long. Each turn is one report to the agent.
#[track_caller]
fn turn_wheel(page: &Page, by: f64) {
    for _ in 0..3 {
        page.mouse_wheel(0.0, by);
    }
}

fn chooses_after_opening_again() {
    set_timeout(135_000);
    let desk = Desk::start_with(
        "terminal-fullscreen-select-replay-focus",
        &["claude"],
        "default",
        &[("MOCK_CLAUDE_FULLSCREEN_SELECT", "1")],
    );
    let page = &desk.page;
    let column = column_id(page, "Executing");
    let task = desk.task_in("Asks with a list", "Its window closes and opens", &column);
    let session = wait_for_task_session(page, &task, 30_000);
    poll(|| has_drawn(page, &session))
        .timeout(30_000)
        .to_be(true);
    wait_until_shown(page, &session, FIRST);

    open_window(page, &task);
    let window = window(page);
    window
        .locator("[data-testid=\"launch-overlay\"]")
        .wait_hidden(30_000);
    let terminal = window.locator(".xterm").first();
    terminal.click();
    poll(|| page.evaluate(HAS_KEYS)).to_be(true);
    page.press("ArrowDown");
    wait_until_shown(page, &session, SECOND);

    close_window(page);
    open_window(page, &task);
    assert!(scrollback(page, &session).contains(WHOLE_SCREEN));
    // Nobody clicks into it. A key that comes before the terminal would go to the board, and a person types at once.
    page.wait_for_function(HAS_KEYS, (), 3_000);
    page.press("ArrowDown");
    wait_until_shown(page, &session, THIRD);

    let place = terminal.bounding_box();
    page.mouse_move(place.x + place.width / 2.0, place.y + place.height / 2.0);
    turn_wheel(page, -120.0);
    wait_until_shown(page, &session, FIRST);
    turn_wheel(page, 120.0);
    wait_until_shown(page, &session, THIRD);

    page.press("Enter");
    wait_until_shown(page, &session, "MOCK_CLAUDE_SELECTED:2");
}
