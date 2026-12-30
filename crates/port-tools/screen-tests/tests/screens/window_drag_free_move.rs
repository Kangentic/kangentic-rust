//! A window that is dragged by its title bar: when it docks, and when it only moves.
//!
//! Docking looks at the pointer: a window docks on the pane under it, and on the screen when it reaches an edge. A title bar that
//! already lies over another window would so dock at the smallest move. That is why the pointer first has to go a way, the budget,
//! before a window dock arms. A screen dock has no budget, because the edge is reached only on purpose, and a window at the top
//! has less room above it than the budget. The numbers have tests of their own. These are the only ones with a real pointer, and
//! they look at the store of the windows and at no pixel.
use serde_json::{Value, json};

use crate::app::{fill, open_app, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Area, Find};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a nudge over an overlapping window repositions it instead of docking",
        nudge,
    ),
    (
        "maximize is reachable for a window already at the top of the overlay",
        maximize,
    ),
    (
        "a screen dock arms at the overlay edge, not before it",
        screen_dock,
    ),
    (
        "a screen dock at the bottom edge snaps to the bottom half, never a tile pair",
        bottom_dock,
    ),
    (
        "Escape mid-drag cancels the drag and does NOT close the window",
        escape,
    ),
    (
        "a deliberate drag onto another window still docks",
        window_dock,
    ),
    (
        "the free-move budget re-anchors at undock, not the original press point",
        re_anchor,
    ),
    (
        "Escape during a tiled-group move clears every pane transform and leaves the tree untouched",
        group_escape,
    ),
]);

/// The budget: `FREE_MOVE_RADIUS_PX` of the window manager.
const BUDGET: f64 = 120.0;
/// Inside the 6 pixels at an edge where a screen dock arms.
const AT_EDGE: f64 = 2.0;

/// Where the two windows start: x, y, width and height, as parts of the area. The middle of the dragged title bar lies over the
/// other window, so the dock would be armed as the button goes down.
const DRAGGED: [f64; 4] = [0.05, 0.05, 0.45, 0.6];
const TARGET: [f64; 4] = [0.2, 0.0, 0.45, 0.6];

fn geometry([x, y, w, h]: [f64; 4]) -> Value {
    json!({ "x": x, "y": y, "w": w, "h": h })
}

/// A function for the page that has the store of the windows as `store`, and its argument as `given`.
macro_rules! with_store {
    ($body:literal) => {
        concat!(
            "(given) => { const store = window.__zustandStores.window.getState(); ",
            $body,
            " }"
        )
    };
}

/// The state of the dragged window, that of the other one, and whether the two are tiled.
type States = (String, String, bool);

/// Two tasks, both open in windows that overlap.
struct Windows {
    page: Page,
    dragged: String,
    target: String,
}

impl Windows {
    #[track_caller]
    fn open() -> Self {
        let run = run_id();
        let dragged_task = format!("task-free-move-dragged-{run}");
        let target_task = format!("task-free-move-target-{run}");
        let seed = fill(
            include_str!("seeds/window_drag_free_move.js"),
            &[
                ("PROJECT_ID", &format!("proj-free-move-{run}")),
                ("RUN_ID", &run),
                ("DRAGGED_TASK_ID", &dragged_task),
                ("TARGET_TASK_ID", &target_task),
            ],
        );
        // Wide, so that two panes side by side have the room they need.
        let page = open_app(
            &Open {
                size: Some((1920, 1080)),
                ..Open::default()
            },
            &[&seed],
        );
        page.wait_for_selector("text=Kangentic", 15_000);
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(10_000);

        let card = page.locator(&format!("[data-task-id=\"{dragged_task}\"]"));
        card.wait_visible(10_000);
        card.click();
        // The first window covers the card of the second task.
        page.evaluate_with(
            "(id) => { window.__zustandStores.session.getState().setDetailTaskId(id); }",
            &target_task,
        );
        expect(&page.get_by_test_id("task-detail-dialog"))
            .timeout(10_000)
            .to_have_count(2);
        let (dragged, target) = page.read(
            with_store!(
                "const byTask = (task) => Object.values(store.windows)
                   .find((one) => one.kind === 'task-detail' && one.anchor === task);
                 const dragged = byTask(given.draggedTask);
                 const target = byTask(given.targetTask);
                 if (!dragged || !target) throw new Error('both task-detail windows must be open');
                 store.setGeometry(target.id, given.target);
                 store.setGeometry(dragged.id, given.dragged);
                 store.focusWindow(dragged.id);
                 return [dragged.id, target.id];"
            ),
            json!({
                "draggedTask": dragged_task, "targetTask": target_task,
                "dragged": geometry(DRAGGED), "target": geometry(TARGET),
            }),
        );
        Self {
            page,
            dragged,
            target,
        }
    }

    #[track_caller]
    fn states(&self) -> States {
        self.page.read(
            with_store!(
                "const state = (id) => store.windows[id]?.state ?? 'gone';
                 return [state(given[0]), state(given[1]), store.tileTree !== null];"
            ),
            [&self.dragged, &self.target],
        )
    }

    /// Waits until both windows are like this, and tiled or not.
    #[track_caller]
    fn expect_states(&self, dragged: &str, target: &str, is_tiled: bool) {
        poll(|| self.states()).to_be((dragged.to_owned(), target.to_owned(), is_tiled));
    }

    /// The same, where the other window does not matter.
    #[track_caller]
    fn expect_dragged(&self, state: &str, is_tiled: bool) {
        poll(|| self.states()).until(|seen| seen.0 == state && seen.2 == is_tiled);
    }

    #[track_caller]
    fn expect_state(&self, state: &str) {
        poll(|| self.states().0).to_be(state);
    }

    #[track_caller]
    fn close_target(&self) {
        self.page
            .evaluate_with(with_store!("store.closeWindow(given);"), &self.target);
    }

    #[track_caller]
    fn maximize(&self) {
        self.page
            .evaluate_with(with_store!("store.maximizeWindow(given);"), &self.dragged);
        self.expect_state("maximized");
    }

    #[track_caller]
    fn place(&self, id: &str, at: [f64; 4]) {
        self.page.evaluate_with(
            with_store!("store.setGeometry(given.id, given.at); store.focusWindow(given.id);"),
            json!({ "id": id, "at": geometry(at) }),
        );
    }

    /// Where the store has the dragged window.
    #[track_caller]
    fn rect(&self) -> Value {
        self.page.evaluate_with(
            with_store!("return store.windows[given]?.geometry ?? null;"),
            &self.dragged,
        )
    }

    #[track_caller]
    fn tree_rect(&self) -> Value {
        self.page
            .evaluate(with_store!("return store.tileTreeRect;"))
    }

    /// The window at the left or the top of the tiles.
    #[track_caller]
    fn first_tile(&self) -> Value {
        self.page.evaluate(with_store!(
            "const first = (node) => {
               if (!node) return null;
               return node.kind === 'leaf' ? node.windowId ?? null : first(node.children?.[0] ?? null);
             };
             return first(store.tileTree);"
        ))
    }

    /// The middle of the title bar, which has no control. It waits until the bar stands still, because a new window grows as it
    /// opens and the raw mouse waits for nothing.
    #[track_caller]
    fn grab_point(&self) -> (f64, f64) {
        let bar = self
            .page
            .get_by_test_id(&format!("window-frame-{}", self.dragged))
            .get_by_test_id("task-detail-titlebar");
        let mut before: Option<Area> = None;
        let mut has_settled = || {
            let place = bar.try_bounding_box();
            let is_still = place.is_some_and(|place| place.width > 0.0) && place == before;
            before = place;
            is_still
        };
        poll(&mut has_settled)
            .pauses(&[30, 30, 50, 50, 100, 150, 200])
            .to_be(true);
        before.expect("the title bar is drawn").middle()
    }

    /// The area the windows lie in.
    #[track_caller]
    fn overlay(&self) -> Area {
        let [x, y, width, height] = self.page.read(
            r#"(id) => {
              const frame = document.querySelector(`[data-testid="window-frame-${id}"]`);
              const box = frame.parentElement.getBoundingClientRect();
              return [box.left, box.top, box.width, box.height];
            }"#,
            &self.dragged,
        );
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[track_caller]
    fn drag(&self, from: (f64, f64), to: (f64, f64), steps: u32) {
        self.page.mouse_move(from.0, from.1);
        self.page.mouse_down();
        self.page.mouse_move_in(to.0, to.1, steps);
        self.page.mouse_up();
    }

    /// Drags the title bar until the pointer is at a point of the area.
    #[track_caller]
    fn drag_to(&self, point: impl Fn(Area) -> (f64, f64)) {
        let to = point(self.overlay());
        self.drag(self.grab_point(), to, 14);
    }
}

fn nudge() {
    let windows = Windows::open();
    assert_eq!(windows.states().0, "floating");
    let (x, y) = windows.grab_point();
    // Without this the test would pass on two windows that lie apart.
    let is_over = windows.page.evaluate_with(
        r#"({ id, x, y }) => {
          const rect = document.querySelector(`[data-testid="window-frame-${id}"]`)?.getBoundingClientRect();
          return !!rect && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
        }"#,
        json!({ "id": windows.target, "x": x, "y": y }),
    );
    assert_eq!(
        is_over, true,
        "the title bar does not lie over the other window"
    );

    let by = (BUDGET * 0.4).round();
    let (x, y) = windows.grab_point();
    windows.drag((x, y), (x + by, y + by), 12);
    windows.expect_states("floating", "floating", false);
}

/// The budget once held for the screen's edges too. A window at the top then never went far enough to be maximized.
fn maximize() {
    let windows = Windows::open();
    windows.close_target();
    windows.place(&windows.dragged, [0.25, 0.0, 0.5, 0.6]);
    windows.drag_to(|area| (area.middle().0, area.y + AT_EDGE));
    windows.expect_state("maximized");
}

fn screen_dock() {
    let windows = Windows::open();
    windows.close_target();
    windows.place(&windows.dragged, [0.25, 0.2, 0.5, 0.6]);
    // The window itself is past the edge here, and the pointer is not.
    windows.drag_to(|area| (area.right() - 120.0, area.middle().1));
    windows.expect_state("floating");

    // That drag moved it.
    windows.place(&windows.dragged, [0.25, 0.2, 0.5, 0.6]);
    windows.drag_to(|area| (area.right() - AT_EDGE, area.middle().1));
    windows.expect_state("snapped");
}

/// The bottom half has no other half beside it. Sent the way of the left and right edges it would also be snapped, but on the
/// right, so only its place tells.
fn bottom_dock() {
    let windows = Windows::open();
    windows.close_target();
    windows.place(&windows.dragged, [0.25, 0.2, 0.5, 0.4]);
    windows.drag_to(|area| (area.middle().0, area.bottom() - AT_EDGE));
    windows.expect_dragged("snapped", false);
    assert_eq!(
        windows.rect(),
        json!({ "x": 0, "y": 0.5, "w": 1, "h": 0.5 })
    );
}

/// Escape closes the window in front. In the middle of a drag it once did that too, and the user lost the window.
fn escape() {
    let windows = Windows::open();
    let page = &windows.page;
    let before = windows.rect();
    let (x, y) = windows.grab_point();
    // Far enough and over the other window, so that a dock is armed.
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + BUDGET * 2.0, y + 150.0, 12);
    page.press("Escape");
    page.mouse_up();
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(2);
    windows.expect_dragged("floating", false);
    assert_eq!(windows.rect(), before);

    // Without a drag it still closes.
    page.press("Escape");
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(1);
}

fn window_dock() {
    let windows = Windows::open();
    // The left third of the other window, away from every edge of the screen.
    windows.drag_to(|area| {
        let x = area.x + (TARGET[0] + TARGET[2] * 0.12) * area.width;
        let y = area.y + (TARGET[1] + TARGET[3] * 0.5) * area.height;
        (x, y)
    });
    windows.expect_states("tiled", "tiled", true);
    assert_eq!(windows.first_tile(), windows.dragged);
}

/// A maximized window gets smaller under the pointer as the drag begins, and the budget counts from there. Counted from where the
/// button went down, it would be used up far too early.
fn re_anchor() {
    let windows = Windows::open();
    let page = &windows.page;
    windows.place(&windows.dragged, DRAGGED);
    windows.maximize();
    let (x, y) = windows.grab_point();
    let area = windows.overlay();

    // The first jump makes the window small. `under` and `over` are what the pointer goes on from there.
    let jump = (BUDGET * 0.83).round();
    let under = (BUDGET * 0.42).round();
    let over = (BUDGET * 1.5).round();
    assert!(jump + under > BUDGET, "the two ways would not differ");
    assert!(under < BUDGET, "the two ways would not differ");

    // The other window lies under the end of both ways, so that a missing dock comes from the budget.
    let start = x - area.x + jump;
    let (left, right) = (start + under - 40.0, start + over + 40.0);
    let height = (y - area.y + 100.0) / area.height;
    let place = [left / area.width, 0.0, (right - left) / area.width, height];
    windows.place(&windows.target, place);

    let jump_and_go = |(x, y): (f64, f64), further: f64| {
        page.mouse_move(x, y);
        page.mouse_down();
        page.mouse_move(x + jump, y);
        page.mouse_move_in(x + jump + further, y, 4);
        page.mouse_up();
    };
    jump_and_go((x, y), under);
    windows.expect_dragged("floating", false);
    windows.maximize();
    jump_and_go(windows.grab_point(), over);
    windows.expect_dragged("tiled", true);
}

/// A group moves by a style on each of its windows. The one that was not grabbed would keep that style for ever, and stand in
/// another place than the store says.
fn group_escape() {
    let windows = Windows::open();
    let page = &windows.page;
    // Tiles that do not fill the area move as a group.
    page.evaluate_with(
        with_store!("store.dockIntoWindow(given[0], given[1], 'right');"),
        [&windows.dragged, &windows.target],
    );
    windows.expect_states("tiled", "tiled", true);
    let before = windows.tree_rect();

    let (x, y) = windows.grab_point();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 60.0, y + 40.0, 6);
    page.press("Escape");
    page.mouse_up();
    let transforms = page.evaluate_with(
        r#"(ids) => ids.map((id) => (
          document.querySelector(`[data-testid="window-frame-${id}"]`)?.style.transform ?? null
        ))"#,
        [&windows.dragged, &windows.target],
    );
    assert_eq!(transforms, json!(["", ""]));
    windows.expect_states("tiled", "tiled", true);
    assert_eq!(windows.tree_rect(), before);
}
