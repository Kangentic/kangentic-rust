//! A column that runs one agent at a time shows its cards in the order in which they will run: the one that runs, those that wait, then
//! the paused ones and those without an agent. These look at what is drawn, at the drags that change it, the gap for a card in the
//! hand, and the slide of a card that gets another place. The rules of the order have tests of their own.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, load_app, mock_page, page_now, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the running card is on top, then the line, then the rest, and each change slides only what moved",
        slides_what_moved,
    ),
    (
        "a drag inside the column changes the line and nothing else",
        drags_inside,
    ),
    (
        "a card from another column lands where the gap opened, below the running card and inside the line",
        drags_from_another_column,
    ),
    (
        "nothing slides as a project switch settles, and a later change still does",
        after_a_project_switch,
    ),
]);

// The cards of Merge, which runs one agent at a time, by what their agents do.
const RUNNING: &str = "running";
const NEXT: &str = "next";
const SECOND: &str = "second";
const PAUSED: &str = "paused";
const IDLE: &str = "idle";
/// Planning runs as many as there are, so its cards stay as they are.
const PLANNING: [&str; 4] = ["plain", "mover-0", "mover-1", "mover-2"];
const MOVERS: [&str; 3] = ["mover-0", "mover-1", "mover-2"];

#[derive(Debug, Deserialize)]
struct Slide {
    task: String,
    duration: f64,
}

struct Board {
    page: Page,
}

/// A card in the hand, and how far its middle is from the mouse.
struct Drag<'a> {
    page: &'a Page,
    offset: (f64, f64),
}

fn middle(area: Area) -> (f64, f64) {
    (area.x + area.width / 2.0, area.y + area.height / 2.0)
}

fn card(task: &str) -> String {
    format!("[data-swimlane-task-list] > [data-task-id=\"{task}\"]")
}

impl Drag<'_> {
    /// Brings the middle of the card to the middle of that place.
    #[track_caller]
    fn carry_to(&self, place: Area) {
        let (x, y) = middle(place);
        self.page
            .mouse_move_in(x - self.offset.0, y - self.offset.1, 12);
    }

    #[track_caller]
    fn drop_here(self) {
        self.page.mouse_up();
        self.expect_over();
    }

    #[track_caller]
    fn expect_over(&self) {
        expect(&self.page.locator(".drag-overlay")).to_have_count(0);
    }
}

impl Board {
    #[track_caller]
    fn open() -> Self {
        Self::open_after(|_| {})
    }

    /// With something that has to be in the page before the app is.
    #[track_caller]
    fn open_after(prepare: fn(&Page)) -> Self {
        let how = Open {
            size: Some(WINDOW),
            ..Open::default()
        };
        let page = mock_page(&how, &[], &[include_str!("seeds/column_run_order.js")]);
        prepare(&page);
        load_app(&page);
        page.locator(&card(IDLE)).wait_visible(15_000);
        Self { page }
    }

    /// The cards of a column from top to bottom.
    #[track_caller]
    fn drawn_in(&self, lane: &str) -> Value {
        self.page
            .locator(&format!(
                "[data-swimlane-name=\"{lane}\"] [data-swimlane-task-list] > [data-task-id]"
            ))
            .evaluate_all("(cards) => cards.map((card) => card.dataset.taskId)")
    }

    #[track_caller]
    fn expect_drawn(&self, tasks: &[&str]) {
        poll(|| self.drawn_in("Merge")).to_be(json!(tasks));
    }

    /// The tasks of Merge as the core has them, which is the order in which it starts them.
    #[track_caller]
    fn stored(&self) -> Value {
        self.page.evaluate(
            "async () => {
              const tasks = await window.electronAPI.tasks.list();
              const lane = tasks.find((task) => task.id === 'running').swimlane_id;
              return tasks.filter((task) => task.swimlane_id === lane)
                .sort((one, other) => one.position - other.position).map((task) => task.id);
            }",
        )
    }

    #[track_caller]
    fn expect_stored(&self, tasks: &[&str]) {
        poll(|| self.stored()).to_be(json!(tasks));
    }

    /// The core says that the agents of these tasks are something else now, all before the page draws again.
    #[track_caller]
    fn push(&self, changes: &[(&str, Value)]) {
        self.page.evaluate_with(
            "(changes) => {
              for (const [task, change] of changes) {
                const session = window.__runOrderSessions.find((one) => one.id === 'sess-' + task);
                Object.assign(session, change);
                window.__mockFireStatus(session.id, { ...session });
              }
            }",
            changes,
        );
    }

    #[track_caller]
    fn pause(&self, task: &str) {
        self.push(&[(
            task,
            json!({ "status": "suspended", "suspendedBy": "user" }),
        )]);
    }

    #[track_caller]
    fn queue(&self, task: &str) {
        self.push(&[(task, json!({ "status": "queued", "suspendedBy": null }))]);
    }

    /// The agent that runs is done, and the next one starts.
    #[track_caller]
    fn start_the_next(&self) {
        self.push(&[
            (RUNNING, json!({ "status": "exited", "exitCode": 0 })),
            (NEXT, json!({ "status": "running", "suspendedBy": null })),
        ]);
    }

    /// The slides since the last call, by their cards.
    #[track_caller]
    fn take_slides(&self) -> Vec<Slide> {
        let mut slides: Vec<Slide> = self.page.read("() => window.__slides.splice(0)", ());
        slides.sort_by(|one, other| one.task.cmp(&other.task));
        slides
    }

    #[track_caller]
    fn take_slid(&self) -> Vec<String> {
        self.take_slides()
            .into_iter()
            .map(|slide| slide.task)
            .collect()
    }

    /// Nothing slides in the first moment after a board is there. This waits until that is over.
    #[track_caller]
    fn wait_out_the_arrival(&self) {
        let now = || -> f64 { self.page.read("() => performance.now()", ()) };
        let end = now() + 1_500.0;
        poll(now).until(|now| *now > end);
    }

    #[track_caller]
    fn place_of(&self, task: &str) -> Area {
        self.page.locator(&card(task)).first().bounding_box()
    }

    /// Takes a card into the hand. It has to move five pixels for that.
    #[track_caller]
    fn pick_up(&self, task: &str) -> Drag<'_> {
        let page = &self.page;
        let (x, y) = middle(self.place_of(task));
        page.mouse_move(x, y);
        page.mouse_down();
        page.mouse_move_in(x + 10.0, y, 3);
        let ghost = page.locator(".drag-overlay");
        expect(&ghost).to_have_count(1);
        let held = middle(ghost.first().bounding_box());
        Drag {
            page,
            offset: (held.0 - (x + 10.0), held.1 - y),
        }
    }

    #[track_caller]
    fn drag_onto(&self, task: &str, other: &str) {
        let place = self.place_of(other);
        let drag = self.pick_up(task);
        drag.carry_to(place);
        drag.drop_here();
    }

    /// The cards of Merge that made room for the one in the hand: all below the gap.
    #[track_caller]
    fn expect_parted(&self, tasks: &[&str]) {
        let cards = self
            .page
            .locator(r#"[data-swimlane-name="Merge"] [data-task-id][data-drop-shift]"#);
        poll(|| cards.evaluate_all("(cards) => cards.map((card) => card.dataset.taskId)"))
            .to_be(json!(tasks));
    }
}

fn slides_what_moved() {
    let board = Board::open();
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    assert_eq!(board.drawn_in("Planning"), json!(PLANNING));
    board.wait_out_the_arrival();
    assert_eq!(board.take_slid(), [""; 0]);

    // A paused task leaves the line, and the cards below come up.
    board.pause(NEXT);
    board.expect_drawn(&[RUNNING, SECOND, NEXT, PAUSED, IDLE]);
    let slides = board.take_slides();
    let slid: Vec<&str> = slides.iter().map(|slide| slide.task.as_str()).collect();
    assert_eq!(slid, [NEXT, SECOND]);
    assert!(
        slides
            .iter()
            .all(|slide| (slide.duration - 200.0).abs() < f64::EPSILON),
        "{slides:?}"
    );

    // Its place in the line is the stored one, which nobody wrote meanwhile.
    board.queue(NEXT);
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    assert_eq!(board.take_slid(), [NEXT, SECOND]);
    assert_eq!(board.stored(), json!([NEXT, SECOND, RUNNING, PAUSED, IDLE]));

    // Without animations the order still changes.
    board.page.evaluate(
        "() => window.__zustandStores.config.setState(({ config }) => ({ config: { ...config, animationsEnabled: false } }))",
    );
    expect(&board.page.locator("html")).to_have_class(pattern("no-motion", ""));
    board.start_the_next();
    board.expect_drawn(&[NEXT, SECOND, RUNNING, PAUSED, IDLE]);
    assert_eq!(board.take_slid(), [""; 0]);
}

fn drags_inside() {
    let board = Board::open();
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    let moves = || {
        board
            .page
            .evaluate("() => window.__mockMoveProjectIds?.length ?? 0")
    };

    // One that waits starts sooner.
    board.drag_onto(SECOND, NEXT);
    board.expect_drawn(&[RUNNING, SECOND, NEXT, PAUSED, IDLE]);
    board.expect_stored(&[SECOND, NEXT, RUNNING, PAUSED, IDLE]);

    // Above the one that runs is the first place in the line.
    board.drag_onto(NEXT, RUNNING);
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    board.expect_stored(&[NEXT, SECOND, RUNNING, PAUSED, IDLE]);

    // The one that runs goes back to the top, and the core hears nothing.
    let before = moves();
    board.drag_onto(RUNNING, SECOND);
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    assert_eq!(moves(), before);

    // One without an agent never gets into the line.
    board.drag_onto(IDLE, NEXT);
    board.expect_drawn(&[RUNNING, NEXT, SECOND, IDLE, PAUSED]);

    // While a card is in the hand, nothing else moves.
    let drag = board.pick_up(SECOND);
    drag.carry_to(board.place_of(SECOND));
    board.start_the_next();
    poll(|| {
        board.page.evaluate(
            "() => window.__zustandStores.session.getState()._sessionByTaskId.get('next')?.status",
        )
    })
    .to_be("running");
    settle_frames(&board.page, 2);
    assert_eq!(
        board.drawn_in("Merge"),
        json!([RUNNING, NEXT, SECOND, IDLE, PAUSED])
    );
    // The key alone ends it, before the mouse lets go.
    board.page.press("Escape");
    drag.expect_over();
    board.page.mouse_up();
    board.expect_drawn(&[NEXT, SECOND, RUNNING, IDLE, PAUSED]);
}

fn drags_from_another_column() {
    let board = Board::open();
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    let [first, second, third] = MOVERS;

    // Between two that wait.
    let place = board.place_of(SECOND);
    let drag = board.pick_up(first);
    drag.carry_to(place);
    board.expect_parted(&[SECOND, PAUSED, IDLE]);
    drag.drop_here();
    board.expect_drawn(&[RUNNING, NEXT, first, SECOND, PAUSED, IDLE]);
    board.expect_stored(&[NEXT, first, SECOND, RUNNING, PAUSED, IDLE]);

    // Over the one that runs, the gap is below it.
    let place = board.place_of(RUNNING);
    let drag = board.pick_up(second);
    drag.carry_to(place);
    board.expect_parted(&[NEXT, first, SECOND, PAUSED, IDLE]);
    drag.drop_here();
    board.expect_drawn(&[RUNNING, second, NEXT, first, SECOND, PAUSED, IDLE]);
    board.expect_stored(&[second, NEXT, first, SECOND, RUNNING, PAUSED, IDLE]);

    // Among the paused ones, the gap is at the end of the line.
    let place = board.place_of(IDLE);
    let drag = board.pick_up(third);
    drag.carry_to(place);
    board.expect_parted(&[PAUSED, IDLE]);
    drag.drop_here();
    board.expect_drawn(&[RUNNING, second, NEXT, first, SECOND, third, PAUSED, IDLE]);
    board.expect_stored(&[second, NEXT, first, SECOND, RUNNING, PAUSED, IDLE, third]);
}

fn after_a_project_switch() {
    let board = Board::open_after(|page| page.install_clock(None));
    let page = &board.page;
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    board.wait_out_the_arrival();
    board.take_slides();

    // The time stands still, so the change always comes in the first moment after the switch.
    page.pause_clock_at(page_now() + 1_000);
    page.get_by_test_id("project-row-proj-run-order-other")
        .click();
    poll(|| {
        page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
    })
    .to_be("proj-run-order-other");
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    board.pause(NEXT);
    board.expect_drawn(&[RUNNING, SECOND, NEXT, PAUSED, IDLE]);
    assert_eq!(board.take_slid(), [""; 0]);

    page.resume_clock();
    board.wait_out_the_arrival();
    board.queue(NEXT);
    board.expect_drawn(&[RUNNING, NEXT, SECOND, PAUSED, IDLE]);
    assert_eq!(board.take_slid(), [NEXT, SECOND]);
}
