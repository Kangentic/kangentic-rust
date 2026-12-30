//! The Agent Monitor: every answer to its questions, writes that fail, and what a user does in a task that is opened there.
//!
//! A write that fails after the core has done it still has to reach the board, with a notice. Each write names the project of its own
//! task, because the core may have another one open. `monitor_writes_reach_board.rs` has each action of a row when all goes well.
use serde_json::{Value, json};

use crate::app::{mark_first_output, settle_frames};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::monitor_writes::{PROJECT_ID, Task, board_card, launch, open_monitor, session_id_of};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Agent Monitor row menu confirm branches > ticking Don't ask again in the row's Delete dialog stops the question for the next Delete",
        ask_no_more,
    ),
    (
        "Agent Monitor row menu confirm branches > Backlog on a task with a worktree runs without asking once Don't ask again is set",
        backlog_unasked,
    ),
    (
        "Agent Monitor row menu confirm branches > Cancel on the Backlog dialog sends nothing and keeps the card on the board",
        backlog_cancelled,
    ),
    (
        "Agent Monitor row menu confirm branches > a ticked Don't ask again followed by Cancel keeps the task and asks again next time",
        ticked_and_cancelled,
    ),
    (
        "Agent Monitor row menu confirm branches > Enter on the focused button of the Backlog dialog answers once",
        enter_answers_once,
    ),
    (
        "Agent Monitor row menu confirm branches > a Move to that rejects after it committed warns, and the board still shows the committed move",
        failed_move,
    ),
    (
        "Writes from a task detail > Send to Backlog from a monitor-hosted detail of another project is stamped with that project",
        detail_backlog,
    ),
    (
        "Writes from a task detail > Open in new window from a monitor-hosted detail of another project names that project",
        detail_in_new_window,
    ),
    (
        "Writes from a task detail > Delete from a monitor-hosted detail removes the card from the board",
        detail_delete,
    ),
    (
        "Writes from a task detail > a restore from a monitor-hosted detail that rejects after committing still refreshes the detail and the board",
        detail_failed_restore,
    ),
    (
        "Writes from a task detail > a rejected Delete from a monitor-hosted detail says so once",
        detail_failed_delete,
    ),
    (
        "Writes from a task detail > Archive from a monitor-hosted detail whose move rejects after committing still reaches the board",
        detail_failed_archive,
    ),
    (
        "Writes from a task detail > Send to Backlog from a board-hosted detail is stamped with the open project and the card leaves the board",
        board_detail_backlog,
    ),
    (
        "Open on board from an Agent Monitor row > keyboard focus lands in the opened detail's terminal",
        open_on_board,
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

    fn monitor(&self) -> Locator {
        self.page.get_by_test_id("monitor-page")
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

    /// The task's row. The panel of the terminals has the id of a session too, so this looks in the monitor.
    fn row(&self) -> Locator {
        let row = format!(r#"[data-session-id="{}"]"#, session_id_of(self.task));
        self.monitor().locator(&row)
    }

    #[track_caller]
    fn open_row_menu(&self) -> Locator {
        self.row().right_click();
        let menu = self.page.get_by_test_id("monitor-row-menu");
        menu.wait_visible(10_000);
        menu
    }

    #[track_caller]
    fn choose_in_row_menu(&self, id: &str) {
        self.open_row_menu().get_by_test_id(id).click();
    }

    /// Opens the task in the monitor, by the title of its row.
    #[track_caller]
    fn open_detail(&self) -> Locator {
        self.row().get_by_test_id("monitor-card-title").click();
        let detail = self
            .page
            .locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#);
        expect(&detail).to_have_count(1);
        detail
    }

    fn delete_dialog(&self) -> Locator {
        self.page.get_by_test_id("delete-task-dialog")
    }

    fn backlog_dialog(&self) -> Locator {
        self.page.get_by_test_id("send-to-backlog-dialog")
    }

    /// How often the core was asked to delete the task.
    #[track_caller]
    fn delete_calls(&self) -> u32 {
        self.page.read(
            "(id) => window.__mockTaskDeleteCallCount?.[id] ?? 0",
            self.task,
        )
    }

    /// Each task that the core was asked to put into the backlog, with the project it was told.
    #[track_caller]
    fn demote_calls(&self) -> Value {
        self.page.evaluate("() => window.__mockDemoteCalls ?? []")
    }

    /// What `demote_calls` answers when this task went there once.
    fn demoted_in(&self, project: &str) -> Value {
        json!([{ "taskId": self.task, "projectId": project }])
    }

    #[track_caller]
    fn backlog_titles(&self) -> Vec<String> {
        self.page.read(
            "async () => (await window.electronAPI.backlog.list()).map((item) => item.title)",
            (),
        )
    }

    /// The projects that the core was given with each move.
    #[track_caller]
    fn move_projects(&self) -> Vec<Option<String>> {
        self.page
            .read("() => window.__mockMoveProjectIds ?? []", ())
    }

    /// The next move is done, and then fails with these words.
    #[track_caller]
    fn fail_after_move(&self, words: &str) {
        self.page.evaluate_with(
            "(words) => { window.__mockMoveRejectAfterCommit = words; }",
            words,
        );
    }

    /// The setting as the page has it, which is what the next click reads.
    #[track_caller]
    fn asks_no_more(&self) -> Value {
        self.page.evaluate(
            "() => window.__zustandStores?.config?.getState().config.skipDeleteConfirm ?? null",
        )
    }

    /// The setting as the core has saved it.
    #[track_caller]
    fn asks_no_more_as_saved(&self) -> Value {
        self.page.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).skipDeleteConfirm ?? null",
        )
    }

    fn toast(&self, title: &str) -> Locator {
        self.page.get_by_test_id("toast").having_text(title)
    }

    /// The whole title and the whole text of a notice.
    #[track_caller]
    fn expect_toast(&self, title: &str, body: &str) {
        let toast = self.toast(title);
        expect(&toast).to_be_visible();
        expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
        expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
    }

    /// The question before Delete that a task window asks, which has no test id. It answers with yes.
    #[track_caller]
    fn delete_in_detail(&self, detail: &Locator) {
        open_actions(detail);
        self.page
            .get_by_role(&Role::of("menu"))
            .get_by_text_exactly("Delete")
            .click();
        let heading = self
            .page
            .get_by_role(&Role::named("heading", "Delete task"));
        let dialog = self.page.locator("[data-base-dialog]").having(&heading);
        expect(&dialog).to_be_visible();
        press_delete(&dialog);
    }

    /// Sends the task of an open window to the backlog. One with an agent and a work tree is asked about first.
    #[track_caller]
    fn send_detail_to_backlog(&self, detail: &Locator) {
        open_actions(detail);
        self.page.get_by_test_id("send-to-backlog-btn").click();
        expect(&self.backlog_dialog()).to_be_visible();
        self.backlog_dialog()
            .get_by_role(&Role::named("button", "Send to Backlog"))
            .click();
    }
}

#[track_caller]
fn open_actions(detail: &Locator) {
    detail
        .get_by_role(&Role::named("button", "Actions"))
        .click();
}

#[track_caller]
fn press_delete(dialog: &Locator) {
    dialog
        .get_by_role(&Role::exactly("button", "Delete"))
        .click();
}

#[track_caller]
fn press_cancel(dialog: &Locator) {
    dialog.get_by_role(&Role::named("button", "Cancel")).click();
}

fn no_question_box(dialog: &Locator) -> Locator {
    dialog.get_by_role(&Role::named("checkbox", "Don't ask again"))
}

fn ask_no_more() {
    let (first, second) = ("task-mc-ask-first", "task-mc-ask-second");
    let tasks = [
        task(first, 61, "Deleted with the box ticked", "Executing"),
        task(second, 62, "Deleted without a question", "Executing"),
    ];
    let page = launch(&tasks, false, "");
    let board = Board { page, task: first };
    assert_eq!(board.asks_no_more(), false);
    board.open_monitor();
    board.choose_in_row_menu("context-delete-task");
    let dialog = board.delete_dialog();
    expect(&dialog).to_be_visible();
    no_question_box(&dialog).check();
    press_delete(&dialog);
    expect(&dialog).to_have_count(0);
    poll(|| board.delete_calls()).to_be(1_u32);
    // The page has the setting only a moment after the core has it.
    poll(|| board.asks_no_more_as_saved()).to_be(true);
    poll(|| board.asks_no_more()).to_be(true);

    let board = Board {
        task: second,
        ..board
    };
    board.choose_in_row_menu("context-delete-task");
    poll(|| board.delete_calls()).to_be(1_u32);
    expect(&board.delete_dialog()).to_have_count(0);
    board.close_monitor();
    expect(&board.card()).to_have_count(0);
}

fn backlog_unasked() {
    let title = "Worktree task sent without a question";
    let id = "task-mc-backlog-skip";
    let with_worktree = Task {
        worktree: true,
        ..task(id, 63, title, "Executing")
    };
    let page = launch(&[with_worktree], true, "");
    let board = Board { page, task: id };
    expect(&board.card_in("Executing")).to_be_visible();
    assert_eq!(board.demote_calls(), json!([]));
    board.open_monitor();
    board.choose_in_row_menu("context-send-to-backlog");
    poll(|| board.demote_calls()).to_be(board.demoted_in(PROJECT_ID));
    expect(&board.backlog_dialog()).to_have_count(0);
    poll(|| board.backlog_titles()).until(|titles| titles.iter().any(|one| one == title));
    // The monitor still lies over the board.
    expect(&board.card()).to_have_count(0);
}

fn backlog_cancelled() {
    let board = Board::with(Task {
        worktree: true,
        ..task(
            "task-mc-backlog-cancel",
            64,
            "Worktree task kept by Cancel",
            "Executing",
        )
    });
    expect(&board.card_in("Executing")).to_be_visible();
    assert_eq!(board.demote_calls(), json!([]));
    board.open_monitor();
    board.choose_in_row_menu("context-send-to-backlog");
    let dialog = board.backlog_dialog();
    expect(&dialog).to_be_visible();
    press_cancel(&dialog);
    expect(&dialog).to_have_count(0);
    expect(&board.page.get_by_test_id("monitor-row-menu")).to_have_count(0);

    // The click that closes the dialog would have written, so one look is enough.
    assert_eq!(board.demote_calls(), json!([]));
    assert_eq!(board.backlog_titles(), Vec::<String>::new());
    board.close_monitor();
    expect(&board.card_in("Executing")).to_be_visible();
}

fn ticked_and_cancelled() {
    let board = Board::with(task(
        "task-mc-ask-cancel",
        70,
        "Kept after the box was ticked",
        "Executing",
    ));
    board.open_monitor();
    board.choose_in_row_menu("context-delete-task");
    let dialog = board.delete_dialog();
    let no_question = no_question_box(&dialog);
    expect(&dialog).to_be_visible();
    no_question.check();
    expect(&no_question).to_be_checked();
    press_cancel(&dialog);
    expect(&dialog).to_have_count(0);

    board.choose_in_row_menu("context-delete-task");
    expect(&dialog).to_be_visible();
    expect(&no_question).not().to_be_checked();
    assert_eq!(board.asks_no_more_as_saved(), false);
    assert_eq!(board.asks_no_more(), false);
    assert_eq!(board.delete_calls(), 0);
}

/// The dialog listens for Enter, and the browser makes a click of an Enter on a button. Only one of the two may answer.
fn enter_answers_once() {
    let board = Board::with(Task {
        worktree: true,
        ..task(
            "task-mc-backlog-enter",
            71,
            "Sent once by Enter",
            "Executing",
        )
    });
    let page = &board.page;
    board.open_monitor();
    board.choose_in_row_menu("context-send-to-backlog");
    let confirm = page.get_by_test_id("send-to-backlog-dialog-confirm");
    confirm.focus();
    expect(&confirm).to_be_focused();
    page.evaluate(
        "() => {
          const keep = (event) => { window.__enterKey = event; };
          window.addEventListener('keydown', keep, { capture: true, once: true });
        }",
    );
    page.press("Enter");
    expect(&board.backlog_dialog()).to_have_count(0);

    // The first answer takes the dialog away, so a second one would show only here.
    let enter = page.evaluate(
        "() => ({ key: window.__enterKey?.key, stopped: window.__enterKey?.defaultPrevented })",
    );
    assert_eq!(enter, json!({ "key": "Enter", "stopped": true }));
    assert_eq!(board.demote_calls(), board.demoted_in(PROJECT_ID));
}

fn failed_move() {
    let board = Board::with(task(
        "task-mc-move-reject",
        65,
        "Moved, then failed",
        "To Do",
    ));
    expect(&board.card_in("To Do")).to_be_visible();
    board.open_monitor();
    let menu = board.open_row_menu();
    board.fail_after_move("Agent failed to start after the move");
    menu.get_by_test_id("context-move-to")
        .having_text("Executing")
        .click();
    board.expect_toast(
        "Couldn't move task",
        r#""Moved, then failed": Agent failed to start after the move."#,
    );
    assert_eq!(board.move_projects(), [Some(PROJECT_ID.to_owned())]);
    // The monitor still lies over the board.
    expect(&board.card_in("Executing")).to_have_count(1);
    expect(&board.card_in("To Do")).to_have_count(0);
}

fn detail_backlog() {
    let board = Board::with(Task {
        session: true,
        worktree: true,
        other_project: true,
        ..task(
            "task-mc-detail-backlog",
            66,
            "Other project task sent from its detail",
            "Executing",
        )
    });
    assert_eq!(board.demote_calls(), json!([]));
    board.open_monitor();
    let detail = board.open_detail();
    board.send_detail_to_backlog(&detail);
    poll(|| board.demote_calls()).to_be(board.demoted_in(OTHER_PROJECT_ID));
    expect(&detail).to_have_count(0);
}

fn detail_in_new_window() {
    let title = "Other project task popped out";
    let board = Board::with(Task {
        session: true,
        other_project: true,
        ..task("task-mc-detail-pop-out", 69, title, "Executing")
    });
    board.open_monitor();
    board
        .open_detail()
        .get_by_test_id("pop-out-button-task-detail")
        .click();
    let opened = || {
        board.page.evaluate(
            "() => window.__mockPopOut.getCalls().filter((call) => call.type === 'open')
              .map((call) => ({ kind: call.kind, params: call.params }))",
        )
    };
    let params = json!({
        "taskId": board.task, "projectId": OTHER_PROJECT_ID, "taskDisplayId": 69, "taskTitle": title,
    });
    poll(opened).to_be(json!([{ "kind": "task-detail", "params": params }]));
}

fn detail_delete() {
    let board = Board::with(Task {
        session: true,
        ..task(
            "task-mc-detail-delete",
            67,
            "Deleted from a monitor detail",
            "Executing",
        )
    });
    expect(&board.card_in("Executing")).to_be_visible();
    board.open_monitor();
    let detail = board.open_detail();
    board.delete_in_detail(&detail);
    poll(|| board.delete_calls()).to_be(1_u32);
    expect(&detail).to_have_count(0);
    // Once under the monitor, and once without it.
    expect(&board.card()).to_have_count(0);
    board.close_monitor();
    expect(&board.card()).to_have_count(0);
}

fn detail_failed_restore() {
    let id = "task-mc-detail-restore-reject";
    let archived = Task {
        session: true,
        session_status: Some("suspended"),
        archived: true,
        ..task(id, 71, "Restored, then failed", "Done")
    };
    // The seed leaves a finished task among the others, and the core has it in the archive.
    let to_archive = "window.__mockPreConfigure((state) => {
      const isDone = (one) => one.archived_at;
      state.archivedTasks.push(...state.tasks.filter(isDone));
      const open = state.tasks.filter((one) => !isDone(one));
      state.tasks.splice(0, state.tasks.length, ...open);
    });";
    let page = launch(&[archived], false, to_archive);
    let board = Board { page, task: id };
    let page = &board.page;
    board.open_monitor();
    let detail = board.open_detail();
    expect(&board.card_in("Executing")).to_have_count(0);

    page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          const unarchive = tasks.unarchive;
          tasks.unarchive = async (input, project) => {
            await unarchive(input, project);
            throw new Error('Agent failed to resume after the restore');
          };
        }",
    );
    open_actions(&detail);
    let buttons = page.get_by_role(&Role::of("menu")).locator("button");
    buttons.having_text("Move to").hover();
    let target = buttons.having_text("Executing");
    target.wait_visible(15_000);

    let detail_reads =
        || -> u32 { page.read("() => window.electronAPI.monitor.__getTaskDetailCalls", ()) };
    let reads_before = detail_reads();
    page.evaluate("() => { window.__resetIpcCallCounts(); }");
    target.click();
    expect(&board.toast("Couldn't move task")).to_be_visible();
    poll(detail_reads).until(|reads| *reads > reads_before);
    let board_reads =
        || -> u32 { page.read("() => window.__getIpcCallCounts()['tasks.list'] ?? 0", ()) };
    poll(board_reads).until(|reads| *reads > 0);
    // The monitor still lies over the board.
    expect(&board.card_in("Executing")).to_have_count(1);
}

fn detail_failed_delete() {
    let board = Board::with(Task {
        session: true,
        ..task(
            "task-mc-detail-delete-reject",
            72,
            "Delete refused from a monitor detail",
            "Executing",
        )
    });
    let page = &board.page;
    board.open_monitor();
    let detail = board.open_detail();
    page.evaluate("() => { window.__mockTaskDeleteThrow = 'delete refused by the mock'; }");
    board.delete_in_detail(&detail);

    let toast = board.toast("Couldn't delete task");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't delete task");
    expect(&toast).to_contain_text("elete refused by the mock");
    assert_eq!(toast_count_right_now(page, "Task deleted"), 0);
    assert_eq!(board.delete_calls(), 1);
    expect(&board.card_in("Executing")).to_have_count(1);
}

fn detail_failed_archive() {
    let board = Board::with(Task {
        session: true,
        ..task(
            "task-mc-detail-archive-reject",
            70,
            "Archived, then failed",
            "Executing",
        )
    });
    expect(&board.card_in("Executing")).to_be_visible();
    board.open_monitor();
    let detail = board.open_detail();
    board.fail_after_move("Cleanup failed after the archive committed");
    open_actions(&detail);
    board
        .page
        .get_by_role(&Role::of("menu"))
        .get_by_text_exactly("Archive")
        .click();
    expect(&detail).to_have_count(0);
    poll(|| board.move_projects()).to_be([Some(PROJECT_ID.to_owned())]);
    board.expect_toast(
        "Couldn't archive task",
        r#""Archived, then failed": Cleanup failed after the archive committed."#,
    );
    // Once under the monitor, and once without it.
    expect(&board.card_in("Done")).to_have_count(1);
    expect(&board.card_in("Executing")).to_have_count(0);
    board.close_monitor();
    expect(&board.card_in("Done")).to_be_visible();
}

fn board_detail_backlog() {
    let title = "Board task sent from its detail";
    let board = Board::with(Task {
        session: true,
        worktree: true,
        ..task("task-mc-board-detail-backlog", 68, title, "Executing")
    });
    let card = board.card_in("Executing");
    expect(&card).to_be_visible();
    assert_eq!(board.demote_calls(), json!([]));
    card.click();
    let detail = window_with(&board.page, title);
    expect(&detail).to_have_count(1);
    board.send_detail_to_backlog(&detail);
    poll(|| board.demote_calls()).to_be(board.demoted_in(PROJECT_ID));
    expect(&board.card()).to_have_count(0);
    expect(&detail).to_have_count(0);
}

fn window_with(page: &Page, title: &str) -> Locator {
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having_text(title)
}

/// Whether a terminal of this session was given the focus, each time that it was asked since then.
#[track_caller]
fn focus_decisions(page: &Page, session: &str, since: f64) -> Vec<Value> {
    page.read(
        "([session, since]) => (window.__kangenticTerminalTrace?.() ?? [])
          .filter((entry) => entry.sessionId === session && entry.event === 'arrival-focus' && entry.ts >= since)
          .map((entry) => ({ afterClick: entry.ts - since, ...entry.detail }))",
        json!([session, since]),
    )
}

/// The monitor fades out over the new terminal, and a terminal that something covers takes no focus. It has to get it all the same.
fn open_on_board() {
    let title = "Opened on the board from the monitor";
    let board = Board::with(Task {
        session: true,
        ..task("task-mc-open-on-board", 69, title, "Executing")
    });
    let page = &board.page;
    let session = session_id_of(board.task);
    expect(&board.card_in("Executing")).to_be_visible();
    // Lifting the cover of a new terminal would ask for the focus once more.
    mark_first_output(page, &session);
    board.open_monitor();
    let menu = board.open_row_menu();
    let clicked_at: f64 = page.read("() => Date.now()", ());
    menu.get_by_test_id("monitor-menu-open-on-board").click();

    let detail = window_with(page, title);
    expect(&detail).to_have_count(1);
    expect(&detail.locator(".xterm").first()).to_be_attached();
    expect(&board.monitor()).to_have_count(0);

    // First the terminal asks for the focus, and then the next frame acts on the answer.
    poll(|| focus_decisions(page, &session, clicked_at))
        .timeout(9_000)
        .until(|seen| seen.iter().any(|one| one["site"] == "mount-replay"));
    settle_frames(page, 2);
    let focused_window = page.evaluate(
        r#"() => document.activeElement?.closest('.xterm')?.closest('[data-testid^="window-frame-"]')
          ?.getAttribute('data-testid') ?? null"#,
    );
    assert!(
        focused_window.is_string()
            && focused_window.as_str() == detail.get_attribute("data-testid").as_deref(),
        "the focus is in {focused_window}, and the terminal was told {:?}",
        focus_decisions(page, &session, clicked_at)
    );
}
