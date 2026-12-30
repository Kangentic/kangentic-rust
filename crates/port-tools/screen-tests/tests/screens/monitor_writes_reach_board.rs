//! What a user does to a task in the Agent Monitor, and the board below it.
//!
//! The menu of a row and a task opened there write to the core and not to the board, so the board has to hear of it: at once, when the
//! monitor closes, and when the monitor is a window of its own. The questions before Delete and Backlog are those of a card on the
//! board. `monitor_confirm_and_detail_writes.rs` has the other answers to them, and the writes that fail.
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::monitor_writes::{PROJECT_ID, Task, board_card, launch, open_monitor, session_id_of};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Agent Monitor row menu writes reach the board > Move to on a row of the open project moves the card on the board",
        move_to,
    ),
    (
        "Agent Monitor row menu writes reach the board > Archive on a row of the open project moves the card into Done",
        archive,
    ),
    (
        "Agent Monitor row menu writes reach the board > Delete asks with the board's dialog: Cancel keeps the task, Delete removes it from the board",
        delete,
    ),
    (
        "Agent Monitor row menu writes reach the board > Escape on the Delete dialog closes the dialog and leaves the monitor open",
        escape,
    ),
    (
        "Agent Monitor row menu writes reach the board > Backlog asks for a task with a worktree, then sends it to the backlog instead of deleting it",
        backlog_with_worktree,
    ),
    (
        "Agent Monitor row menu writes reach the board > Backlog on a task with no session or worktree sends it without asking",
        backlog_without_worktree,
    ),
    (
        "Agent Monitor row menu writes reach the board > Move to on a row of another project writes with that project's id",
        move_in_other_project,
    ),
    (
        "a task detail hosted by the Agent Monitor reaches the board > Archive from the monitor-hosted detail moves the card into Done",
        archive_from_detail,
    ),
    (
        "closing the in-app monitor reloads the board > a write that has not settled when the monitor closes shows on the board",
        unsettled_write,
    ),
    (
        "the main window hears about a write from the detached monitor > task:changedInOtherWindow for the open project reloads the board",
        write_in_other_window,
    ),
]);

/// The project on which the board is not open.
const OTHER_PROJECT_ID: &str = "proj-monitor-writes-other";

fn task(id: &'static str, display_id: u32, title: &'static str, lane: &'static str) -> Task {
    Task {
        id,
        display_id,
        title,
        lane,
        ..Task::default()
    }
}

/// The board with one task, and what a user does to it.
struct Board {
    page: Page,
    task: &'static str,
}

impl Board {
    #[track_caller]
    fn with(task: Task) -> Self {
        let id = task.id;
        let page = launch(&[task], false, "");
        Self { page, task: id }
    }

    fn card_in(&self, lane: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-swimlane-name="{lane}"] [data-task-id="{}"]"#,
            self.task
        ))
    }

    fn card(&self) -> Locator {
        board_card(&self.page, self.task)
    }

    #[track_caller]
    fn open_monitor(&self) {
        open_monitor(&self.page);
    }

    #[track_caller]
    fn close_monitor(&self) {
        self.page.get_by_test_id("app-rail-projects").click();
        self.monitor().wait_hidden(10_000);
    }

    fn monitor(&self) -> Locator {
        self.page.get_by_test_id("monitor-page")
    }

    fn row_menu(&self) -> Locator {
        self.page.get_by_test_id("monitor-row-menu")
    }

    /// Opens the menu of the task's row. The panel of the terminals has the id of a session too, so this looks in the monitor.
    #[track_caller]
    fn open_row_menu(&self) -> Locator {
        let row = format!(r#"[data-session-id="{}"]"#, session_id_of(self.task));
        self.monitor().locator(&row).right_click();
        let menu = self.row_menu();
        menu.wait_visible(10_000);
        menu
    }

    #[track_caller]
    fn choose_in_row_menu(&self, id: &str) {
        self.open_row_menu().get_by_test_id(id).click();
    }

    #[track_caller]
    fn move_from_row(&self, lane: &str) {
        self.open_row_menu()
            .get_by_test_id("context-move-to")
            .having_text(lane)
            .click();
    }

    fn delete_dialog(&self) -> Locator {
        self.page.get_by_test_id("delete-task-dialog")
    }

    /// How often the core was asked to delete the task.
    #[track_caller]
    fn delete_calls(&self) -> u32 {
        self.page.read(
            "(id) => window.__mockTaskDeleteCallCount?.[id] ?? 0",
            self.task,
        )
    }

    #[track_caller]
    fn backlog_titles(&self) -> Vec<String> {
        self.page.read(
            "async () => (await window.electronAPI.backlog.list()).map((item) => item.title)",
            (),
        )
    }

    #[track_caller]
    fn expect_in_backlog(&self, title: &str) {
        poll(|| self.backlog_titles()).until(|titles| titles.iter().any(|one| one == title));
    }

    /// The projects that the core was given with each move.
    #[track_caller]
    fn move_projects(&self) -> Vec<Option<String>> {
        self.page
            .read("() => window.__mockMoveProjectIds ?? []", ())
    }

    /// Moves the task in the core, as another window does. This page does not hear of it.
    #[track_caller]
    fn move_unheard(&self) {
        self.page.evaluate_with(
            "async ([taskId, project]) => {
              await window.electronAPI.tasks.move({ taskId, targetSwimlaneId: 'lane-mw-2', targetPosition: 0 }, project);
            }",
            [self.task, PROJECT_ID],
        );
    }
}

fn move_to() {
    let board = Board::with(task("task-mw-move", 41, "Moved from the monitor", "To Do"));
    expect(&board.card_in("To Do")).to_be_visible();
    board.open_monitor();
    board.move_from_row("Executing");
    expect(&board.row_menu()).to_have_count(0);
    assert_eq!(board.move_projects(), [Some(PROJECT_ID.to_owned())]);

    // The monitor still lies over the board.
    expect(&board.card_in("Executing")).to_have_count(1);
    board.close_monitor();
    expect(&board.card_in("Executing")).to_be_visible();
    expect(&board.card_in("To Do")).to_have_count(0);
}

fn archive() {
    let board = Board::with(task(
        "task-mw-archive",
        42,
        "Archived from the monitor",
        "Executing",
    ));
    expect(&board.card_in("Executing")).to_be_visible();
    board.open_monitor();
    board.choose_in_row_menu("context-archive-task");
    expect(&board.row_menu()).to_have_count(0);
    board.close_monitor();
    expect(&board.card_in("Done")).to_be_visible();
    expect(&board.card_in("Executing")).to_have_count(0);
}

fn delete() {
    let board = Board::with(task(
        "task-mw-delete",
        43,
        "Deleted from the monitor",
        "Executing",
    ));
    let dialog = board.delete_dialog();
    board.open_monitor();
    board.choose_in_row_menu("context-delete-task");
    expect(&dialog).to_be_visible();
    expect(&dialog).to_contain_text("Deleted from the monitor");
    dialog.get_by_role(&Role::named("button", "Cancel")).click();
    expect(&dialog).to_have_count(0);
    assert_eq!(board.delete_calls(), 0);

    board.choose_in_row_menu("context-delete-task");
    dialog
        .get_by_role(&Role::exactly("button", "Delete"))
        .click();
    expect(&dialog).to_have_count(0);
    poll(|| board.delete_calls()).to_be(1_u32);
    board.close_monitor();
    expect(&board.card()).to_have_count(0);
}

/// Escape closes the monitor too, but one press does one thing.
fn escape() {
    let board = Board::with(task("task-mw-escape", 45, "Kept by Escape", "Executing"));
    board.open_monitor();
    board.choose_in_row_menu("context-delete-task");
    expect(&board.delete_dialog()).to_be_visible();
    board.page.press("Escape");
    expect(&board.delete_dialog()).to_have_count(0);
    expect(&board.monitor()).to_be_visible();
    assert_eq!(board.delete_calls(), 0);
}

fn backlog_with_worktree() {
    let title = "Sent to the backlog from the monitor";
    let board = Board::with(Task {
        worktree: true,
        ..task("task-mw-backlog", 46, title, "Executing")
    });
    board.open_monitor();
    board.choose_in_row_menu("context-send-to-backlog");
    let dialog = board.page.get_by_test_id("send-to-backlog-dialog");
    expect(&dialog).to_be_visible();
    dialog
        .get_by_role(&Role::named("button", "Send to Backlog"))
        .click();
    expect(&dialog).to_have_count(0);
    board.expect_in_backlog(title);
    assert_eq!(board.delete_calls(), 0);
    board.close_monitor();
    expect(&board.card()).to_have_count(0);
}

fn backlog_without_worktree() {
    let title = "Plain task sent to the backlog";
    let board = Board::with(task("task-mw-backlog-plain", 47, title, "To Do"));
    board.open_monitor();
    board.choose_in_row_menu("context-send-to-backlog");
    expect(&board.row_menu()).to_have_count(0);
    expect(&board.page.get_by_test_id("send-to-backlog-dialog")).to_have_count(0);
    board.expect_in_backlog(title);
    board.close_monitor();
    expect(&board.card()).to_have_count(0);
}

fn move_in_other_project() {
    let board = Board::with(Task {
        other_project: true,
        ..task("task-mw-other", 48, "Task on the other board", "To Do")
    });
    expect(&board.card()).to_have_count(0);
    board.open_monitor();
    board.move_from_row("Executing");
    poll(|| board.move_projects()).to_be([Some(OTHER_PROJECT_ID.to_owned())]);
    board.close_monitor();
    expect(&board.card()).to_have_count(0);
}

fn archive_from_detail() {
    let board = Board::with(Task {
        session: true,
        ..task(
            "task-mw-detail-archive",
            49,
            "Archived from a monitor detail",
            "Executing",
        )
    });
    let page = &board.page;
    expect(&board.card_in("Executing")).to_be_visible();
    board.open_monitor();
    page.locator(&format!(
        r#"[data-session-id="{}"] [data-testid="monitor-card-title"]"#,
        session_id_of(board.task)
    ))
    .click();
    let detail = page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#);
    expect(&detail).to_have_count(1);
    detail
        .get_by_role(&Role::named("button", "Actions"))
        .click();
    page.get_by_role(&Role::of("menu"))
        .get_by_text_exactly("Archive")
        .click();
    expect(&detail).to_have_count(0);
    board.close_monitor();
    expect(&board.card_in("Done")).to_be_visible();
    expect(&board.card_in("Executing")).to_have_count(0);
}

/// A move to Done ends only when its work tree is gone, and the board hears of a write when it ends. Whoever closed the monitor before
/// that saw the card in its old column.
fn unsettled_write() {
    let board = Board::with(task(
        "task-mw-close",
        51,
        "Moved while the monitor was open",
        "To Do",
    ));
    expect(&board.card_in("To Do")).to_be_visible();
    board.open_monitor();
    board.move_unheard();
    expect(&board.card_in("To Do")).to_have_count(1);
    board.close_monitor();
    expect(&board.card_in("Executing")).to_be_visible();
    expect(&board.card_in("To Do")).to_have_count(0);
}

fn write_in_other_window() {
    let board = Board::with(task(
        "task-mw-push",
        50,
        "Moved in the other window",
        "To Do",
    ));
    expect(&board.card_in("To Do")).to_be_visible();
    board.move_unheard();
    expect(&board.card_in("To Do")).to_be_visible();
    // What the core sends to this window after that.
    board.page.evaluate_with(
        "(project) => { window.__mockFireTaskChangedInOtherWindow(project); }",
        PROJECT_ID,
    );
    expect(&board.card_in("Executing")).to_be_visible();
    expect(&board.card_in("To Do")).to_have_count(0);
}
