//! A task in a window of its own: when that window closes, its page ends. Without these it closes before a delete or a move has reached the
//! core, or takes the notice of a failure along, and the user believes that it worked.
//!
//! The window only asks to be closed here, and the mock writes that down. So its page is there afterwards too.
use serde_json::json;

use crate::app::{fill, open_app};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::monitor_writes::{
    Asked, PROJECT_ID, Task, calls, delete_calls, move_projects, session_id_of,
};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "A write from a task's own window > a rejected Move to, Archive, Send to Backlog or Delete leaves the window open with a toast",
        refused_writes,
    ),
    (
        "A write from a task's own window > Archive closes the window only once the move lands",
        archive,
    ),
    (
        "A write from a task's own window > Send to Backlog closes the window only once the demote lands",
        send_to_backlog,
    ),
    (
        "A write from a task's own window > a confirmed Delete puts its confirm away, ends the session, then closes the window once the delete lands",
        confirmed_delete,
    ),
    (
        "A write from a task's own window > restoring an archived task keeps the window until the restore lands",
        restore,
    ),
]);

const TASK_ID: &str = "task-own-window";

/// A task with an agent that runs.
fn live_task() -> Task {
    Task {
        id: TASK_ID,
        display_id: 71,
        title: "Task in its own window",
        lane: "Executing",
        session: true,
        worktree: true,
        ..Task::default()
    }
}

struct Window {
    page: Page,
    dialog: Locator,
    menu: Locator,
}

impl Window {
    /// Without the question, Delete and Send to Backlog are one click each.
    #[track_caller]
    fn open(task: &Task, skip_delete_confirm: bool) -> Self {
        let seed = json!({ "tasks": [task], "skipDeleteConfirm": skip_delete_confirm });
        let seed = fill(
            include_str!("../monitor_writes.js"),
            &[("SEED", &seed.to_string())],
        );
        let params = json!({
            "taskId": task.id,
            "projectId": PROJECT_ID,
            "taskDisplayId": task.display_id,
            "taskTitle": task.title,
        });
        let own_window = fill(
            include_str!("seeds/task_window_write_then_close.js"),
            &[("PARAMS", &params.to_string())],
        );
        let how = Open {
            size: Some((1200, 820)),
            ..Open::default()
        };
        let page = open_app(&how, &[&seed, &own_window]);
        let dialog = page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(15_000);
        Self {
            menu: page.get_by_role(&Role::of("menu")),
            page,
            dialog,
        }
    }

    /// The next call of this function of the bridge, such as `tasks.move`, waits until `let_go` or `refuse`.
    #[track_caller]
    fn hold_next(&self, write: &str) {
        self.page.evaluate_with(
            "(name) => {
              const [namespace, method] = name.split('.');
              const bridge = window.electronAPI[namespace];
              const original = bridge[method];
              window.__heldWrites ??= {};
              // One of the same name that is over would look like this one.
              delete window.__heldWrites[name];
              bridge[method] = (...given) => {
                bridge[method] = original;
                return new Promise((resolve, reject) => {
                  window.__heldWrites[name] = (failure) => {
                    if (failure) reject(new Error(failure));
                    else resolve(original(...given));
                  };
                });
              };
            }",
            write,
        );
    }

    /// The write was called, and waits.
    #[track_caller]
    fn expect_held(&self, write: &str) {
        let is_held = || {
            self.page.evaluate_with(
                "(name) => typeof window.__heldWrites?.[name] === 'function'",
                write,
            )
        };
        poll(is_held).to_be(true);
    }

    /// The write waits, and the window with it.
    #[track_caller]
    fn expect_open_while_held(&self, write: &str) {
        self.expect_held(write);
        assert_eq!(self.closes(), 0);
    }

    #[track_caller]
    fn let_go(&self, write: &str) {
        self.page
            .evaluate_with("(name) => { window.__heldWrites[name](); }", write);
    }

    #[track_caller]
    fn refuse(&self, write: &str) {
        self.page.evaluate_with(
            "(name) => { window.__heldWrites[name]('refused by the mock'); }",
            write,
        );
    }

    /// How often the window has asked to be closed, as of now.
    #[track_caller]
    fn closes(&self) -> u32 {
        self.page.read(
            "() => window.__mockWindowControls.getCalls().filter((call) => call === 'close').length",
            (),
        )
    }

    #[track_caller]
    fn expect_closed(&self) {
        poll(|| self.closes()).to_be(1);
    }

    #[track_caller]
    fn open_menu(&self) {
        self.dialog
            .get_by_role(&Role::named("button", "Actions"))
            .click();
    }

    #[track_caller]
    fn choose(&self, item: &str) {
        self.open_menu();
        self.menu.get_by_text_exactly(item).click();
    }

    #[track_caller]
    fn choose_backlog(&self) {
        self.open_menu();
        self.page.get_by_test_id("send-to-backlog-btn").click();
    }

    #[track_caller]
    fn move_to_code_review(&self) {
        self.open_menu();
        let items = self.menu.locator("button");
        items.having_text("Move to").hover();
        items.having_text("Code Review").click();
    }

    /// A notice tells the failure, none tells a success, and the window stays.
    #[track_caller]
    fn expect_failure(&self, title: &str, success: &str) {
        let failure = self.page.get_by_test_id("toast").having_text(title);
        expect(&failure).to_have_count(1);
        expect(&failure.get_by_test_id("toast-title")).to_have_text(title);
        assert_eq!(toast_count_right_now(&self.page, success), 0);
        assert_eq!(self.closes(), 0);
        expect(&self.dialog).to_be_visible();
    }

    #[track_caller]
    fn assert_one_toast(&self) {
        assert_eq!(toast_count_right_now(&self.page, ""), 1);
    }
}

fn refused_writes() {
    let window = Window::open(&live_task(), true);
    window.hold_next("tasks.move");
    window.move_to_code_review();
    window.expect_held("tasks.move");
    // The window stays during the write, so a menu that is still open would take a second click.
    expect(&window.menu).to_have_count(0);
    window.refuse("tasks.move");
    window.expect_failure("Couldn't move task", "Task moved");
    window.assert_one_toast();

    window.hold_next("tasks.move");
    window.choose("Archive");
    window.expect_open_while_held("tasks.move");
    window.refuse("tasks.move");
    window.expect_failure("Couldn't archive task", "Task archived");

    window.hold_next("backlog.demote");
    window.choose_backlog();
    window.expect_open_while_held("backlog.demote");
    window.refuse("backlog.demote");
    window.expect_failure("Couldn't send to backlog", "Sent to backlog");

    // The last one, because it ends the agent before the core refuses it.
    window.hold_next("tasks.delete");
    window.choose("Delete");
    window.expect_open_while_held("tasks.delete");
    window.refuse("tasks.delete");
    window.expect_failure("Couldn't delete task", "Task deleted");
}

fn archive() {
    let window = Window::open(&live_task(), true);
    window.hold_next("tasks.move");
    window.choose("Archive");
    window.expect_open_while_held("tasks.move");
    window.let_go("tasks.move");
    window.expect_closed();
    assert_eq!(move_projects(&window.page), [Some(PROJECT_ID.to_owned())]);
}

fn send_to_backlog() {
    let window = Window::open(&live_task(), true);
    window.hold_next("backlog.demote");
    window.choose_backlog();
    window.expect_open_while_held("backlog.demote");
    window.let_go("backlog.demote");
    window.expect_closed();
    assert_eq!(
        calls(&window.page, Asked::Demote),
        [(TASK_ID.to_owned(), Some(PROJECT_ID.to_owned()))]
    );
}

fn confirmed_delete() {
    let window = Window::open(&live_task(), false);
    // Before the window knows of the agent, a delete would have none to end.
    let status = || {
        window.page.evaluate_with(
            "(id) => window.__zustandStores?.session?.getState().sessions.find((one) => one.id === id)?.status",
            session_id_of(TASK_ID),
        )
    };
    poll(status).to_be("running");

    window.hold_next("sessions.kill");
    window.hold_next("tasks.delete");
    window.choose("Delete");
    let heading = window
        .page
        .get_by_role(&Role::named("heading", "Delete task"));
    let question = window.page.locator("[data-base-dialog]").having(&heading);
    question
        .get_by_role(&Role::exactly("button", "Delete"))
        .click();
    window.expect_held("sessions.kill");
    // The window stays during both writes, so a question that is still there would take a second Delete.
    expect(&question).to_have_count(0);
    assert_eq!(window.closes(), 0);
    assert_eq!(delete_calls(&window.page, TASK_ID), 0);

    window.let_go("sessions.kill");
    window.expect_open_while_held("tasks.delete");
    window.let_go("tasks.delete");
    window.expect_closed();
    assert_eq!(delete_calls(&window.page, TASK_ID), 1);
}

fn restore() {
    let task = Task {
        lane: "Done",
        session_status: Some("suspended"),
        archived: true,
        ..live_task()
    };
    let window = Window::open(&task, true);
    window.hold_next("tasks.unarchive");
    window.move_to_code_review();
    window.expect_open_while_held("tasks.unarchive");
    window.refuse("tasks.unarchive");
    // To the user a restore is a move.
    window.expect_failure("Couldn't move task", "Task moved");
    window.assert_one_toast();

    window.hold_next("tasks.unarchive");
    window.move_to_code_review();
    window.expect_open_while_held("tasks.unarchive");
    window.let_go("tasks.unarchive");
    window.expect_closed();
}
