//! Ctrl+Shift+M and Ctrl+Shift+W are for the window in front alone. A window below the Command Terminal stays as it is.
use super::{Window, expect_round, expect_square, frame_of, launch};
use crate::board::let_any_close_finish;
use crate::expect::expect;
use crate::layout_change::expect_no_frame_hold;
use crate::locator::{Find, Locator};
use crate::monitor_writes::{self, Task, open_monitor, session_id_of};
use crate::one_agent::SESSION;
use crate::page::Page;
use crate::terminal::open_command_terminal;

const MAXIMIZE: &str = "Control+Shift+M";
const CLOSE: &str = "Control+Shift+W";

/// Opens the Command Terminal, and makes it large by the keys.
#[track_caller]
fn maximize_command_terminal(page: &Page) -> Locator {
    open_command_terminal(page);
    let panel = page.get_by_test_id("command-terminal-panel");
    expect(&panel).to_be_visible();
    page.press(MAXIMIZE);
    expect(&panel).to_have_attribute("data-maximized", "true");
    panel
}

/// Hides the Command Terminal by the keys. A window that closed with it is gone when this is over.
#[track_caller]
fn hide(page: &Page, panel: &Locator) {
    page.press(CLOSE);
    expect(panel).to_be_hidden();
    let_any_close_finish(page);
}

/// With nothing over it, the window takes the keys.
#[track_caller]
fn expect_toggles(page: &Page, frame: &Locator) {
    page.press(MAXIMIZE);
    expect_square(frame);
    page.press(MAXIMIZE);
    expect_round(frame);
}

pub fn over_a_task() {
    let window = Window::open();
    let page = &window.page;
    window.dialog().wait_visible(5_000);
    let frame = window.frame();
    expect_round(&frame);

    let panel = maximize_command_terminal(page);
    expect_no_frame_hold(page, 3_000);
    expect_round(&frame);
    hide(page, &panel);
    expect(&window.dialog()).to_be_visible();
}

pub fn over_a_conversation() {
    let page = launch();
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setConversationSessionId(id); }",
        SESSION,
    );
    let conversation = page.get_by_test_id("conversation-window");
    expect(&conversation).to_be_visible();
    let frame = frame_of(&page, &conversation);
    expect_round(&frame);
    expect_toggles(&page, &frame);

    let panel = maximize_command_terminal(&page);
    expect_round(&frame);
    hide(&page, &panel);
    expect(&conversation).to_be_visible();

    page.press(CLOSE);
    expect(&conversation).to_have_count(0);
}

/// The Monitor shows the tasks of all projects, so no Command Terminal opens there, and the keys stay with the window.
pub fn in_the_monitor() {
    let task = Task {
        id: "task-monitor-shortcuts",
        display_id: 61,
        title: "Monitor shortcuts task",
        lane: "Executing",
        session: true,
        ..Task::default()
    };
    let card = format!(r#"[data-session-id="{}"]"#, session_id_of(task.id));
    let page = monitor_writes::launch(&[task], false, "");
    open_monitor(&page);
    let monitor = page.get_by_test_id("monitor-page");
    monitor
        .locator(&card)
        .get_by_test_id("monitor-card-title")
        .click();
    let frame = page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#);
    expect(&frame).to_have_count(1);
    expect_round(&frame);
    expect_toggles(&page, &frame);

    page.press("Control+Shift+P");
    page.press(MAXIMIZE);
    expect_square(&frame);
    expect(&page.get_by_test_id("command-terminal-panel")).to_have_count(0);
    expect(&monitor).to_be_visible();
    page.press(MAXIMIZE);
    expect_round(&frame);
    page.press(CLOSE);
    expect(&frame).to_have_count(0);
}
