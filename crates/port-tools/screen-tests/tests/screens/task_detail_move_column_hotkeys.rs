//! Alt+Shift+Right and Alt+Shift+Left move the open task by one column, and its window stays open. Without these a key pressed in a text field
//! or held down moves a task and starts an agent, or a move that failed is told as done. "Move to" in the menu closes the window instead.
use serde_json::{Value, json};

use crate::app::mark_first_output;
use crate::board::{open_also, toast_count_right_now, wait_for_sessions};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task Detail move-column hotkeys > Alt+Shift+Right/Left step the task while the terminal is focused, keeping the window open",
        there_and_back,
    ),
    (
        "Task Detail move-column hotkeys > Alt+Shift+Right is a no-op at the last board column; Alt+Shift+Left still steps",
        last_column,
    ),
    (
        "Task Detail move-column hotkeys > the hotkey is inert while the edit form is open, and fires again after Cancel",
        open_form,
    ),
    (
        "Task Detail move-column hotkeys > a real text field inside the dialog keeps the chord; blurring it lets the chord fire",
        text_fields,
    ),
    (
        "Task Detail move-column hotkeys > a held-key repeat does not fire a move; a fresh press of the same combo does",
        held_key,
    ),
    (
        "Task Detail move-column hotkeys > keepOpen suppresses the success toast when the move fails, and the task rolls back",
        failed_move,
    ),
    (
        "Task Detail move-column hotkeys > a second press while a step is in flight is dropped, not queued",
        second_press,
    ),
    (
        "Task Detail move-column hotkeys > stepping into a confirm-gated column keeps the window open with no success toast",
        column_that_asks_first,
    ),
    (
        "Task Detail move-column hotkeys > the kebab's Move to (keepOpen unset) still closes the window and shows the toast",
        by_the_menu,
    ),
    (
        "Task Detail move-column hotkeys > the hotkey is inert for an archived task, which has no board card and would otherwise close on the archived branch",
        finished_task,
    ),
    (
        "Task Detail move-column hotkeys > the kebab's Move to whose move fails still closes the window and reports only the failure",
        failed_move_by_the_menu,
    ),
    (
        "Task Detail move-column hotkeys > an archived task's Move to whose restore fails reports the failure and no move",
        failed_restore,
    ),
]);

const TITLE: &str = "Task on the move";
/// What the notice of a move that worked says, up to the name of the column.
const MOVED: &str = "\"Task on the move\" is now in";
const RIGHT: &str = "Alt+Shift+ArrowRight";
const LEFT: &str = "Alt+Shift+ArrowLeft";

/// The window of the task.
struct Window {
    page: Page,
    dialog: Locator,
    menu_button: Locator,
}

impl Window {
    /// The app with the task in this column, and a click on its card.
    #[track_caller]
    fn open(lane: &'static str) -> Self {
        let page = app(lane).launch();
        wait_for_sessions(&page);
        page.locator(&format!(r#"[data-swimlane-name="{lane}"]"#))
            .locator(&format!("text={TITLE}"))
            .first()
            .click();
        Self::of(page)
    }

    /// The same, and waits until the header is drawn.
    #[track_caller]
    fn open_with_header(lane: &'static str) -> Self {
        let window = Self::open(lane);
        expect(&window.menu_button).timeout(8_000).to_be_visible();
        window
    }

    /// The window of a finished task. It has no card to click.
    #[track_caller]
    fn open_finished() -> Self {
        let page = OneAgent {
            session: json!({ "status": "suspended" }),
            after: include_str!("seeds/task_detail_move_column_hotkeys.js").to_owned(),
            ..app("Done")
        }
        .launch();
        wait_for_sessions(&page);
        open_also(&page, TASK);
        let window = Self::of(page);
        window.expect_title();
        window
    }

    #[track_caller]
    fn of(page: Page) -> Self {
        let dialog = page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(5_000);
        Self {
            menu_button: dialog.locator(r#"[aria-label="Actions"]"#),
            page,
            dialog,
        }
    }

    #[track_caller]
    fn close(&self) {
        self.page.press("Control+Shift+W");
        expect(&self.dialog).not().timeout(8_000).to_be_visible();
    }

    #[track_caller]
    fn expect_title(&self) {
        expect(&self.dialog.get_by_test_id("task-title-text")).to_have_text(TITLE);
    }

    /// The window is open, on the same task.
    #[track_caller]
    fn expect_still_open(&self) {
        expect(&self.dialog).to_be_visible();
        self.expect_title();
    }

    /// The name of the column that the board shows the task in.
    #[track_caller]
    fn lane(&self) -> Value {
        self.page.evaluate_with(
            "(id) => {
              const { tasks, swimlanes } = window.__zustandStores.board.getState();
              const lane = tasks.find((task) => task.id === id)?.swimlane_id;
              return swimlanes.find((one) => one.id === lane)?.name;
            }",
            TASK,
        )
    }

    #[track_caller]
    fn expect_lane(&self, name: &str) {
        poll(|| self.lane()).timeout(8_000).to_be(name);
    }

    /// How many moves the core was asked for.
    #[track_caller]
    fn moves(&self) -> Value {
        self.page
            .evaluate("() => window.__mockMoveProjectIds?.length ?? 0")
    }

    /// How many finished tasks the core was asked to bring back.
    #[track_caller]
    fn restores(&self) -> u64 {
        self.page.read(
            "() => window.__mockUnarchiveCallIds?.length ?? 0",
            Value::Null,
        )
    }

    /// The core was asked for nothing, and the task is where it was.
    #[track_caller]
    fn assert_not_moved(&self, lane: &str) {
        assert_eq!(self.moves(), 0);
        assert_eq!(self.lane(), lane);
    }

    #[track_caller]
    fn focus_terminal(&self) {
        mark_first_output(&self.page, SESSION);
        let terminal = self.dialog.locator(".xterm-helper-textarea").first();
        terminal.wait_attached(8_000);
        terminal.focus();
    }

    #[track_caller]
    fn move_by_menu(&self, lane: &str) {
        self.menu_button.click();
        let items = self.page.locator(r#"[role="menu"]"#).locator("button");
        let move_to = items.having_text("Move to");
        move_to.wait_visible(5_000);
        move_to.hover();
        let target = items.having_text(lane);
        target.wait_visible(5_000);
        target.click();
    }

    fn toast(&self, words: &str) -> Locator {
        self.page.get_by_test_id("toast").having_text(words)
    }

    /// The notice that the task is in Code Review now.
    #[track_caller]
    fn expect_moved_toast(&self) {
        let toast = self.toast(&format!("{MOVED} Code Review."));
        expect(&toast).to_be_visible();
        expect(&toast.get_by_test_id("toast-title")).to_have_text("Task moved");
    }

    /// Call it when something shows that the move is over.
    #[track_caller]
    fn assert_no_moved_toast(&self) {
        assert_eq!(toast_count_right_now(&self.page, MOVED), 0);
    }
}

fn app(lane: &'static str) -> OneAgent {
    OneAgent {
        lane: Some(lane),
        task: json!({
            "title": TITLE,
            "worktree_path": "/mock/worktrees/move-column",
            "branch_name": "feature/move-column",
            "base_branch": "main",
        }),
        ..OneAgent::default()
    }
}

fn there_and_back() {
    let window = Window::open("Executing");
    // The terminal reads its keys from a text field, which is the one where these keys work.
    window.focus_terminal();
    window.page.press(RIGHT);
    window.expect_lane("Code Review");
    window.expect_still_open();
    let card = window
        .page
        .locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator(&format!("text={TITLE}"));
    expect(&card).to_be_visible();
    window.expect_moved_toast();

    window.page.press(LEFT);
    window.expect_lane("Executing");
    window.expect_still_open();
    window.close();
}

fn last_column() {
    let window = Window::open_with_header("Merge");
    window.page.press(RIGHT);
    window.assert_not_moved("Merge");
    expect(&window.dialog).to_be_visible();

    window.page.press(LEFT);
    window.expect_lane("Testing");
    assert_eq!(window.moves(), 1);
    window.close();
}

fn open_form() {
    let window = Window::open("Executing");
    window.menu_button.click();
    // The columns behind the menu have buttons with this word too.
    window
        .page
        .locator(r#"[role="menu"]"#)
        .locator("text=Edit")
        .click();
    let form = window.dialog.get_by_test_id("task-detail-edit-scroll");
    expect(&form).to_be_visible();
    // Neither the terminal nor a field has the keyboard, so only the open form can stop the key.
    window
        .page
        .evaluate("() => { document.activeElement?.blur(); }");
    window.page.press(RIGHT);
    expect(&form).to_be_visible();
    window.assert_not_moved("Executing");

    window
        .dialog
        .locator("button")
        .having_text("Cancel")
        .click();
    expect(&form).not().to_be_visible();
    window.page.press(RIGHT);
    window.expect_lane("Code Review");
    window.close();
}

fn text_fields() {
    let window = Window::open_with_header("Executing");
    // The window has no field of its own while it shows a task, so the test puts one of each kind into it.
    for make in [
        "(dialog) => { dialog.appendChild(Object.assign(document.createElement('input'), { type: 'text', id: 'probe' })); }",
        "(dialog) => {
          document.getElementById('probe').remove();
          dialog.appendChild(Object.assign(document.createElement('div'), { contentEditable: 'true', id: 'probe' }));
        }",
    ] {
        window.dialog.evaluate(make);
        window.dialog.locator("#probe").focus();
        window.page.press(RIGHT);
        window.assert_not_moved("Executing");
        expect(&window.dialog).to_be_visible();
    }

    window.focus_terminal();
    window.page.press(RIGHT);
    window.expect_lane("Code Review");
    window.close();
}

fn held_key() {
    let window = Window::open_with_header("Executing");
    // By an event, because it tells apart a key that is held from one that is pressed.
    let press = |is_repeat: bool| {
        window.page.evaluate_with(
            "(repeat) => {
              window.dispatchEvent(new KeyboardEvent('keydown', {
                key: 'ArrowRight', code: 'ArrowRight', altKey: true, shiftKey: true, repeat, bubbles: true, cancelable: true,
              }));
            }",
            is_repeat,
        );
    };
    press(true);
    window.assert_not_moved("Executing");
    expect(&window.dialog).to_be_visible();

    press(false);
    window.expect_lane("Code Review");
    assert_eq!(window.moves(), 1);
    window.close();
}

fn failed_move() {
    let window = Window::open_with_header("Executing");
    window
        .page
        .evaluate("() => { window.__mockTaskMoveThrow = 'boom: simulated spawn failure'; }");
    window.page.press(RIGHT);
    let failure = window.toast("Couldn't move task");
    expect(&failure).to_be_visible();
    expect(&failure.get_by_test_id("toast-body")).to_have_text("Boom: simulated spawn failure.");
    // A notice of a move that worked would have come right after this one.
    window.assert_no_moved_toast();
    window.expect_still_open();
    window.expect_lane("Executing");
    window.close();
}

fn second_press() {
    let window = Window::open_with_header("Executing");
    window
        .page
        .evaluate("() => { window.__mockTaskMoveDeferred = true; }");
    window.page.press(RIGHT);
    // The core has been asked, and does not answer yet.
    poll(|| window.moves()).to_be(1);
    window.page.press(RIGHT);
    assert_eq!(window.moves(), 1);

    window
        .page
        .evaluate("() => { window.__mockTaskMoveResolve?.(); }");
    window.expect_lane("Code Review");
    assert_eq!(window.moves(), 1);
    window.close();
}

fn column_that_asks_first() {
    let window = Window::open_with_header("Planning");
    window.page.evaluate(
        "() => {
          window.__mockPendingChangesResult = {
            hasPendingChanges: true, uncommittedFileCount: 2, unpushedCommitCount: 1, currentBranch: null,
          };
        }",
    );
    // To Do would throw this work away.
    window.page.press(LEFT);
    let question = window.page.locator("text=Reset task?");
    expect(&question).to_be_visible();
    assert_eq!(window.moves(), 0);
    window.assert_no_moved_toast();
    window.expect_still_open();

    window
        .page
        .locator(r#"button:has-text("Keep Working")"#)
        .click();
    expect(&question).not().to_be_visible();
    window.expect_lane("Planning");
    expect(&window.dialog).to_be_visible();
    window.close();
}

fn by_the_menu() {
    let window = Window::open("Executing");
    window.move_by_menu("Code Review");
    expect(&window.dialog).not().to_be_visible();
    window.expect_moved_toast();
    window.expect_lane("Code Review");
}

fn finished_task() {
    let window = Window::open_finished();
    let restores = window.restores();
    window.page.press(RIGHT);
    window.page.press(LEFT);
    assert_eq!(window.moves(), 0);
    assert_eq!(window.restores(), restores);
    window.expect_still_open();
    window.dialog.get_by_test_id("task-detail-close").click();
    expect(&window.dialog).not().to_be_visible();
}

fn failed_move_by_the_menu() {
    let window = Window::open("Executing");
    window
        .page
        .evaluate("() => { window.__mockTaskMoveThrow = 'menu move refused by the mock'; }");
    window.move_by_menu("Code Review");
    let failure = window.toast("Menu move refused by the mock");
    expect(&failure).to_be_visible();
    expect(&failure.get_by_test_id("toast-title")).to_have_text("Couldn't move task");
    // The window closes when the move is over, and a notice that it worked would be there by then.
    expect(&window.dialog).not().to_be_visible();
    window.assert_no_moved_toast();
    window.expect_lane("Executing");
}

fn failed_restore() {
    let window = Window::open_finished();
    let restores = window.restores();
    window
        .page
        .evaluate("() => { window.__mockTaskUnarchiveThrow = 'restore refused by the mock'; }");
    window.move_by_menu("Code Review");
    // The reason is that of the core. A page that no longer knew the task would show the same title without asking it.
    let failure = window.toast("Couldn't restore task");
    expect(&failure).to_contain_text("estore refused by the mock");
    expect(&failure).to_have_count(1);
    expect(&window.dialog).not().to_be_visible();
    assert_eq!(window.restores(), restores + 1);
    window.assert_no_moved_toast();
}
