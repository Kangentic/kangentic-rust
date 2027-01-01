//! A click beside the task windows closes them, as the user has set it: never (`off`), only when there is one (`single`), the one in
//! front (`focused`) or all. Without these a click on a control, a drag or a click in an open menu could close a window too, or typed
//! text could be thrown away unasked.
use serde_json::json;

use crate::board::{set_light_dismiss, wait_for_sessions};
use crate::expect::expect;
use crate::light_dismiss::{
    DOWN, UP, clean_click, expect_still_open, open_window, poll_windows, send, windows,
};
use crate::locator::{Button, Click, Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "window light-dismiss (click-outside-to-close) > single: one floating window is closed by a clean empty-board click",
        single_with_one,
    ),
    (
        "window light-dismiss (click-outside-to-close) > single: two windows open - empty-board click closes NOTHING",
        single_with_two,
    ),
    (
        "window light-dismiss (click-outside-to-close) > off: one window open - empty-board click does nothing",
        off,
    ),
    (
        "window light-dismiss (click-outside-to-close) > focused: two windows open - empty-board click closes the focused one (count 2 -> 1)",
        focused,
    ),
    (
        "window light-dismiss (click-outside-to-close) > all: two windows open - empty-board click closes all (count -> 0)",
        all,
    ),
    (
        "window light-dismiss (click-outside-to-close) > clicking a CARD opens a second window and does NOT dismiss the first",
        card,
    ),
    (
        "window light-dismiss (click-outside-to-close) > layer guard: right-click opens TaskContextMenu; empty-board click dismisses menu but NOT the window",
        open_menu,
    ),
    (
        "window light-dismiss (click-outside-to-close) > drag-release on empty board (> 4px) does NOT dismiss the window",
        drag_on_the_board,
    ),
    (
        "window light-dismiss (click-outside-to-close) > a click on a toast's text over the empty board does NOT dismiss",
        text_of_a_toast,
    ),
    (
        "window light-dismiss (click-outside-to-close) > a press is a click up to 4px of straight travel and a drag past it, however the pointer got there",
        click_or_drag,
    ),
    (
        "window light-dismiss (click-outside-to-close) > unsaved-edits guard: dirty edit form triggers ConfirmDialog instead of silently closing",
        unsaved_edit,
    ),
    (
        "window light-dismiss (click-outside-to-close) > clicking a column header (an action) does NOT dismiss the window",
        column_header,
    ),
    (
        "window light-dismiss (click-outside-to-close) > clicking the board toolbar dead space DOES dismiss the lone window",
        toolbar,
    ),
    (
        "window light-dismiss (click-outside-to-close) > clicking a project sidebar row (cursor-pointer, no marker) does NOT dismiss",
        project_row,
    ),
    (
        "window light-dismiss (click-outside-to-close) > clicking outside every layer scope (an overlay/backdrop region) does NOT dismiss",
        outside_of_all,
    ),
    (
        "window light-dismiss (click-outside-to-close) > sidebar dead space DOES dismiss the lone window",
        sidebar,
    ),
    (
        "window light-dismiss (click-outside-to-close) > status bar dead space DOES dismiss the lone window",
        status_bar,
    ),
    (
        "window light-dismiss (click-outside-to-close) > the sidebar resize handle (a drag target) does NOT dismiss",
        sidebar_handle,
    ),
    (
        "window light-dismiss (click-outside-to-close) > the terminal resize handle (a drag target) does NOT dismiss",
        terminal_handle,
    ),
    (
        "window light-dismiss (click-outside-to-close) > an open overlay layer does NOT dismiss the window beneath it",
        under_settings,
    ),
    (
        "window light-dismiss (click-outside-to-close) > middle-click on the window header closes it, even with the policy off",
        middle_click,
    ),
    (
        "window light-dismiss (click-outside-to-close) > middle-click on the header of a dirty edit form shows the discard confirm",
        middle_click_with_edit,
    ),
]);

/// The body of the first column. The columns fill the board, so a user who clicks the empty board clicks one of them.
const BOARD: &str = "[data-swimlane-name]";

/// The app with the windows of these tasks open. Task Alpha and Task Beta have an agent that runs. Task Gamma opens on its form.
#[track_caller]
fn open(policy: &str, titles: &[&str]) -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        task: json!({ "title": "Task Alpha" }),
        after: include_str!("seeds/window_click_outside_close.js").to_owned(),
        ..OneAgent::default()
    }
    .launch();
    wait_for_sessions(&page);
    set_light_dismiss(&page, policy);
    for (before, title) in titles.iter().enumerate() {
        open_window(&page, title);
        poll_windows(&page, before + 1);
    }
    page
}

#[track_caller]
fn open_alpha() -> Page {
    open("single", &["Task Alpha"])
}

/// A click on this element closes the only window.
#[track_caller]
fn expect_closes(selector: &str) {
    let page = open_alpha();
    clean_click(&page, selector);
    poll_windows(&page, 0);
}

/// A click on this element does not.
#[track_caller]
fn expect_keeps(selector: &str) {
    let page = open_alpha();
    clean_click(&page, selector);
    expect_still_open(&page, 1, "Task Beta");
}

/// The card of Task Beta.
fn beta(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Task Beta")
        .first()
}

fn title_field(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

/// The question whether to throw an edit away.
fn question(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-unsaved-confirm")
}

#[track_caller]
fn answer(page: &Page, words: &str) {
    page.locator(&format!("button:has-text(\"{words}\")"))
        .click();
}

#[track_caller]
fn middle_click_header(page: &Page) {
    page.get_by_test_id("task-detail-titlebar")
        .first()
        .click_with(Click {
            button: Button::Middle,
            ..Click::default()
        });
}

fn single_with_one() {
    expect_closes(BOARD);
}

fn single_with_two() {
    let page = open("single", &["Task Alpha", "Task Beta"]);
    clean_click(&page, BOARD);
    expect_still_open(&page, 2, "Task Gamma");
}

fn off() {
    let page = open("off", &["Task Alpha"]);
    clean_click(&page, BOARD);
    expect_still_open(&page, 1, "Task Beta");
}

fn focused() {
    let page = open("focused", &["Task Alpha", "Task Beta"]);
    clean_click(&page, BOARD);
    poll_windows(&page, 1);
    // The window that is left is in front now. If it were not, no click could ever close it.
    clean_click(&page, BOARD);
    poll_windows(&page, 0);
}

fn all() {
    let page = open("all", &["Task Alpha", "Task Beta"]);
    clean_click(&page, BOARD);
    poll_windows(&page, 0);
}

fn card() {
    let page = open_alpha();
    beta(&page).click();
    poll_windows(&page, 2);
}

fn open_menu() {
    let page = open_alpha();
    beta(&page).right_click();
    let menu = page.get_by_test_id("context-edit-task");
    menu.wait_visible(3_000);
    // The menu closes at `mousedown`. The windows look at the pointer events, and a menu was open as the button went down.
    send(&page, BOARD, &[DOWN, ("mousedown", 200, 700, 1), UP]);
    menu.wait_hidden(3_000);
    expect_still_open(&page, 1, "Task Beta");
}

fn drag_on_the_board() {
    let page = open_alpha();
    send(&page, BOARD, &[DOWN, ("pointerup", 210, 700, 1)]);
    expect_still_open(&page, 1, "Task Beta");
}

/// The notice lets the press through, so the board gets it. Only the place tells that the user pressed a notice.
fn text_of_a_toast() {
    let page = open_alpha();
    page.evaluate(
        "() => {
          window.__zustandStores.toast.getState().addToast({
            title: 'Update ready', message: 'Version 9.9.9 is ready.', persistent: true,
          });
        }",
    );
    let text = page.get_by_test_id("toast-body");
    expect(&text).to_be_visible();
    let on_text = text.evaluate(
        "(element) => {
          const box = element.getBoundingClientRect();
          return [Math.round(box.left + box.width / 2), Math.round(box.top + box.height / 2)];
        }",
    );
    let (x, y): (i32, i32) = serde_json::from_value(on_text).expect("two numbers");
    send(
        &page,
        BOARD,
        &[("pointerdown", x, y, 1), ("pointerup", x, y, 1)],
    );
    expect_still_open(&page, 1, "Task Beta");

    // Clear of the notice the same column closes it.
    clean_click(&page, BOARD);
    poll_windows(&page, 0);
    expect(&text).to_be_visible();
}

fn click_or_drag() {
    set_timeout(45_000);
    let page = open_alpha();
    let open_again = || {
        open_window(&page, "Task Alpha");
        poll_windows(&page, 1);
    };
    let close = || {
        page.press("Control+Shift+W");
        windows(&page).wait_detached(5_000);
    };

    // Four pixels are still a click.
    send(&page, BOARD, &[DOWN, ("pointerup", 204, 700, 1)]);
    poll_windows(&page, 0);

    // Three to the side and three down are more than four in a straight line.
    open_again();
    send(&page, BOARD, &[DOWN, ("pointerup", 203, 703, 1)]);
    expect_still_open(&page, 1, "Task Beta");
    close();

    // Away and back again is a drag, although it ends where it began.
    open_again();
    let away = ("pointermove", 210, 700, 1);
    let back = ("pointermove", 200, 700, 1);
    send(&page, BOARD, &[DOWN, away, back, UP]);
    expect_still_open(&page, 1, "Task Beta");
    close();

    // Another pointer that moves has nothing to do with this press.
    open_again();
    send(&page, BOARD, &[DOWN, ("pointermove", 210, 700, 2), UP]);
    poll_windows(&page, 0);
}

fn unsaved_edit() {
    let page = open("single", &["Task Gamma"]);
    title_field(&page).wait_visible(3_000);
    title_field(&page).fill("Task Gamma (modified)");
    clean_click(&page, BOARD);
    question(&page).wait_visible(5_000);
    poll_windows(&page, 1);

    answer(&page, "Keep editing");
    question(&page).wait_hidden(5_000);
    page.press("Escape");
    question(&page).wait_visible(5_000);
    answer(&page, "Discard");
    poll_windows(&page, 0);
}

/// It opens the settings of the column, and is marked as nothing to dismiss on.
fn column_header() {
    expect_keeps("[data-swimlane-name] [data-no-dismiss]");
}

/// The strip itself, between its buttons.
fn toolbar() {
    expect_closes(r#"[data-testid="view-toggle"]"#);
}

/// It has no mark. Only the hand that the pointer becomes over it says that it can be clicked.
fn project_row() {
    expect_keeps(r#"[data-testid^="project-row-"]"#);
}

/// All that lies over the app, such as a dialog, is outside of what is marked as a layer, like `body`. So a new one can close no
/// window behind it.
fn outside_of_all() {
    expect_keeps("body");
}

/// Below the projects.
fn sidebar() {
    expect_closes(r#"[data-testid="sidebar-project-list"]"#);
}

/// It lies outside of the rest of the app, and has a mark of its own.
fn status_bar() {
    expect_closes(r#"[data-testid="app-status-bar"]"#);
}

/// The pointer over it is an arrow for sizes and no hand, so it needs the mark.
fn sidebar_handle() {
    expect_keeps(r#"[data-testid="sidebar-resize-handle"]"#);
}

fn terminal_handle() {
    // The window of a task with an agent takes the terminal, and the panel closes with its handle. This task has none.
    let page = open("single", &["Task Gamma"]);
    clean_click(&page, r#"[data-testid="terminal-resize-handle"]"#);
    expect_still_open(&page, 1, "Task Alpha");
}

fn under_settings() {
    let page = open_alpha();
    let settings = page.get_by_test_id("settings-panel");
    page.get_by_test_id("settings-button").click();
    settings.wait_visible(3_000);
    // The room below the tabs of the settings.
    clean_click(&page, r#"[data-testid="settings-tab-list"]"#);
    // The status bar can still be reached, and the user cannot see the window behind the settings.
    clean_click(&page, r#"[data-testid="app-status-bar"]"#);
    page.press("Escape");
    settings.wait_hidden(3_000);
    // Without the settings a card can be clicked again.
    expect_still_open(&page, 1, "Task Beta");
}

/// It is like the close button, whatever a click beside the window does.
fn middle_click() {
    let page = open("off", &["Task Alpha"]);
    middle_click_header(&page);
    poll_windows(&page, 0);
}

fn middle_click_with_edit() {
    let page = open("single", &["Task Gamma"]);
    title_field(&page).wait_visible(3_000);
    title_field(&page).fill("Task Gamma (middle-click edit)");
    middle_click_header(&page);
    question(&page).wait_visible(3_000);
    poll_windows(&page, 1);
    answer(&page, "Discard");
    poll_windows(&page, 0);
}
