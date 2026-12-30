//! A card with a work tree may be on its way to Done, which asks for the state of the remotes. So its drag fetches them from the start,
//! and nothing waits for the answer. Whether the core really fetches is decided there, and has tests of its own.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator, pattern};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "dragging a worktree-backed card warms the remote fetch for its worktree, a plain card does not",
        fetches_for_a_work_tree,
    ),
    (
        "the card follows the pointer while the remotes are still being fetched",
        follows_during_the_fetch,
    ),
    (
        "a rejecting prefetchRemotes does not break the drag: the drop still lands and nothing surfaces",
        survives_a_failed_fetch,
    ),
]);

const WITH_WORK_TREE: &str = "Worktree backed card";
const PLAIN: &str = "Plain card";

struct Board {
    page: Page,
    /// The path of the work tree.
    work_tree: String,
}

fn middle(area: Area) -> (f64, f64) {
    (area.x + area.width / 2.0, area.y + area.height / 2.0)
}

impl Board {
    /// Two cards in To Do, one of them with a work tree.
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        create_project(&page, "Fetching");
        create_task(&page, WITH_WORK_TREE, "");
        create_task(&page, PLAIN, "");
        let work_tree = page.read(
            "async (title) => {
              const board = window.__zustandStores.board;
              const taskId = board.getState().tasks.find((task) => task.title === title).id;
              const change = { taskId, newBaseBranch: 'main', enableWorktree: true };
              const updated = await window.electronAPI.tasks.switchBranch(change);
              await board.getState().loadBoard();
              return updated.worktree_path ?? '';
            }",
            WITH_WORK_TREE,
        );
        Self { page, work_tree }
    }

    fn card_in(&self, lane: &str, title: &str) -> Locator {
        self.page
            .locator(&format!("[data-swimlane-name=\"{lane}\"] [data-task-id]"))
            .having_text(title)
    }

    fn held(&self, title: &str) -> Locator {
        self.page.locator(".drag-overlay").having_text(title)
    }

    /// Takes a card of To Do into the hand, and says where the mouse took it.
    #[track_caller]
    fn pick_up(&self, title: &str) -> (f64, f64) {
        let (x, y) = middle(self.card_in("To Do", title).bounding_box());
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        // A press becomes a drag after five pixels.
        self.page.mouse_move_in(x + 12.0, y, 3);
        expect(&self.held(title)).timeout(2_000).to_be_visible();
        (x, y)
    }

    #[track_caller]
    fn drag_and_let_go(&self, title: &str) {
        self.pick_up(title);
        self.page.mouse_up();
        self.held(title).wait_detached(15_000);
    }

    /// The work trees for which the core was asked to fetch.
    #[track_caller]
    fn fetched(&self) -> Value {
        self.page
            .evaluate("() => window.__mockPrefetchRemotesCalls ?? []")
    }
}

fn fetches_for_a_work_tree() {
    let board = Board::open();
    assert!(!board.work_tree.is_empty(), "the task has no work tree");
    assert_eq!(board.fetched(), json!([]));

    board.drag_and_let_go(PLAIN);
    assert_eq!(board.fetched(), json!([]));

    board.drag_and_let_go(WITH_WORK_TREE);
    poll(|| board.fetched())
        .timeout(2_000)
        .to_be(json!([board.work_tree]));
}

fn follows_during_the_fetch() {
    let board = Board::open();
    let page = &board.page;
    // A fetch that never ends.
    page.evaluate(
        "() => {
          window.__asked = 0;
          window.electronAPI.git.prefetchRemotes = () => {
            window.__asked += 1;
            return new Promise(() => {});
          };
        }",
    );
    let (x, y) = board.pick_up(WITH_WORK_TREE);
    assert_eq!(page.evaluate("() => window.__asked"), 1);

    let held = board.held(WITH_WORK_TREE);
    let before = held.bounding_box().x;
    page.mouse_move_in(x + 132.0, y + 60.0, 6);
    poll(|| held.bounding_box().x - before).until(|way| *way > 90.0);
    page.mouse_move_in(x, y, 6);
    page.mouse_up();
    expect(&page.locator(".drag-overlay"))
        .timeout(3_000)
        .to_have_count(0);
}

fn survives_a_failed_fetch() {
    let board = Board::open();
    let page = &board.page;
    page.evaluate("() => { window.__mockPrefetchRemotesShouldReject = true; }");

    let lane = page.locator(r#"[data-swimlane-name="Executing"]"#);
    lane.evaluate("(lane) => lane.scrollIntoView({ inline: 'nearest', behavior: 'instant' })");
    let place = lane.bounding_box();
    board.pick_up(WITH_WORK_TREE);
    page.mouse_move_in(place.x + place.width / 2.0, place.y + 120.0, 15);
    // The column lights up once the card would land in it.
    expect(&lane)
        .timeout(2_000)
        .to_have_class(pattern("drop-highlight", ""));
    page.mouse_up();

    let fetches = || board.fetched().as_array().map_or(0, Vec::len);
    poll(fetches).timeout(2_000).until(|count| *count > 0);
    expect(&board.card_in("Executing", WITH_WORK_TREE))
        .timeout(3_000)
        .to_be_visible();
    expect(&page.locator(".drag-overlay"))
        .timeout(3_000)
        .to_have_count(0);
    assert_eq!(unexpected_errors(), [""; 0]);
    // The user hears nothing of it either. The notices of the two tasks made before can still be there.
    let others = page
        .get_by_test_id("toast")
        .having_text(pattern("^(?!Task created)", ""));
    assert_eq!(others.count(), 0);
}
