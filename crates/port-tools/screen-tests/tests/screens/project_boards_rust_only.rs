//! A project with several boards shows one of them, and the title bar names it. The columns, the cards, Done, the terminal panel, the
//! label filter and the Column Manager are of that board alone. 0.74.0 has one board in each project. Without these, a card could be
//! shown, finished or moved on a board it is not on.
use serde_json::Value;

use crate::app::{fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a project opens on the board it was left on, and the title bar names it",
        opens_where_it_was_left,
    ),
    (
        "opening a task shows its board, and coming back to the project does not",
        task_shows_its_board,
    ),
    (
        "the Column Manager edits the open board, and a new column lands on it",
        manager_edits_the_open_board,
    ),
    (
        "the Column Manager stays on its board when another one opens under it",
        manager_stays,
    ),
    (
        "a finished task stays with its own board",
        finished_stays_with_its_board,
    ),
    (
        "the terminal panel, the label filter and the cycle keys follow the open board",
        panel_filter_and_keys,
    ),
]);

const FEATURES: &str = "board-features";
const BUGFIX: &str = "board-bugfix";

struct App(Page);

impl App {
    /// `open_board` is what the settings know of each project, as JavaScript writes it.
    #[track_caller]
    fn open(open_board: &str) -> Self {
        set_timeout(60_000);
        let how = Open {
            size: Some((1600, 900)),
            ..Open::default()
        };
        let seed = fill(
            include_str!("seeds/project_boards.js"),
            &[("OPEN_BOARD", open_board)],
        );
        let page = open_app(&how, &[&seed]);
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
        Self(page)
    }

    /// As a click on the board in the left panel does.
    #[track_caller]
    fn show(&self, board: &str) {
        self.0.evaluate_with(
            "(id) => { window.__zustandStores.board.getState().showBoard(id); }",
            board,
        );
    }

    /// As a notification or a search result does.
    #[track_caller]
    fn open_task(&self, task: &str) {
        self.0.evaluate_with(
            "(id) => { window.__zustandStores.session.getState().setDetailTaskId(id); }",
            task,
        );
    }

    #[track_caller]
    fn open_project(&self, name: &str) {
        self.0
            .locator(&format!(r#"[role="button"]:has-text("{name}")"#))
            .last()
            .click();
    }

    fn board_name(&self) -> Locator {
        self.0.get_by_test_id("titlebar-board-name")
    }

    fn column(&self, name: &str) -> Locator {
        self.0.locator(&format!(r#"[data-swimlane-name="{name}"]"#))
    }

    fn card(&self, task: &str) -> Locator {
        self.0
            .locator(&format!(r#"[data-task-id="{task}"]"#))
            .first()
    }

    fn tab(&self, task: &str) -> Locator {
        self.0.locator(&format!(
            r#"[data-testid="terminal-session-tab"][data-session-id="{task}-session"]"#
        ))
    }

    /// The column a finished task finished in. The list of the tasks no longer has it.
    #[track_caller]
    fn expect_finished_in(&self, task: &str, column: &str) {
        let finished = || {
            self.0.evaluate_with(
                "async (id) => {
                  const tasks = await window.electronAPI.tasks.listArchived();
                  return tasks.find((task) => task.id === id)?.swimlane_id ?? null;
                }",
                task,
            )
        };
        poll(finished).to_be(Value::from(column));
    }

    /// The rows of the Column Manager are those of Bugfix.
    #[track_caller]
    fn expect_manager_of_bugfix(&self) {
        let rows = self.0.get_by_test_id("board-manager-overview-row");
        expect(&rows.having_text("Reproduce")).to_have_count(1);
        expect(&rows.having_text("Planning")).to_have_count(0);
    }
}

fn opens_where_it_was_left() {
    let app = App::open("{ 'project-storefront': 'board-bugfix' }");
    expect(&app.board_name()).to_have_text("Bugfix");
    expect(&app.column("Reproduce")).to_be_visible();
    expect(&app.column("Planning")).to_have_count(0);
    expect(&app.card("task-totals")).to_be_visible();
    expect(&app.card("task-cart")).to_have_count(0);

    // The backlog is of the whole project.
    app.0.get_by_test_id("view-toggle-backlog").click();
    expect(&app.board_name()).to_have_count(0);
    app.0.get_by_test_id("view-toggle-board").click();
    expect(&app.board_name()).to_have_text("Bugfix");

    app.show(FEATURES);
    expect(&app.board_name()).to_have_text("Features");
    expect(&app.column("Planning")).to_be_visible();
    expect(&app.column("Reproduce")).to_have_count(0);
    let saved = || {
        app.0.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).openBoardByProject?.['project-storefront'] ?? null",
        )
    };
    poll(saved).to_be(FEATURES);
}

fn task_shows_its_board() {
    let app = App::open("{}");
    let title = app.0.get_by_test_id("task-title-text");
    expect(&app.board_name()).to_have_text("Features");
    app.open_task("task-totals");
    expect(&title).to_have_text("Fix totals");
    expect(&app.board_name()).to_have_text("Bugfix");

    // The window stays as another board is opened, and a change of the project keeps that board.
    app.show(FEATURES);
    expect(&app.board_name()).to_have_text("Features");
    expect(&title).to_have_text("Fix totals");
    app.open_project("blog");
    expect(&app.board_name()).to_have_count(0);
    app.open_project("storefront");
    expect(&title).to_have_text("Fix totals");
    expect(&app.board_name()).to_have_text("Features");

    app.open_task("task-totals");
    expect(&app.board_name()).to_have_text("Bugfix");
}

fn manager_edits_the_open_board() {
    let app = App::open("{ 'project-storefront': 'board-bugfix' }");
    app.0.get_by_test_id("column-manager-button").click();
    app.expect_manager_of_bugfix();

    app.0.get_by_test_id("board-manager-add-column").click();
    // The dialog focuses and marks the name a frame after the click, so a key sent sooner is lost.
    expect(&app.0.get_by_test_id("board-manager-name")).to_be_focused();
    app.0.type_text("Verify");
    app.0.press("ControlOrMeta+s");
    expect(&app.column("Verify")).to_be_visible();
    app.show(FEATURES);
    expect(&app.column("Planning")).to_be_visible();
    expect(&app.column("Verify")).to_have_count(0);
}

fn manager_stays() {
    let app = App::open("{ 'project-storefront': 'board-bugfix' }");
    app.0.get_by_test_id("column-manager-button").click();
    app.expect_manager_of_bugfix();
    // As an agent's move or a notification does, since the dialog covers the rest.
    app.show(FEATURES);
    expect(&app.board_name()).to_have_text("Features");
    app.expect_manager_of_bugfix();
}

fn finished_stays_with_its_board() {
    let app = App::open("{}");
    let page = &app.0;
    let header = page.get_by_test_id("expand-completed-btn");
    let actions = page.get_by_role(&Role::exactly("button", "Actions"));
    let archive_from_card = |task: &str| {
        app.card(task).right_click();
        page.get_by_test_id("context-archive-task").click();
    };

    // One finished on Features, so that Bugfix has something to leave out.
    archive_from_card("task-search");
    expect(&header).to_have_text("Completed (1)");
    app.show(BUGFIX);
    expect(&header).to_have_text("Completed (0)");

    archive_from_card("task-totals");
    app.expect_finished_in("task-totals", "board-bugfix-2");
    app.open_task("task-login");
    actions.click();
    page.get_by_role(&Role::exactly("button", "Archive"))
        .click();
    app.expect_finished_in("task-login", "board-bugfix-2");

    expect(&header).to_have_text("Completed (2)");
    expect(&app.card("task-totals")).to_be_visible();
    expect(&app.card("task-search")).to_have_count(0);
    header.click();
    let dialog = page.get_by_test_id("completed-tasks-search");
    expect(&dialog).to_be_visible();
    let restore = page.get_by_test_id("restore-task-btn");
    expect(&restore).to_have_count(2);

    // Each way back offers the columns of the task's own board alone.
    restore.first().click();
    let popover = page.get_by_test_id("restore-popover");
    expect(&popover.get_by_role(&Role::of("button"))).to_have_texts(&["To Do", "Reproduce"]);
    page.press("Escape");
    expect(&popover).to_have_count(0);
    page.press("Escape");
    expect(&dialog).to_have_count(0);

    app.card("task-totals").right_click();
    let rows = page.get_by_test_id("archived-context-restore-to");
    expect(&rows).to_have_texts(&["To Do", "Reproduce"]);
    page.press("Escape");
    expect(&rows).to_have_count(0);

    app.open_task("task-totals");
    actions.click();
    page.get_by_role(&Role::exactly("button", "Move to"))
        .hover();
    let row = |column: &str| page.get_by_role(&Role::exactly("button", column));
    expect(&row("To Do")).to_be_visible();
    expect(&row("Reproduce")).to_be_visible();
    expect(&row("Planning")).to_have_count(0);
}

fn panel_filter_and_keys() {
    let app = App::open("{}");
    let page = &app.0;
    for task in ["task-cart", "task-search"] {
        expect(&app.tab(task)).to_be_visible();
    }
    expect(&app.tab("task-totals")).to_have_count(0);
    app.show(BUGFIX);
    expect(&app.tab("task-totals")).to_be_visible();
    expect(&app.tab("task-cart")).to_have_count(0);
    app.show(FEATURES);
    expect(&app.tab("task-cart")).to_be_visible();

    // A label that was picked stays in the list on a board where no card has it.
    page.evaluate(
        "async () => {
          await window.electronAPI.tasks.update({ id: 'task-cart', labels: ['ui'] });
          await window.__zustandStores.board.getState().loadBoard();
        }",
    );
    let filter = page.get_by_test_id("board-filter-btn");
    let picked = page
        .get_by_test_id("board-filter-btn-popover")
        .locator(r#"[data-testid="filter-label"][data-label="ui"]"#);
    filter.click();
    picked.click();
    app.show(BUGFIX);
    expect(&app.card("task-totals")).to_have_count(0);
    if !picked.is_visible() {
        filter.click();
    }
    expect(&picked).to_be_visible();
    picked.click();
    expect(&app.card("task-totals")).to_be_visible();
    page.press("Escape");
    app.show(FEATURES);
    expect(&app.tab("task-cart")).to_be_visible();

    // The next agent is on the other board, so that board comes up, with its tab and no window of the task.
    app.tab("task-search").click();
    page.press("Control+Tab");
    expect(&app.board_name()).to_have_text("Bugfix");
    let active =
        || page.evaluate("() => window.__zustandStores.session.getState().activeSessionId");
    poll(active).to_be("task-totals-session");
    expect(&app.tab("task-totals")).to_be_visible();
    expect(&page.get_by_test_id("task-title-text")).to_have_count(0);
}
