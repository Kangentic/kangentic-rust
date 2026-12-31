//! A click on the empty board closes the window of a task, and its agent works on. The window that opens again shows the same terminal.
use serde_json::json;

use crate::agents::Desk;
use crate::expect::expect;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{scrollback, sessions_of, wait_for_task_scrollback, wait_for_task_session};
use crate::steps::set_timeout;
use crate::terminal_text::id_after;

pub const FILE: File = File::free(&[(
    "Window light-dismiss - PTY survival after dismiss and reopen > light-dismiss releases the dialog claim without killing the PTY; reopening reattaches",
    survives_its_window,
)]);

/// The task's sessions that run.
fn running_of(page: &Page, task: &str) -> Vec<String> {
    let rows = sessions_of(page, task).into_iter();
    rows.filter(|row| row.status == "running")
        .map(|row| row.id)
        .collect()
}

/// A click on a column where nothing is. It goes to the column itself, because the mouse could meet a card or the window.
fn click_empty_board(page: &Page) {
    page.evaluate(
        "() => {
          const column = document.querySelector('[data-swimlane-name]');
          if (!column) throw new Error('There is no column');
          const how = { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerId: 1, clientX: 300, clientY: 600 };
          column.dispatchEvent(new PointerEvent('pointerdown', how));
          column.dispatchEvent(new PointerEvent('pointerup', { ...how, buttons: 0 }));
        }",
    );
}

fn survives_its_window() {
    set_timeout(135_000);
    let desk = Desk::start("window-light-dismiss-pty-survival", &["claude"], "default");
    let page = &desk.page;
    let title = "Survives its window";
    let task = desk.plan(title, "Verify PTY is not killed by light-dismiss");
    let session = wait_for_task_session(page, &task, 15_000);
    let marker = "MOCK_CLAUDE_SESSION:";
    let text = wait_for_task_scrollback(page, &task, marker, 15_000).text;
    let conversation = id_after(&text, marker).expect("a conversation");
    page.evaluate_with(
        "(settings) => window.electronAPI.config.set(settings)",
        json!({ "windowLightDismiss": "single" }),
    );

    let windows = page.locator("[data-testid=\"task-detail-dialog\"]");
    let card = page
        .locator(&format!("[data-task-id=\"{task}\"]"))
        .locator(&format!("text={title}"))
        .first();
    card.click();
    expect(&windows).to_have_count(1);
    click_empty_board(page);
    expect(&windows).to_have_count(0);
    assert_eq!(running_of(page, &task), [session.as_str()]);

    card.click();
    expect(&windows).to_have_count(1);
    expect(&windows.locator(".xterm-screen").first()).to_be_visible();
    assert_eq!(running_of(page, &task), [session.as_str()]);
    assert!(scrollback(page, &session).contains(&format!("{marker}{conversation}")));
}
