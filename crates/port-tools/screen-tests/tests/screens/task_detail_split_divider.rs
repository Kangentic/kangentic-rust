//! The divider between the terminal of a task and the panel beside it, Changes or Browser. Without these tests a user could drag it and
//! nothing moves, squeeze one side to nothing, lose the chosen place at the next opening, or see a terminal drawn at its old width.
use serde_json::{Value, json};

use crate::counted::{present, uncounted};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task Detail split divider: presence > divider is absent when no right panel is open",
        absent_without_panel,
    ),
    (
        "Task Detail split divider: presence > divider appears when Changes panel is opened in split mode",
        appears_with_changes,
    ),
    (
        "Task Detail split divider: presence > divider disappears when Changes panel is closed",
        goes_with_changes,
    ),
    (
        "Task Detail split divider: presence > divider is absent in Changes expanded mode",
        absent_when_expanded,
    ),
    (
        "Task Detail split divider: presence > divider appears when Browser pane is toggled open",
        appears_with_browser,
    ),
    (
        "Task Detail split divider: drag to resize > dragging the divider right increases the terminal pane flex-basis",
        drag_right,
    ),
    (
        "Task Detail split divider: drag to resize > dragging the divider left decreases the terminal pane flex-basis",
        drag_left,
    ),
    (
        "Task Detail split divider: drag to resize > ratio is clamped: dragging far left does not take terminal below 25%",
        clamped_left,
    ),
    (
        "Task Detail split divider: drag to resize > ratio is clamped: dragging far right does not take terminal above 75%",
        clamped_right,
    ),
    (
        "Task Detail split divider: persistence > ratio persists in the session store after a drag",
        kept_after_drag,
    ),
    (
        "Task Detail split divider: persistence > reopened dialog shows the previously persisted ratio",
        kept_after_reopening,
    ),
    (
        "Task Detail split divider: shared ratio across panel views > switching from Changes to Browser view keeps the same divider position",
        shared_by_both_panels,
    ),
    (
        "Task Detail split divider: resize overlay visibility > resize overlay mounts during a drag and unmounts on mouseup",
        overlay_while_dragging,
    ),
    (
        "Task Detail split divider: terminal-panel-resize event > mouseup after a drag dispatches terminal-panel-resize on window",
        drag_tells_the_terminal,
    ),
    (
        "Task Detail split divider: terminal-panel-resize event > opening/closing a right panel dispatches terminal-panel-resize, not only a divider drag",
        panel_tells_the_terminal,
    ),
]);

/// A page with the window of a task whose agent runs. The task is not in To Do or Done, so it has both panels.
struct Split {
    page: Page,
    divider: Locator,
    changes: Locator,
    browser: Locator,
}

/// Whether two shares in percent are the same place, whatever a computer rounds.
fn is_same(share: Option<f64>, wanted: f64) -> bool {
    share.is_some_and(|share| (share - wanted).abs() < 0.5)
}

impl Split {
    /// The board, and no window yet.
    #[track_caller]
    fn board() -> Self {
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/split-divider",
                "branch_name": "feature/split-divider",
                "base_branch": "main",
            }),
            ..OneAgent::default()
        }
        .launch();
        Self {
            divider: page.get_by_test_id("task-detail-split-divider"),
            changes: page.get_by_test_id("changes-toggle"),
            browser: page.get_by_test_id("browser-toggle"),
            page,
        }
    }

    #[track_caller]
    fn open(&self) {
        self.page
            .locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=The one task")
            .first()
            .click();
        self.page
            .get_by_test_id("task-detail-dialog")
            .wait_visible(5_000);
    }

    #[track_caller]
    fn show_changes(&self) {
        self.changes.click();
        self.divider.wait_visible(3_000);
    }

    /// The window with nothing beside the terminal.
    #[track_caller]
    fn opened() -> Self {
        let split = Self::board();
        split.open();
        split
    }

    /// The window with Changes beside the terminal.
    #[track_caller]
    fn with_changes() -> Self {
        let split = Self::opened();
        split.show_changes();
        split
    }

    /// Closes the window. While the agent runs, a window with a Browser pane is only hidden, so that the pane lives on. So the agent
    /// closes the pane first, which is the one way that ends it. The terminal has the keyboard, so the key goes to the document itself.
    #[track_caller]
    fn close(&self) {
        self.page.evaluate_with(
            "([project, task]) => { window.__mockBrowser.emitPaneCloseRequest(project, [task]); }",
            [PROJECT, TASK],
        );
        let pane = self
            .page
            .locator(r#"[data-testid="browser-pane"], [data-testid="browser-empty-state"]"#);
        expect(&pane).timeout(3_000).to_have_count(0);
        self.escape();
    }

    #[track_caller]
    fn escape(&self) {
        self.page.evaluate(
            "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
        );
        self.page
            .get_by_test_id("task-detail-dialog")
            .wait_hidden(3_000);
    }

    /// The share of the terminal in percent, as its style has it. `None` without a divider.
    #[track_caller]
    fn terminal_share(&self) -> Option<f64> {
        self.page.read(
            r#"() => {
              const divider = document.querySelector('[data-testid="task-detail-split-divider"]');
              const basis = divider?.previousElementSibling?.style.flexBasis;
              return basis?.endsWith('%') ? parseFloat(basis) : null;
            }"#,
            Value::Null,
        )
    }

    /// The share that is kept for the task, from 0 to 1.
    #[track_caller]
    fn kept_ratio(&self) -> Option<f64> {
        self.page.read(
            "(task) => window.__zustandStores.session.getState().dividerRatio[task] ?? null",
            TASK,
        )
    }

    /// Puts the divider in the middle, and waits until the window has drawn it there.
    #[track_caller]
    fn start_in_the_middle(&self) {
        self.page.evaluate_with(
            "(task) => { window.__zustandStores.session.getState().setDividerRatio(task, 0.5); }",
            TASK,
        );
        self.expect_share(|share| is_same(share, 50.0));
    }

    #[track_caller]
    fn expect_share(&self, is_right: impl Fn(Option<f64>) -> bool) {
        poll(|| self.terminal_share())
            .timeout(3_000)
            .until(|share| is_right(*share));
    }

    /// Presses the mouse on the divider, and gives back where.
    #[track_caller]
    fn press_divider(&self) -> (f64, f64) {
        // This waits until the window stands still.
        self.divider.hover();
        let (x, y) = present(self.divider.try_bounding_box(), "divider").middle();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        (x, y)
    }

    /// Drags the divider from where it is to where `target` says.
    #[track_caller]
    fn drag(&self, target: impl FnOnce(f64) -> f64) {
        let (x, y) = self.press_divider();
        self.page.mouse_move_in(target(x), y, 15);
        self.page.mouse_up();
    }

    /// Counts from now on how often the terminal is told that its place has another size.
    #[track_caller]
    fn count_resizes(&self) {
        self.page.evaluate(
            "() => {
              window.__resizes = 0;
              window.addEventListener('terminal-panel-resize', () => { window.__resizes += 1; });
            }",
        );
    }

    #[track_caller]
    fn expect_resize(&self) {
        poll(|| self.page.read::<u32>("() => window.__resizes", Value::Null))
            .timeout(2_000)
            .until(|count| *count >= 1);
    }
}

fn absent_without_panel() {
    let split = Split::opened();
    expect(&split.divider).not().to_be_visible();
    split.close();
}

fn appears_with_changes() {
    let split = Split::opened();
    expect(&split.changes).to_be_visible();
    split.changes.click();
    expect(&split.divider).to_be_visible();
    split.close();
}

fn goes_with_changes() {
    let split = Split::with_changes();
    expect(&split.divider).to_be_visible();
    split.changes.click();
    expect(&split.divider).not().to_be_visible();
    split.close();
}

fn absent_when_expanded() {
    let split = Split::opened();
    split.changes.click();
    expect(&split.divider).to_be_visible();

    // Expanded, Changes has the whole window and the terminal is not there.
    split.page.get_by_test_id("changes-expand").click();
    expect(&split.divider).not().to_be_visible();
    split.page.get_by_test_id("changes-collapse").click();
    expect(&split.divider).to_be_visible();
    split.close();
}

fn appears_with_browser() {
    let split = Split::opened();
    expect(&split.browser).to_be_visible();
    split.browser.click();
    expect(&split.divider).to_be_visible();
    split.browser.click();
    expect(&split.divider).not().to_be_visible();
    split.close();
}

fn drag_right() {
    let split = Split::with_changes();
    split.start_in_the_middle();
    split.drag(|x| x + 200.0);
    split.expect_share(|share| share.is_some_and(|share| share > 50.0));
    split.close();
}

fn drag_left() {
    let split = Split::with_changes();
    split.start_in_the_middle();
    split.drag(|x| x - 200.0);
    split.expect_share(|share| share.is_some_and(|share| share < 50.0));
    split.close();
}

fn clamped_left() {
    let split = Split::with_changes();
    split.start_in_the_middle();
    split.drag(|_| 0.0);
    split.expect_share(|share| is_same(share, 25.0));
    split.close();
}

fn clamped_right() {
    let split = Split::with_changes();
    split.start_in_the_middle();
    // Far beyond the edge of the page.
    split.drag(|_| 9_999.0);
    split.expect_share(|share| is_same(share, 75.0));
    split.close();
}

fn kept_after_drag() {
    let split = Split::board();
    assert_eq!(split.kept_ratio(), None, "nobody has dragged yet");
    split.open();
    split.show_changes();
    split.drag(|x| x + 150.0);
    poll(|| split.kept_ratio())
        .timeout(3_000)
        .until(Option::is_some);
    let ratio = present(split.kept_ratio(), "ratio that is kept");
    assert!(
        ratio > 0.5,
        "a drag to the right gives the terminal more: {ratio}"
    );
    split.close();
}

fn kept_after_reopening() {
    // It opens the window twice.
    set_timeout(45_000);
    let split = Split::with_changes();
    // Away from the middle, where a window that forgot the ratio would open too.
    uncounted(|| split.drag(|x| x + 150.0));
    split.page.wait_for_function(
        "(task) => window.__zustandStores.session.getState().dividerRatio[task] !== undefined",
        TASK,
        3_000,
    );
    split.escape();

    let ratio = present(split.kept_ratio(), "ratio that is kept");
    split.open();
    // The task also keeps that Changes was open.
    if !split.divider.is_visible() {
        split.changes.click();
    }
    split.divider.wait_visible(3_000);
    let share = split.terminal_share();
    assert!(is_same(share, ratio * 100.0), "{share:?} for {ratio}");
    split.close();
}

fn shared_by_both_panels() {
    let split = Split::with_changes();
    split.drag(|x| x + 120.0);
    split.expect_share(|share| share.is_some_and(|share| share > 50.0));
    let beside_changes = split
        .terminal_share()
        .expect("the divider is still there after the drag");

    split.changes.click();
    expect(&split.divider).not().to_be_visible();
    expect(&split.browser).to_be_visible();
    split.browser.click();
    split.divider.wait_visible(3_000);
    let beside_browser = split.terminal_share();
    assert!(
        is_same(beside_browser, beside_changes),
        "{beside_browser:?} beside the browser and {beside_changes} beside the changes"
    );

    split.browser.click();
    expect(&split.divider).not().to_be_visible();
    split.close();
}

/// The browser of the pane and the terminal would take the moves of the mouse, so a drag lays something over both.
fn overlay_while_dragging() {
    let split = Split::with_changes();
    // It has no test id, and nothing else has all of these classes.
    let overlay = split.page.locator(".fixed.inset-0.z-50.cursor-col-resize");
    expect(&overlay).not().to_be_visible();
    let (x, y) = split.press_divider();
    split.page.mouse_move_in(x + 5.0, y, 2);
    poll(|| overlay.is_visible()).timeout(2_000).to_be(true);
    split.page.mouse_up();
    poll(|| overlay.is_visible()).timeout(2_000).to_be(false);
    split.close();
}

fn drag_tells_the_terminal() {
    let split = Split::with_changes();
    split.count_resizes();
    split.drag(|x| x + 100.0);
    split.expect_resize();
    split.close();
}

/// Without this a terminal keeps its old width for a moment each time a panel comes or goes, until it notices by itself.
fn panel_tells_the_terminal() {
    let split = Split::opened();
    expect(&split.divider).to_have_count(0);
    split.count_resizes();
    split.show_changes();
    split.expect_resize();

    split.page.evaluate("() => { window.__resizes = 0; }");
    split.changes.click();
    split.divider.wait_hidden(3_000);
    split.expect_resize();
    split.close();
}
