//! A card dragged with the mouse: into another column, past a column, and up and down inside its own.
use crate::app::{create_project, launch_page};
use crate::board::create_task;
use crate::counted::present;
use crate::expect::expect;
use crate::locator::{Area, Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Drag and Drop > drag task from To Do to Planning",
        to_planning,
    ),
    (
        "Drag and Drop > drag task from To Do to Code Review",
        to_code_review,
    ),
    (
        "Drag and Drop > drag task from Planning to Code Review",
        on_from_planning,
    ),
    (
        "Drag and Drop > reorder task within column (top to bottom)",
        down_in_its_column,
    ),
    (
        "Drag and Drop > reorder task within column (bottom to top)",
        up_in_its_column,
    ),
]);

const TO_DO: &str = "To Do";
const PLANNING: &str = "Planning";
const CODE_REVIEW: &str = "Code Review";

struct Board {
    page: Page,
}

fn middle(area: Area) -> (f64, f64) {
    (area.x + area.width / 2.0, area.y + area.height / 2.0)
}

impl Board {
    /// A board with these cards in To Do, from top to bottom.
    #[track_caller]
    fn with(titles: &[&str]) -> Self {
        let page = launch_page();
        create_project(&page, "Dragging");
        for title in titles {
            create_task(&page, title, "Something to drag");
        }
        Self { page }
    }

    fn lane(&self, name: &str) -> Locator {
        self.page
            .locator(&format!("[data-swimlane-name=\"{name}\"]"))
    }

    fn title_in(&self, lane: &str, title: &str) -> Locator {
        self.lane(lane).get_by_text(title)
    }

    /// The title of a card, in whatever column it is.
    fn title(&self, title: &str) -> Locator {
        self.page
            .get_by_test_id("swimlane")
            .get_by_text(title)
            .first()
    }

    /// The copy of the card that follows the mouse.
    fn held(&self, title: &str) -> Locator {
        self.page.locator(".drag-overlay").having_text(title)
    }

    #[track_caller]
    fn let_go(&self, title: &str) {
        self.page.mouse_up();
        self.held(title).wait_detached(15_000);
    }

    #[track_caller]
    fn drag_to_column(&self, title: &str, column: &str) {
        let target = self.lane(column);
        target.evaluate(
            "(column) => column.scrollIntoView({ inline: 'nearest', behavior: 'instant' })",
        );
        let (x, y) = middle(self.title(title).bounding_box());
        let place = target.bounding_box();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        // A press becomes a drag after five pixels.
        self.page.mouse_move_in(x + 10.0, y, 3);
        self.held(title).wait_visible(15_000);
        self.page
            .mouse_move_in(place.x + place.width / 2.0, place.y + 80.0, 30);
        // The column lights up once the card would land in it.
        self.page.wait_for_selector(
            &format!("[data-swimlane-name=\"{column}\"].drop-highlight"),
            15_000,
        );
        self.let_go(title);
    }

    /// Drags a card onto another one of its column.
    #[track_caller]
    fn drag_onto(&self, title: &str, other: &str) {
        let (x, y) = middle(self.title(title).bounding_box());
        let (end_x, end_y) = middle(self.title(other).bounding_box());
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        let first_step = if end_y > y { 10.0 } else { -10.0 };
        self.page.mouse_move_in(x, y + first_step, 3);
        expect(&self.held(title)).timeout(2_000).to_be_visible();
        self.page.mouse_move_in(end_x, end_y, 20);
        // The other card makes room once this one would take its place.
        self.page.wait_for_function(
            "(title) => {
              const cards = [...document.querySelectorAll('[data-swimlane-task-list] > [data-task-id]')];
              const card = cards.find((one) => one.textContent.includes(title));
              return Boolean(card) && new DOMMatrix(getComputedStyle(card).transform).m42 !== 0;
            }",
            other,
            15_000,
        );
        self.let_go(title);
    }

    /// The card is in the second column, and no longer in the first.
    #[track_caller]
    fn expect_moved(&self, title: &str, from: &str, to: &str) {
        expect(&self.title_in(to, title).first()).to_be_visible();
        expect(&self.title_in(from, title))
            .not()
            .timeout(3_000)
            .to_be_visible();
    }

    #[track_caller]
    fn expect_in_to_do(&self, titles: &[&str]) {
        for title in titles {
            expect(&self.title_in(TO_DO, title).first()).to_be_visible();
        }
    }

    #[track_caller]
    fn expect_above(&self, upper: &str, lower: &str) {
        let place = |title| {
            let area = self.title_in(TO_DO, title).first().try_bounding_box();
            present(area, "place of the card")
        };
        let (upper, lower) = (place(upper), place(lower));
        assert!(upper.y < lower.y, "{} and {}", upper.y, lower.y);
    }
}

fn to_planning() {
    let board = Board::with(&["Plan me"]);
    board.expect_in_to_do(&["Plan me"]);
    board.drag_to_column("Plan me", PLANNING);
    board.expect_moved("Plan me", TO_DO, PLANNING);
}

fn to_code_review() {
    let board = Board::with(&["Review me"]);
    board.expect_in_to_do(&["Review me"]);
    board.drag_to_column("Review me", CODE_REVIEW);
    board.expect_moved("Review me", TO_DO, CODE_REVIEW);
}

fn on_from_planning() {
    let board = Board::with(&["Go on"]);
    board.drag_to_column("Go on", PLANNING);
    expect(&board.title_in(PLANNING, "Go on").first()).to_be_visible();
    board.drag_to_column("Go on", CODE_REVIEW);
    board.expect_moved("Go on", PLANNING, CODE_REVIEW);
}

fn down_in_its_column() {
    let board = Board::with(&["Card one", "Card two", "Card three"]);
    board.expect_in_to_do(&["Card one", "Card three"]);
    board.drag_onto("Card one", "Card three");
    board.expect_in_to_do(&["Card one", "Card two", "Card three"]);
    board.expect_above("Card two", "Card one");
}

fn up_in_its_column() {
    let board = Board::with(&["Card one", "Card two", "Card three"]);
    board.expect_in_to_do(&["Card three"]);
    board.drag_onto("Card three", "Card one");
    board.expect_in_to_do(&["Card one", "Card two", "Card three"]);
    board.expect_above("Card three", "Card two");
}
