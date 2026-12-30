//! Task windows and the keys that act on the one in front. Without these one key press can close or maximize two windows at once, typed
//! text can be thrown away unasked, or a window can be dragged or sized until nobody can reach it again.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::board::{let_any_close_finish, open_also};
use crate::expect::{expect, poll};
use crate::locator::{Area, Button, Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::must;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "the close button, the close key, Escape and a middle click all ask before an unsaved edit is lost",
        unsaved_edit,
    ),
    (
        "a window closed by button, key, Escape or middle click leaves its agent running",
        agent_goes_on,
    ),
    (
        "a middle click in the body leaves the window open and on a header button closes it",
        middle_click_in_the_body,
    ),
    (
        "when the header click is bound to the back button, a middle click no longer closes the window",
        header_click_on_another_button,
    ),
    (
        "the maximize key and the close key act on the front task window only",
        keys_of_the_front_window,
    ),
    (
        "a second press of the close key while a window is closing leaves the window under it open",
        second_press,
    ),
    (
        "the close key on a New Task dialog with typed text asks before discarding it",
        new_task_with_text,
    ),
    (
        "a create dialog over a task window passes the maximize key and the close key to the window too",
        new_task_over_a_window,
    ),
    (
        "the board and backlog key shows the browser of the front task window and leaves the board where it is",
        browser_of_the_front_window,
    ),
    (
        "the board and backlog key switches the view when the front window cannot show a browser",
        no_browser_to_show,
    ),
    (
        "with the Command Terminal over a task window the shell key starts one shell, the terminals own",
        one_shell,
    ),
    (
        "a header drag released far outside the board leaves the whole window inside it",
        released_outside,
    ),
    (
        "a drag that starts on a header button does not move the window",
        drag_on_a_button,
    ),
    (
        "a window sized from a corner never goes under its smallest size or outside the board",
        sized_from_a_corner,
    ),
    (
        "the line between two of three tiles resizes those two only and keeps both usable",
        line_between_tiles,
    ),
]);

struct Task {
    id: &'static str,
    title: &'static str,
}

const FIRST: Task = Task {
    id: "task-first",
    title: "First window task",
};
const SECOND: Task = Task {
    id: "task-second",
    title: "Second window task",
};
const THIRD: Task = Task {
    id: "task-third",
    title: "Third window task",
};
/// Its window opens on its form.
const TO_DO: Task = Task {
    id: "task-to-do",
    title: "Edit form task",
};

const MAXIMIZE: &str = "ControlOrMeta+Shift+M";
const CLOSE: &str = "ControlOrMeta+Shift+W";
const BOARD_OR_BACKLOG: &str = "ControlOrMeta+Shift+B";

#[track_caller]
fn open() -> Page {
    open_with(true, &json!({}))
}

#[track_caller]
fn open_with(has_browser: bool, hotkeys: &Value) -> Page {
    let page = launch_seeded(&fill(
        include_str!("seeds/window_geometry_gaps.js"),
        &[
            ("HAS_BROWSER", &has_browser.to_string()),
            ("HOTKEYS", &hotkeys.to_string()),
        ],
    ));
    board(&page).wait_visible(15_000);
    page
}

fn board(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Executing"]"#)
}

fn windows(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn window_of(page: &Page, task: &Task) -> Locator {
    windows(page).having_text(task.title)
}

fn frame_of(page: &Page, task: &Task) -> Locator {
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having(&window_of(page, task))
}

/// The terminal in a window or a frame.
fn terminal_in(place: &Locator) -> Locator {
    place.locator(".xterm").first()
}

fn title_field(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

#[track_caller]
fn open_by_card(page: &Page, task: &Task) {
    page.locator(&format!("[data-task-id=\"{}\"]", task.id))
        .click();
}

#[track_caller]
fn open_new_task(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .get_by_text("Add task")
        .click();
    page.get_by_test_id("new-task-dialog")
}

#[track_caller]
fn keep_editing(page: &Page) {
    page.get_by_role(&Role::named("button", "Keep editing"))
        .click();
}

/// Only a maximized window has no round corners.
#[track_caller]
fn expect_maximized(frame: &Locator) {
    expect(frame).to_have_class(pattern("rounded-none", ""));
}

#[track_caller]
fn expect_floating(frame: &Locator) {
    expect(frame).to_have_class(pattern("rounded-lg", ""));
}

/// Clicks whatever is there.
#[track_caller]
fn middle_click(page: &Page, (x, y): (f64, f64)) {
    page.mouse_move(x, y);
    must("the mouse", page.engine().mouse_down(Button::Middle));
    must("the mouse", page.engine().mouse_up(Button::Middle));
}

/// Away from the buttons of the header, and from the edges that size the window.
#[track_caller]
fn middle_click_header(page: &Page) {
    let header = page.get_by_test_id("task-detail-titlebar").bounding_box();
    middle_click(page, (header.x + header.width * 0.3, header.middle().1));
}

#[track_caller]
fn click_close(page: &Page) {
    page.get_by_test_id("task-detail-close").click();
}

#[track_caller]
fn press_close(page: &Page) {
    page.press(CLOSE);
}

#[track_caller]
fn press_escape(page: &Page) {
    // Under the pointer a terminal keeps the key, because Escape also stops an agent.
    page.mouse_move(3.0, 3.0);
    page.press("Escape");
}

const WAYS_TO_CLOSE: [fn(&Page); 4] = [click_close, press_close, press_escape, middle_click_header];

#[track_caller]
fn drag(page: &Page, (x, y): (f64, f64), to: (f64, f64)) {
    page.mouse_move(x, y);
    page.mouse_down();
    // A drag begins with a move over what was pressed, and the first long step can already be off it.
    page.mouse_move(x + 5.0, y + 5.0);
    page.mouse_move_in(to.0, to.1, 12);
    page.mouse_up();
}

/// Puts one window at the right of another, as a drag onto its edge does. They are counted in the order they were opened.
#[track_caller]
fn dock_right(page: &Page, dragged: usize, target: usize) {
    page.evaluate_with(
        "([dragged, target]) => {
          const store = window.__zustandStores.window.getState();
          const ids = Object.keys(store.windows);
          store.dockIntoWindow(ids[dragged], ids[target], 'right');
        }",
        [dragged, target],
    );
}

fn is_inside(area: Area, board: Area) -> bool {
    area.x >= board.x - 1.0
        && area.y >= board.y - 1.0
        && area.right() <= board.right() + 1.0
        && area.bottom() <= board.bottom() + 1.0
}

fn unsaved_edit() {
    let page = open();
    open_by_card(&page, &TO_DO);
    let title = title_field(&page);
    title.fill("Edit form task, changed");
    let question = page.get_by_test_id("task-detail-unsaved-confirm");
    for close in WAYS_TO_CLOSE {
        close(&page);
        expect(&question).to_be_visible();
        keep_editing(&page);
        expect(&question).to_have_count(0);
        expect(&title).to_have_value("Edit form task, changed");
    }
}

fn agent_goes_on() {
    let page = open();
    // Counts what would stop an agent.
    page.evaluate(
        "() => {
          window.__agentStops = 0;
          const { sessions } = window.electronAPI;
          for (const name of ['kill', 'suspend']) {
            const real = sessions[name].bind(sessions);
            sessions[name] = (...args) => { window.__agentStops += 1; return real(...args); };
          }
        }",
    );
    let window = windows(&page);
    for close in WAYS_TO_CLOSE {
        open_by_card(&page, &FIRST);
        let button = r#"[data-testid="header-toggle-session-btn"][data-session-state="active"]"#;
        expect(&window.locator(button)).to_be_visible();
        close(&page);
        expect(&window).to_have_count(0);
    }
    assert_eq!(page.evaluate("() => window.__agentStops"), 0);
}

fn middle_click_in_the_body() {
    let page = open();
    open_by_card(&page, &FIRST);
    let window = windows(&page);
    let screen = window.locator(".xterm-screen").first();
    expect(&screen).to_be_visible();
    middle_click(&page, screen.bounding_box().middle());
    let_any_close_finish(&page);
    // This is surely later than anything the click did.
    page.press(MAXIMIZE);
    expect_maximized(&frame_of(&page, &FIRST));
    expect(&window).to_have_count(1);

    let button = page.get_by_test_id("task-detail-maximize");
    middle_click(&page, button.bounding_box().middle());
    expect(&window).to_have_count(0);
}

fn header_click_on_another_button() {
    let page = open_with(true, &json!({ "panel.closeViaHeaderClick": "Mouse:Back" }));
    open_by_card(&page, &FIRST);
    expect(&windows(&page).locator(".xterm-screen").first()).to_be_visible();
    middle_click_header(&page);
    let_any_close_finish(&page);
    page.press(MAXIMIZE);
    expect_maximized(&frame_of(&page, &FIRST));
    expect(&windows(&page)).to_have_count(1);
}

fn keys_of_the_front_window() {
    let page = open();
    open_by_card(&page, &FIRST);
    open_also(&page, SECOND.id);
    expect(&windows(&page)).to_have_count(2);
    page.press(MAXIMIZE);
    expect_maximized(&frame_of(&page, &SECOND));
    expect_floating(&frame_of(&page, &FIRST));
    page.press(CLOSE);
    expect(&window_of(&page, &SECOND)).to_have_count(0);
    expect(&window_of(&page, &FIRST)).to_have_count(1);
}

fn second_press() {
    let page = open();
    open_by_card(&page, &FIRST);
    open_also(&page, SECOND.id);
    expect(&windows(&page)).to_have_count(2);
    // Both in one call, so that a fast computer cannot end the close between them. The page takes in the first before the second.
    page.evaluate(
        "async () => {
          const isMac = window.electronAPI.platform === 'darwin';
          for (let press = 0; press < 2; press += 1) {
            (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', {
              key: 'W', code: 'KeyW', shiftKey: true, ctrlKey: !isMac, metaKey: isMac, bubbles: true, cancelable: true,
            }));
            await Promise.resolve();
          }
        }",
    );
    expect(&window_of(&page, &SECOND)).to_have_count(0);
    let_any_close_finish(&page);
    expect(&window_of(&page, &FIRST)).to_have_count(1);
}

fn new_task_with_text() {
    let page = open();
    let title = open_new_task(&page).locator(r#"input[placeholder="Task title"]"#);
    title.fill("A half written task");
    page.press(CLOSE);
    let question = page.get_by_text("Discard unsaved changes?");
    expect(&question).to_be_visible();
    keep_editing(&page);
    expect(&question).to_have_count(0);
    expect(&title).to_have_value("A half written task");
}

fn new_task_over_a_window() {
    let page = open();
    open_by_card(&page, &FIRST);
    let frame = frame_of(&page, &FIRST);
    expect_floating(&frame);
    let dialog = open_new_task(&page);
    expect(&dialog).to_be_visible();
    page.press(MAXIMIZE);
    expect(&page.get_by_test_id("dialog-maximize"))
        .to_have_accessible_name(pattern("^Restore", ""));
    expect_maximized(&frame);
    page.press(CLOSE);
    expect(&dialog).to_have_count(0);
    expect(&windows(&page)).to_have_count(0);
}

fn browser_of_the_front_window() {
    let page = open();
    open_by_card(&page, &FIRST);
    open_also(&page, SECOND.id);
    expect(&windows(&page)).to_have_count(2);
    page.press(BOARD_OR_BACKLOG);
    for (task, words) in [(&SECOND, "^Hide browser"), (&FIRST, "^Show browser")] {
        let toggle = window_of(&page, task).get_by_test_id("browser-toggle");
        expect(&toggle).to_have_accessible_description(pattern(words, ""));
    }
    expect(&board(&page)).to_be_visible();
}

fn no_browser_to_show() {
    // The project has none.
    let page = open_with(false, &json!({}));
    open_by_card(&page, &FIRST);
    expect(&terminal_in(&windows(&page))).to_be_visible();
    page.press(BOARD_OR_BACKLOG);
    expect(&board(&page)).to_be_hidden();

    // The window is on its form.
    page.press(BOARD_OR_BACKLOG);
    expect(&board(&page)).to_be_visible();
    page.press(CLOSE);
    open_by_card(&page, &TO_DO);
    expect(&title_field(&page)).to_be_visible();
    page.press(BOARD_OR_BACKLOG);
    expect(&board(&page)).to_be_hidden();
}

fn one_shell() {
    let page = open();
    // Notes for whom each shell is.
    page.evaluate(
        "() => {
          window.__shellOwners = [];
          const { sessions } = window.electronAPI;
          const start = sessions.startShell.bind(sessions);
          sessions.startShell = (...args) => { window.__shellOwners.push(args[1].kind); return start(...args); };
        }",
    );
    open_by_card(&page, &FIRST);
    expect(&terminal_in(&windows(&page))).to_be_visible();
    open_command_terminal(&page);
    expect(&page.get_by_test_id("command-terminal-window")).to_be_visible();
    page.press("ControlOrMeta+Shift+T");
    let shell = page
        .get_by_test_id("command-bar-shell-slot")
        .get_by_test_id("shell-pane");
    expect(&shell).to_be_visible();
    let owners = page.evaluate("() => window.__shellOwners");
    assert_eq!(owners, json!(["command-terminal"]));
    expect(&windows(&page).get_by_test_id("shell-pane")).to_have_count(0);
}

fn released_outside() {
    let page = open();
    open_by_card(&page, &FIRST);
    let frame = frame_of(&page, &FIRST);
    expect_floating(&frame);
    expect(&terminal_in(&frame)).to_be_visible();
    let_any_close_finish(&page);
    let board = page.get_by_test_id("window-overlay").bounding_box();
    // Past an edge the window docks there, so its own edges on that side are those of the board.
    for to in [
        (-600.0, -600.0),
        (2600.0, 1700.0),
        (-600.0, 1700.0),
        (2600.0, -600.0),
    ] {
        let before = frame.bounding_box();
        let title = frame.get_by_test_id("task-title-text").bounding_box();
        drag(&page, title.middle(), to);
        poll(|| frame.bounding_box()).until(|area| {
            let has_moved = [
                area.x - before.x,
                area.y - before.y,
                area.width - before.width,
                area.height - before.height,
            ]
            .iter()
            .any(|by| by.abs() > 20.0);
            let off_side = if to.0 < 0.0 {
                area.x - board.x
            } else {
                board.right() - area.right()
            };
            let off_end = if to.1 < 0.0 {
                area.y - board.y
            } else {
                board.bottom() - area.bottom()
            };
            let is_docked = off_side.abs() <= 2.0 && off_end.abs() <= 2.0;
            has_moved && is_docked && is_inside(*area, board)
        });
    }
}

fn drag_on_a_button() {
    let page = open();
    open_by_card(&page, &FIRST);
    let frame = frame_of(&page, &FIRST);
    expect_floating(&frame);
    expect(&terminal_in(&frame)).to_be_visible();
    let before = frame.bounding_box();
    let button = page.get_by_test_id("task-detail-maximize").bounding_box();
    let (x, y) = button.middle();
    drag(&page, (x, y), (x - 300.0, y + 250.0));
    let after = frame.bounding_box();
    assert!((after.x - before.x).abs() < 2.0, "{before:?} {after:?}");
    assert!((after.y - before.y).abs() < 2.0, "{before:?} {after:?}");

    // By its title it does move, so the first drag was a real one.
    let title = frame.get_by_test_id("task-title-text").bounding_box();
    let (x, y) = title.middle();
    drag(&page, (x, y), (x + 90.0, title.y + 80.0));
    poll(|| frame.bounding_box().y).until(|y| *y > before.y + 30.0);
}

fn sized_from_a_corner() {
    let page = open();
    open_by_card(&page, &FIRST);
    let frame = frame_of(&page, &FIRST);
    expect(&terminal_in(&frame)).to_be_visible();
    let id = frame
        .get_attribute("data-testid")
        .expect("the frame is found by it");
    let id = id.trim_start_matches("window-frame-");
    let corner = page.get_by_test_id(&format!("window-resize-{id}-se"));
    let board = page.get_by_test_id("window-overlay").bounding_box();
    let pull = |to_x: f64, to_y: f64| {
        // This waits until the window stands still, and the pointer would hit the corner.
        corner.hover();
        let (x, y) = corner.bounding_box().middle();
        page.mouse_move(x, y);
        page.mouse_down();
        // A real pointer first moves a pixel. It is still on the corner then, and the drag begins.
        page.mouse_move(x + 1.0, y + 1.0);
        page.mouse_move_in(to_x, to_y, 12);
        page.mouse_up();
    };

    pull(1915.0, 1075.0);
    poll(|| frame.bounding_box()).until(|area| {
        let is_at_the_end = (area.right() - board.right()).abs() <= 2.0
            && (area.bottom() - board.bottom()).abs() <= 2.0;
        is_at_the_end && area.x >= board.x - 1.0 && area.y >= board.y - 1.0
    });

    // The smallest size.
    pull(5.0, 5.0);
    poll(|| frame.bounding_box().width.round()).to_be(650.0);
    poll(|| frame.bounding_box().height.round()).to_be(500.0);
}

fn line_between_tiles() {
    let page = open();
    page.set_viewport_size(2560, 1200);
    open_by_card(&page, &FIRST);
    open_also(&page, SECOND.id);
    open_also(&page, THIRD.id);
    expect(&windows(&page)).to_have_count(3);
    dock_right(&page, 1, 0);
    dock_right(&page, 2, 1);
    // The three take the whole board, so that each two of them have more room than they need.
    page.evaluate(
        "() => { window.__zustandStores.window.getState().setTileTreeRect({ x: 0, y: 0, w: 1, h: 1 }); }",
    );
    let lines = page.locator(r#"[data-testid^="tile-splitter-"]"#);
    expect(&lines).to_have_count(2);
    let frames = [&FIRST, &SECOND, &THIRD].map(|task| frame_of(&page, task));
    for frame in &frames {
        expect(&terminal_in(frame)).to_be_visible();
    }

    let widths = || -> Vec<f64> {
        let width = |frame: &Locator| frame.bounding_box().width.round();
        frames.iter().map(width).collect()
    };
    let before = widths();
    let (one, other) = (lines.first().bounding_box(), lines.last().bounding_box());
    let left = if one.x < other.x { one } else { other };
    let (x, y) = left.middle();
    drag(&page, (x, y), (5.0, y));
    poll(widths).until(|now| now[0] < before[0] - 50.0);
    let after = widths();
    assert!(after[0] >= 649.0, "{before:?} {after:?}");
    assert!(after[1] > before[1] + 50.0, "{before:?} {after:?}");
    assert!((after[2] - before[2]).abs() <= 2.0, "{before:?} {after:?}");
}
