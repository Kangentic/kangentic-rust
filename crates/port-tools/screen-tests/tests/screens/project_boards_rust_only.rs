//! A project with several boards shows one of them, and the title bar names it. The columns, the cards, Done, the terminal panel, the
//! label filter and the Column Manager are of that board alone. 0.74.0 has one board in each project. Without these, a card could be
//! shown, finished or moved on a board it is not on.
use serde_json::Value;

use crate::app::{fill, open_app};
use crate::board::open_context_menu_on;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::monitor_writes::open_monitor;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::workflow_seed::canvas_card;
use crate::workflows_page::{close_workflows_page, open_workflow_on_page};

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
        "the Column Manager opened from a task window edits the board of that task",
        manager_follows_the_task,
    ),
    (
        "a finished task stays with its own board",
        finished_stays_with_its_board,
    ),
    (
        "a finished task that went to another board is not brought back with the chosen ones",
        restores_its_own_board_alone,
    ),
    (
        "a card moves to another board from its menu and from its window",
        card_moves_to_another_board,
    ),
    (
        "the keyboard opens the columns of another board, and a project with one board lists none",
        keyboard_opens_the_columns,
    ),
    (
        "a backlog item is promoted to a column of any board",
        backlog_goes_to_any_board,
    ),
    (
        "a card on the Workflows page moves to another board, and the toast names it",
        canvas_card_moves_to_another_board,
    ),
    (
        "the Agent Monitor archives a task in the Done of its own board",
        monitor_archives_on_its_board,
    ),
    (
        "in the smallest window a long board name and the list of another board stay on the screen",
        smallest_window,
    ),
    (
        "the terminal panel, the label filter and the cycle keys follow the open board",
        panel_filter_and_keys,
    ),
]);

pub(super) const FEATURES: &str = "board-features";
pub(super) const BUGFIX: &str = "board-bugfix";

/// The app with a project of two boards, and one of one.
pub(super) struct App(pub(super) Page);

impl App {
    /// `open_board` is what the settings know of each project, as JavaScript writes it.
    #[track_caller]
    pub(super) fn open(open_board: &str) -> Self {
        Self::open_with(open_board, "")
    }

    /// `more` runs after the seed, for what a test adds to it.
    #[track_caller]
    pub(super) fn open_with(open_board: &str, more: &str) -> Self {
        set_timeout(60_000);
        let how = Open {
            size: Some((1600, 900)),
            ..Open::default()
        };
        let seed = fill(
            include_str!("seeds/project_boards.js"),
            &[("OPEN_BOARD", open_board)],
        );
        let page = open_app(&how, &[&seed, more]);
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

    pub(super) fn board_name(&self) -> Locator {
        self.0.get_by_test_id("titlebar-board-name")
    }

    pub(super) fn column(&self, name: &str) -> Locator {
        self.0.locator(&format!(r#"[data-swimlane-name="{name}"]"#))
    }

    fn card(&self, task: &str) -> Locator {
        self.0
            .locator(&format!(r#"[data-task-id="{task}"]"#))
            .first()
    }

    pub(super) fn tab(&self, task: &str) -> Locator {
        self.0.locator(&format!(
            r#"[data-testid="terminal-session-tab"][data-session-id="{task}-session"]"#
        ))
    }

    /// The rows that open the columns of another board.
    fn other_boards(&self) -> Locator {
        self.0.get_by_test_id("move-to-board")
    }

    fn flyout(&self) -> Locator {
        self.0.get_by_test_id("move-to-board-flyout")
    }

    #[track_caller]
    fn expect_column(&self, task: &str, column: &str) {
        let of = || {
            self.0.evaluate_with(
                "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.swimlane_id ?? null",
                task,
            )
        };
        poll(of).to_be(Value::from(column));
    }

    /// Waits until the page has drawn what it heard so far.
    #[track_caller]
    fn let_it_draw(&self) {
        self.0.evaluate(
            "() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(null))))",
        );
    }

    fn toast(&self, words: &str) -> Locator {
        self.0.get_by_test_id("toast").having_text(words)
    }

    /// As an agent does, so that the list hears of it. Gives its row.
    #[track_caller]
    fn add_to_backlog(&self, project: &str, title: &str) -> Locator {
        self.0.evaluate_with(
            "async ([project, title]) => {
              await window.electronAPI.backlog.create({ title });
              window.__mockFireBacklogChangedByAgent(project);
            }",
            [project, title],
        );
        self.0.get_by_test_id("backlog-task-row").having_text(title)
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
    pub(super) fn expect_manager_of_bugfix(&self) {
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
    app.0
        .get_by_test_id(&format!("board-row-{FEATURES}"))
        .click();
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

/// Makes the task of Bugfix wait for its column's one agent, which another holds. Its window then says so, and leads to
/// the column's settings.
const WAITS: &str = "
const inLine = (id, title, displayId) => ({
  sessionId: `${id}-session`, taskId: id, projectId: 'project-storefront', projectName: 'storefront', title, displayId,
});
window.__mockQueueSnapshot = {
  columns: [{
    projectId: 'project-storefront', swimlaneId: 'board-bugfix-1', columnName: 'Reproduce', maxAgents: 1,
    holders: [inLine('task-login', 'Fix login', 4)], waiting: [inLine('task-totals', 'Fix totals', 3)],
  }],
  global: [inLine('task-totals', 'Fix totals', 3)],
};
window.__mockPreConfigure((state) => {
  Object.assign(state.sessions.find(({ id }) => id === 'task-totals-session'), { status: 'queued', pid: null });
  delete state.activityCache['task-totals-session'];
});
";

fn manager_follows_the_task() {
    let app = App::open_with("{}", WAITS);
    app.open_task("task-totals");
    expect(&app.board_name()).to_have_text("Bugfix");
    // The window stays as the other board is opened, and what it leads to is still of its own task.
    app.show(FEATURES);
    expect(&app.board_name()).to_have_text("Features");
    let reason = app.0.get_by_test_id("queue-reason");
    expect(&reason).to_contain_text("Reproduce runs one agent at a time");
    reason.click();
    expect(&app.0.get_by_test_id("board-manager-name")).to_have_value("Reproduce");
    app.0.get_by_test_id("board-manager-tab-all").click();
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

fn restores_its_own_board_alone() {
    let app = App::open("{ 'project-storefront': 'board-bugfix' }");
    let page = &app.0;
    for task in ["task-totals", "task-login"] {
        app.card(task).right_click();
        page.get_by_test_id("context-archive-task").click();
        app.expect_finished_in(task, "board-bugfix-2");
    }
    page.get_by_test_id("expand-completed-btn").click();
    let rows = page.get_by_test_id("completed-task-checkbox");
    expect(&rows).to_have_count(2);
    page.get_by_test_id("select-all-checkbox").click();

    // As an agent does, while the list is open.
    page.evaluate(
        "async () => {
          const { tasks } = window.electronAPI;
          await tasks.unarchive({ id: 'task-totals', targetSwimlaneId: 'board-features-0' });
          await tasks.move({ taskId: 'task-totals', targetSwimlaneId: 'board-features-2', targetPosition: 0 });
          await window.__zustandStores.board.getState().loadBoard();
        }",
    );
    expect(&rows).to_have_count(1);
    page.get_by_test_id("bulk-restore-btn").click();
    page.get_by_test_id("restore-popover")
        .get_by_role(&Role::named("button", "Reproduce"))
        .click();
    app.expect_column("task-login", "board-bugfix-1");
    app.expect_finished_in("task-totals", "board-features-2");
}

fn card_moves_to_another_board() {
    let app = App::open("{}");
    let page = &app.0;
    app.card("task-cart").right_click();
    // Its own column is left out, and so is its own Done, because Archive is the row for that.
    let own = page.get_by_test_id("context-move-to");
    expect(&own).to_have_texts(&["To Do"]);
    expect(&app.other_boards()).to_have_texts(&["Bugfix"]);
    app.other_boards().hover();
    let columns = app.flyout().get_by_test_id("context-move-to");
    expect(&columns).to_have_texts(&["To Do", "Reproduce", "Done"]);
    // The menu scrolls, so the list stands outside of it.
    let is_outside = app
        .flyout()
        .evaluate("(list) => list.closest('[data-testid=\"task-context-menu\"]') === null");
    assert_eq!(is_outside, Value::from(true));
    assert!(app.flyout().bounding_box().right() <= 1600.0);

    columns.having_text("Reproduce").click();
    expect(&app.flyout()).to_have_count(0);
    expect(&app.card("task-cart")).to_have_count(0);
    expect(&page.get_by_text("\"Build the cart\" is now in Reproduce on Bugfix.")).to_be_visible();
    app.expect_column("task-cart", "board-bugfix-1");
    expect(&app.board_name()).to_have_text("Features");

    app.open_task("task-search");
    let actions = page.get_by_role(&Role::exactly("button", "Actions"));
    actions.click();
    page.get_by_role(&Role::exactly("button", "Move to"))
        .hover();
    app.other_boards().hover();
    let rows = app.flyout().get_by_test_id("kebab-move-to");
    expect(&rows).to_have_texts(&["To Do", "Reproduce", "Done"]);
    // Pressed and held, then released. A menu that took the press as one outside of it still lets a fast click land while
    // it fades out.
    rows.having_text("Reproduce").hover();
    page.mouse_down();
    app.let_it_draw();
    expect(&actions).to_have_attribute("aria-expanded", "true");
    page.mouse_up();
    app.expect_column("task-search", "board-bugfix-1");
    expect(&app.toast("\"Add search\" is now in Reproduce on Bugfix.")).to_be_visible();
}

fn keyboard_opens_the_columns() {
    let app = App::open("{}");
    let page = &app.0;
    app.card("task-cart").right_click();
    app.other_boards().focus();
    page.press("ArrowRight");
    let columns = app.flyout().get_by_test_id("context-move-to");
    expect(&columns.having_text("To Do")).to_be_focused();
    page.press("ArrowDown");
    expect(&columns.having_text("Reproduce")).to_be_focused();
    page.press("ArrowLeft");
    expect(&app.flyout()).to_have_count(0);
    expect(&app.other_boards()).to_be_focused();
    page.press("Enter");
    expect(&columns.having_text("To Do")).to_be_focused();

    // The pointer opens the list, goes into it, and closes it as it leaves. A key goes into one that is open.
    page.press("ArrowLeft");
    expect(&app.flyout()).to_have_count(0);
    app.other_boards().hover();
    expect(&app.flyout()).to_be_visible();
    page.press("ArrowRight");
    expect(&columns.having_text("To Do")).to_be_focused();
    columns.having_text("Reproduce").hover();
    app.let_it_draw();
    expect(&app.flyout()).to_be_visible();
    page.mouse_move(5.0, 890.0);
    expect(&app.flyout()).to_have_count(0);
    expect(&page.get_by_test_id("task-context-menu")).to_be_visible();
    page.press("Escape");

    app.open_project("blog");
    expect(&app.board_name()).to_have_count(0);
    page.get_by_test_id("view-toggle-backlog").click();
    app.add_to_backlog("project-blog", "Write a post")
        .right_click();
    expect(&page.get_by_test_id("backlog-row-menu")).to_be_visible();
    expect(&app.other_boards()).to_have_count(0);
}

fn backlog_goes_to_any_board() {
    let app = App::open("{}");
    let page = &app.0;
    page.get_by_test_id("view-toggle-backlog").click();
    let row = app.add_to_backlog("project-storefront", "Refund twice");
    // Tab leaves the menu, also from the list beside it.
    row.right_click();
    app.other_boards().focus();
    page.press("ArrowRight");
    let columns = app.flyout().get_by_test_id("context-move-to-board");
    expect(&columns.having_text("To Do")).to_be_focused();
    page.press("Tab");
    expect(&page.get_by_test_id("backlog-row-menu")).to_have_count(0);
    expect(&app.flyout()).to_have_count(0);

    row.right_click();
    // The columns of the board that is open, without Done.
    expect(&page.get_by_test_id("context-move-to-board")).to_have_texts(&["To Do", "Planning"]);
    app.other_boards().hover();
    let columns = app.flyout().get_by_test_id("context-move-to-board");
    expect(&columns).to_have_texts(&["To Do", "Reproduce"]);
    columns.having_text("Reproduce").click();
    expect(&row).to_have_count(0);
    // It went to a board that nobody sees now, so the toast says which.
    let told = app.toast("\"Refund twice\" is now in Reproduce on Bugfix.");
    expect(&told.get_by_test_id("toast-title")).to_have_text("Task moved");
    expect(&told.get_by_test_id("toast-body")).to_have_css("pointer-events", "auto");
    told.get_by_test_id("toast-body").click();
    let title = page.get_by_test_id("task-title-text");
    expect(&title).to_have_text("Refund twice");
    page.press("Escape");
    expect(&title).to_have_count(0);
    // Its board came up behind the backlog.
    let bugfix = page.get_by_test_id(&format!("board-row-{BUGFIX}"));
    expect(&bugfix).to_have_attribute("data-active", "true");
    app.show(FEATURES);
    page.get_by_test_id("view-toggle-backlog").click();

    // And from the bar over the chosen ones. Two of them have no window to open, so the toast takes no click.
    let rows = ["Refund thrice", "Refund late"]
        .map(|title| app.add_to_backlog("project-storefront", title));
    for row in &rows {
        row.get_by_test_id("backlog-task-checkbox").check();
    }
    page.get_by_test_id("bulk-move-to-board-btn").click();
    let popover = page.get_by_test_id("promote-popover");
    popover.get_by_test_id("move-to-board").hover();
    let columns = app.flyout().get_by_test_id("promote-move-to");
    columns.having_text("Reproduce").click();
    for row in &rows {
        expect(row).to_have_count(0);
    }
    let both = app.toast("2 tasks are now in Reproduce on Bugfix.");
    expect(&both.get_by_test_id("toast-title")).to_have_text("Tasks moved");
    expect(&both.get_by_test_id("toast-body")).to_have_css("pointer-events", "none");

    page.get_by_test_id("view-toggle-board").click();
    app.show(BUGFIX);
    for title in ["Refund twice", "Refund thrice", "Refund late"] {
        expect(&app.column("Reproduce").get_by_text(title)).to_be_visible();
    }
}

/// Puts the paused task of Bugfix into a workflow. One that runs locks most moves by hand.
const IN_WORKFLOW: &str = "
window.__mockWorkflows = [{
  projectId: 'project-storefront', workflow: { id: 'wf-boards', title: 'Over two boards', state: 'paused', draft: null, color_slot: 5 },
}];
window.__mockPreConfigure((state) => {
  const task = state.tasks.find(({ id }) => id === 'task-login');
  Object.assign(task, { workflow_id: 'wf-boards', workflow_project_id: 'project-storefront' });
});
";

fn canvas_card_moves_to_another_board() {
    for other_project in [false, true] {
        let app = App::open_with("{}", IN_WORKFLOW);
        if other_project {
            // The menu then asks the core for the task and its boards.
            app.open_project("blog");
            expect(&app.board_name()).to_have_count(0);
        }
        open_workflow_on_page(&app.0, Some("Over two boards"));
        canvas_card(&app.0, "task-login").right_click();
        expect(&app.other_boards()).to_have_texts(&["Features"]);
        app.other_boards().hover();
        let columns = app.flyout().get_by_test_id("context-move-to");
        columns.having_text("Planning").click();
        expect(&app.toast("\"Fix login\" is now in Planning on Features.")).to_be_visible();
        if other_project {
            close_workflows_page(&app.0);
            app.0
                .get_by_test_id(&format!("board-row-{FEATURES}"))
                .click();
            expect(&app.column("Planning").get_by_text("Fix login")).to_be_visible();
        }
        app.expect_column("task-login", "board-features-1");
    }
}

/// The stand-in core lists only the rows it is given.
const MONITORED: &str = "
window.__mockMonitorRows = [{
  sessionId: 'task-totals-session', projectId: 'project-storefront', projectName: 'storefront', taskId: 'task-totals', taskTitle: 'Fix totals',
  outputPeek: [], displayId: 3, columnName: 'Reproduce', commandTerminalBranch: null, labels: [], prUrl: null, prNumber: null, prState: null,
  agentName: 'claude', modelDisplayName: 'Opus 5', effort: 'medium', permissionMode: 'auto', startedAt: '2026-01-01T00:00:00.000Z',
  exitedAt: null, status: 'running', activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: null, isolated: false,
  isCommandTerminal: false,
}];
";

fn monitor_archives_on_its_board() {
    let app = App::open_with("{}", MONITORED);
    open_monitor(&app.0);
    let row = app
        .0
        .get_by_test_id("monitor-page")
        .locator(r#"[data-session-id="task-totals-session"]"#)
        .get_by_test_id("monitor-card-title");
    expect(&row).to_be_visible();
    open_context_menu_on(&row);
    let menu = app.0.get_by_test_id("monitor-row-menu");
    menu.get_by_test_id("context-archive-task").click();
    app.expect_finished_in("task-totals", "board-bugfix-2");
}

fn smallest_window() {
    const LONG: &str = "Customer support and refunds backlog cleanup";
    let app = App::open("{ 'project-storefront': 'board-bugfix' }");
    let page = &app.0;
    page.set_viewport_size(964, 600);
    page.evaluate_with(
        "(name) => window.electronAPI.projectBoards.rename('project-storefront', 'board-bugfix', name)",
        LONG,
    );
    expect(&app.board_name()).to_have_text(LONG);
    let name = app.board_name().bounding_box();
    let buttons = page.get_by_test_id("titlebar-actions").bounding_box();
    assert!(name.right() <= buttons.x);
    assert!(name.width > 60.0);

    app.card("task-totals").right_click();
    app.other_boards().first().hover();
    expect(&app.flyout()).to_be_visible();
    let list = app.flyout().bounding_box();
    assert!(list.x >= 0.0 && list.right() <= 964.0);
    assert!(list.bottom() <= 600.0);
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
