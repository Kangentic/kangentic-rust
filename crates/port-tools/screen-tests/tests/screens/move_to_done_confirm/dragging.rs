//! What all tests of a move between columns share: a board with a card in Executing, the drag, and what they read of both.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;

/// The title of the card that `OneAgent` puts on the board.
pub const TITLE: &str = "The one task";
pub const SECOND: &str = "task-two";
pub const SECOND_TITLE: &str = "The second task";
/// The branch that the board has for the work tree of the card.
pub const BRANCH: &str = "ready-to-ship-abcd1234";
/// Makes the look into a work tree slow, so that many frames are drawn while it runs.
pub const SLOW_CHECK: &str = "window.__mockCheckPendingChangesDelayMs = 400;";
/// No task is on its way to Done any more.
pub const NONE_IN_FLIGHT: &str =
    "state.completingTask === null && state.completingTaskIds.size === 0";

/// A board with one card in Executing, which has no agent. The fields go over the usual ones of a task.
pub fn one_card(fields: Value) -> OneAgent {
    let mut task = fields;
    task["base_branch"] = json!("main");
    task["use_worktree"] = json!(1);
    OneAgent {
        task,
        lane: Some("Executing"),
        without_session: true,
        ..OneAgent::default()
    }
}

/// The same with a work tree. A move that takes the work tree away first looks for changes in it.
pub fn with_worktree() -> OneAgent {
    one_card(json!({ "worktree_path": "/mock/worktrees/one", "branch_name": BRANCH }))
}

/// A seed that puts a second card on the board, at this place of the column with this id.
pub fn second_card(lane: &str, position: u32) -> String {
    let fields = json!({
        "id": SECOND, "display_id": 2, "title": SECOND_TITLE, "swimlane_id": lane, "position": position,
    });
    format!(
        "window.__mockPreConfigure((state) => {{ state.tasks.push({{ ...state.tasks[0], ...{fields} }}); }});"
    )
}

/// Has the look into the work tree find so much, and this branch.
pub fn pending(files: u32, commits: u32, branch: Option<&str>) -> String {
    let found = json!({
        "hasPendingChanges": true, "uncommittedFileCount": files, "unpushedCommitCount": commits,
        "currentBranch": branch,
    });
    format!("window.__mockPendingChangesResult = {found};")
}

/// Has the look into the work tree fail from now on.
#[track_caller]
pub fn break_checks(page: &Page) {
    page.evaluate(
        "() => {
          window.electronAPI.git.checkPendingChanges = async () => { throw new Error('git binary not found'); };
        }",
    );
}

/// Keeps what the page asks when it looks into a work tree. The answer stays as it was.
#[track_caller]
pub fn watch_checks(page: &Page) {
    page.evaluate(
        "() => {
          const { git } = window.electronAPI;
          const check = git.checkPendingChanges;
          window.__askedAbout = null;
          git.checkPendingChanges = async (input) => {
            window.__askedAbout = input;
            return check(input);
          };
        }",
    );
}

/// What it asked last, or `null`.
#[track_caller]
pub fn asked_about(page: &Page) -> Value {
    page.evaluate("() => window.__askedAbout")
}

pub fn lane(page: &Page, column: &str) -> Locator {
    page.locator(&format!(r#"[data-swimlane-name="{column}"]"#))
}

/// The card with this title, in one column.
pub fn card_in(page: &Page, column: &str, title: &str) -> Locator {
    lane(page, column).locator(&format!("text={title}"))
}

/// The card with this title, in whichever column it is.
pub fn card(page: &Page, title: &str) -> Locator {
    page.locator(r#"[data-testid="swimlane"]"#)
        .locator(&format!("text={title}"))
        .first()
}

/// The card that flies into Done after a drop.
pub fn flying(page: &Page) -> Locator {
    page.locator(".flying-card")
}

/// The value of an expression that has the state of the board as `state`.
#[track_caller]
pub fn board_says(page: &Page, expression: &str) -> Value {
    page.evaluate(&format!(
        "() => {{ const state = window.__zustandStores.board.getState(); return {expression}; }}"
    ))
}

/// The name of the column that the board has the first card in.
#[track_caller]
pub fn column_of_card(page: &Page) -> Value {
    let expression = format!(
        "state.swimlanes.find((lane) => lane.id === state.tasks.find((task) => task.id === '{TASK}')?.swimlane_id)?.name"
    );
    board_says(page, &expression)
}

/// Whether the core has the first card among the finished ones.
#[track_caller]
pub fn is_archived(page: &Page) -> bool {
    page.read(
        "async (id) => (await window.electronAPI.tasks.listArchived()).some((task) => task.id === id)",
        TASK,
    )
}

/// Presses on a card and moves it as far as a drag needs to begin. Gives back where in the column to go, so deep below its top.
#[track_caller]
pub fn press_card(page: &Page, card: &Locator, column: &str, depth: f64) -> (f64, f64) {
    let target = lane(page, column);
    card.wait_visible(5_000);
    target.wait_visible(5_000);
    target.evaluate(
        "(column) => { column.scrollIntoView({ inline: 'nearest', behavior: 'instant' }); }",
    );
    let area = target.bounding_box();
    let (x, y) = card.bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 10.0, y, 3);
    (area.middle().0, area.y + depth)
}

/// A move before that would come too early for what listens to it.
#[track_caller]
pub fn expect_drag_began(page: &Page, limit: u64) {
    poll(|| board_says(page, "state.activeTask !== null"))
        .timeout(limit)
        .to_be(true);
}

/// Drags the card with this title into Done, and lets go once Done shows that it would take it.
#[track_caller]
pub fn drop_on_done(page: &Page, title: &str) {
    let (x, y) = press_card(page, &card(page, title), "Done", 120.0);
    expect_drag_began(page, 2_000);
    page.mouse_move_in(x, y, 15);
    expect(&lane(page, "Done").locator(".drop-zone-active"))
        .timeout(2_000)
        .to_be_visible();
    page.mouse_up();
}

/// Waits until this task has landed: nothing flies any more, and the board has it among the finished ones.
#[track_caller]
pub fn expect_archived(page: &Page, task: &str, limit: u64) {
    let expression =
        format!("{NONE_IN_FLIGHT} && state.archivedTasks.some((task) => task.id === '{task}')");
    poll(|| board_says(page, &expression))
        .timeout(limit)
        .to_be(true);
}

/// Done counts these finished tasks and shows a card for each.
#[track_caller]
pub fn expect_in_done(page: &Page, titles: &[&str]) {
    let done = lane(page, "Done");
    expect(&done.get_by_text(format!("Completed ({})", titles.len()))).to_be_visible();
    for title in titles {
        let card = done.locator(r#"[data-testid="compact-title"]"#);
        expect(&card.having_text(*title)).to_be_visible();
    }
}

/// Notes from now on how often the board had a task on its way to Done, and which tasks landed there.
#[track_caller]
pub fn watch_completions(page: &Page) {
    page.evaluate(
        "() => {
          const seen = { flights: 0, landed: [] };
          window.__completions = seen;
          window.__zustandStores.board.subscribe((state) => {
            if (state.completingTask !== null && state.completingTask !== undefined) seen.flights += 1;
            if (state.recentlyArchivedId) seen.landed.push(state.recentlyArchivedId);
          });
        }",
    );
}

/// The two of `watch_completions`. A task is in the list once for each change of the board while it was the last one.
#[track_caller]
pub fn completions(page: &Page) -> (u32, Vec<String>) {
    page.read(
        "() => [window.__completions.flights, window.__completions.landed]",
        (),
    )
}

/// Looks at each frame from now on whether a column shows a card with this title. A flash is over long before a test could look.
#[track_caller]
pub fn watch_column(page: &Page, column: &str, title: &str) {
    page.evaluate_with(
        r#"([column, title]) => {
          window.__isCardSeen = false;
          const look = () => {
            const lane = document.querySelector(`[data-swimlane-name="${column}"]`);
            if (lane?.textContent?.includes(title)) window.__isCardSeen = true;
            window.__nextLook = requestAnimationFrame(look);
          };
          look();
        }"#,
        [column, title],
    );
}

/// Whether a frame showed it. Nobody looks after that.
#[track_caller]
pub fn has_seen_card(page: &Page) -> bool {
    page.read(
        "() => { cancelAnimationFrame(window.__nextLook); return window.__isCardSeen; }",
        (),
    )
}

/// Sends a task on its way to Done without a drag. With a project it waits there until somebody lets it land.
#[track_caller]
pub fn start_completion(page: &Page, task: &str, project: Option<&str>) {
    page.evaluate_with(
        "([id, projectId]) => {
          const state = window.__zustandStores.board.getState();
          const task = state.tasks.find((one) => one.id === id);
          const done = state.swimlanes.find((lane) => lane.role === 'done');
          if (!task || !done) throw new Error('the board has no such task, or no Done');
          const flight = {
            taskId: id, targetSwimlaneId: done.id, targetPosition: 0, originSwimlaneId: task.swimlane_id, task,
            startRect: { left: 100, top: 100, width: 200, height: 80 },
          };
          if (projectId) state.setCompletingTask({ ...flight, projectId }, { gated: true });
          else state.setCompletingTask(flight);
        }",
        json!([task, project]),
    );
}
