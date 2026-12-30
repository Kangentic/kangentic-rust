//! How many cards a column draws while a board fills: the first one of a page, the one of a project that opens, and one
//! that comes back from the Backlog.
//!
//! A board of 500 tasks shows some 60 of them. Drawing the rest first held up its first picture, and nobody could see
//! them. So a board can start with the cards of one screen, and get the others in pieces shorter than a frame. The
//! column's number, its order and its drag list hold every task from the start, and the page at the end is the same.
//!
//! Nothing is held back unless the page calls [`draw_the_screen_first`], which it does before its first drawing, or
//! [`CardFill::begin`], when another board comes or the same one comes back.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, Listener, next_frame};
use kangentic_ui_stores_board::screen::Screens;

/// No card with the space under it is lower than this, so a column never shows less than fits.
const LOWEST_CARD: f64 = 48.0;
/// How many cards each column gets in the first frame. Some ten columns share it.
const FEWEST: usize = 2;
/// And at the most, while the frames stay short.
const MOST: usize = 12;
/// A frame that took longer than this was late, on a display with 60 of them in a second.
const LATE_MS: f64 = 25.0;

/// A board with fewer tasks is drawn whole. With 100 it saved nothing, and with 500 more than 100 ms.
const WORTH_IT: usize = 200;
/// How long no card is added after a press, so that its answer is not held up.
const AFTER_A_PRESS_MS: f64 = 200.0;

/// `None` draws all.
static LIMIT: GlobalSignal<Option<usize>> = Signal::global(|| None);

/// How many cards of `count` a column draws now. Whoever calls it is drawn again when more may be drawn.
#[must_use]
pub fn cards_to_draw(count: usize) -> usize {
    LIMIT().map_or(count, |limit| limit.min(count))
}

/// Whether no card is held back. Whoever calls it is drawn again with each piece, so ask in a memo.
#[must_use]
pub fn all_are_drawn() -> bool {
    LIMIT().is_none()
}

/// How many cards fill a column of a window this high.
fn that_fit(height: f64) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a window has few pixels, and a number below zero becomes zero"
    )]
    let fit = (height / LOWEST_CARD).ceil() as usize;
    fit + 1
}

/// The next limit, or `None` once the longest column has all of its cards.
fn after(limit: usize, piece: usize, longest: usize) -> Option<usize> {
    let next = limit + piece;
    (next < longest).then_some(next)
}

/// How many cards each column gets next, by how long the frame with the last ones took.
fn piece_after(piece: usize, frame_ms: f64) -> usize {
    if frame_ms > LATE_MS {
        (piece / 2).max(FEWEST)
    } else {
        (piece + 1).min(MOST)
    }
}

/// Holds back what does not fit on the screen. Call it before the first drawing.
pub fn draw_the_screen_first() {
    let (_, height) = page::window_size();
    if height > 0.0 {
        *LIMIT.write() = Some(that_fit(height));
    }
}

/// Adds the cards that were held back, a few in each frame. One lasts as long as the page, and a new board ends what is
/// left of the one before it. A clone is the same.
#[derive(Clone)]
pub struct CardFill(Rc<FillState>);

struct FillState {
    screens: Screens,
    turns: Turns,
    /// What makes a person need a card that is not there yet.
    hurries: RefCell<Vec<Listener>>,
    rests_until: Cell<f64>,
}

/// Which board is the newest.
#[derive(Default)]
struct Turns(Cell<u64>);

impl Turns {
    fn next(&self) -> u64 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }

    fn is_newest(&self, turn: u64) -> bool {
        self.0.get() == turn
    }
}

/// How many cards of a board with so many tasks a column draws first, in a window this high.
fn first_limit(tasks: usize, height: f64) -> Option<usize> {
    (tasks >= WORTH_IT && height > 0.0).then(|| that_fit(height))
}

impl CardFill {
    #[must_use]
    pub fn new(screens: Screens) -> Self {
        Self(Rc::new(FillState {
            screens,
            turns: Turns::default(),
            hurries: RefCell::default(),
            rests_until: Cell::new(0.0),
        }))
    }

    /// A board with so many tasks is about to be drawn. Holds back what does not fit on the screen, or nothing on a small
    /// board. What comes back is for [`Self::draw_the_rest`].
    #[must_use]
    pub fn begin(&self, tasks: usize) -> u64 {
        let (_, height) = page::window_size();
        let limit = first_limit(tasks, height);
        // A press on the board before this one holds nothing up here.
        self.0.rests_until.set(0.0);
        let hurries = limit.map_or_else(Vec::new, |_| self.hear_hurries());
        let _before = self.0.hurries.replace(hurries);
        self.limit_to(limit);
        self.0.turns.next()
    }

    /// Scrolling a column, pressing into one, a key in one or a Tab anywhere brings all cards at once. A press elsewhere is
    /// answered first.
    fn hear_hurries(&self) -> Vec<Listener> {
        let Some(window) = page::window() else {
            return Vec::new();
        };
        let hear = |name| {
            let fill = self.clone();
            Listener::capture(&window, name, move |event| {
                if !is_in_a_column(&event) && !walks_the_page(&event) {
                    fill.0.rests_until.set(page::now() + AFTER_A_PRESS_MS);
                    return;
                }
                fill.limit_to(None);
                // This is one of them, so they go after it.
                let hurries = fill.0.hurries.take();
                next_frame(move || drop(hurries));
            })
        };
        vec![hear("wheel"), hear("pointerdown"), hear("keydown")]
    }

    /// Adds the others, once the first ones are on the screen. `longest` is how many the longest column has.
    pub fn draw_the_rest(&self, turn: u64, longest: impl Fn() -> usize + 'static) {
        if !self.0.turns.is_newest(turn) || self.limit().is_none() {
            return;
        }
        let rest = Rest {
            fill: self.clone(),
            turn,
            longest: Rc::new(longest),
            piece: FEWEST,
            began: page::now(),
        };
        rest.go_on();
    }

    fn limit(&self) -> Option<usize> {
        let _screens = self.0.screens.enter();
        *LIMIT.peek()
    }

    fn limit_to(&self, limit: Option<usize>) {
        let _screens = self.0.screens.enter();
        if *LIMIT.peek() != limit {
            *LIMIT.write() = limit;
        }
    }
}

/// The columns of the board that shows, by which another one is told.
#[derive(Default)]
pub struct ShownColumns(RefCell<Vec<String>>);

impl ShownColumns {
    /// Whether these are the columns of another board. A board that only gained or lost one is the same.
    #[must_use]
    pub fn change_to(&self, columns: Vec<String>) -> bool {
        let before = self.0.replace(columns);
        let now = self.0.borrow();
        !now.is_empty() && !now.iter().any(|column| before.contains(column))
    }
}

/// What is left to draw of one board.
struct Rest {
    fill: CardFill,
    turn: u64,
    longest: Rc<dyn Fn() -> usize>,
    piece: usize,
    /// When the last piece was added.
    began: f64,
}

impl Rest {
    fn go_on(self) {
        next_frame(move || self.add());
    }

    fn add(mut self) {
        let fill = &self.fill;
        if !fill.0.turns.is_newest(self.turn) {
            return;
        }
        let now = page::now();
        if now < fill.0.rests_until.get() {
            self.began = now;
            return self.go_on();
        }
        self.piece = piece_after(self.piece, now - self.began);
        self.began = now;
        let limit = fill.limit();
        let next = limit.and_then(|limit| after(limit, self.piece, (self.longest)()));
        fill.limit_to(next);
        if next.is_none() {
            fill.0.hurries.take();
        } else {
            self.go_on();
        }
    }
}

/// Whether this is the key that goes from one element to the next. From outside it can lead to the last card of a column.
fn walks_the_page(event: &web_sys::Event) -> bool {
    use wasm_bindgen::JsCast as _;

    let key = event.dyn_ref::<web_sys::KeyboardEvent>();
    key.is_some_and(|key| key.key() == "Tab" && !key.ctrl_key())
}

fn is_in_a_column(event: &web_sys::Event) -> bool {
    use wasm_bindgen::JsCast as _;

    let target = event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    let list = target.and_then(|target| target.closest("[data-swimlane-task-list]").ok().flatten());
    list.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_filled_and_the_rest_follows_until_all_are_there() {
        let first = that_fit(900.0);
        assert!(first as f64 * LOWEST_CARD > 900.0);
        let mut limit = Some(first);
        let mut frames = 0;
        while let Some(now) = limit {
            limit = after(now, FEWEST, 100);
            assert!(limit.is_none_or(|next| next > now && next < 100));
            frames += 1;
        }
        assert_eq!(frames, (100 - first).div_ceil(FEWEST));
        assert_eq!(
            after(first, FEWEST, 3),
            None,
            "a short board is there at once"
        );
    }

    #[test]
    fn only_a_large_board_in_a_window_is_held_back() {
        assert_eq!(first_limit(WORTH_IT, 900.0), Some(that_fit(900.0)));
        assert_eq!(first_limit(WORTH_IT - 1, 900.0), None);
        assert_eq!(first_limit(500, 0.0), None, "there is no window yet");
    }

    #[test]
    fn a_new_board_ends_what_is_left_of_the_one_before() {
        let turns = Turns::default();
        let first = turns.next();
        assert!(turns.is_newest(first));
        let second = turns.next();
        assert!(!turns.is_newest(first));
        assert!(turns.is_newest(second));
    }

    #[test]
    fn a_board_is_another_one_when_it_shares_no_column() {
        let shown = ShownColumns::default();
        let change = |columns: &[&str]| {
            let columns = columns.iter().map(|column| (*column).to_owned());
            shown.change_to(columns.collect())
        };
        assert!(change(&["a", "b"]));
        assert!(!change(&["b", "a", "c"]), "a new column");
        assert!(!change(&["c"]), "columns that were removed");
        assert!(change(&["d", "e"]), "another project");
        assert!(!change(&[]), "no project");
        assert!(change(&["d", "e"]), "a project after none");
    }

    #[test]
    fn a_late_frame_makes_the_pieces_smaller_and_a_quick_one_larger() {
        let (mut piece, mut drawn, mut frames) = (FEWEST, 0, 0);
        while drawn < 500 {
            piece = piece_after(piece, 16.7);
            drawn += piece;
            frames += 1;
        }
        assert_eq!(piece, MOST);
        assert!(frames < 60, "500 cards are there within a second");
        assert_eq!(piece_after(MOST, 40.0), MOST / 2);
        assert_eq!(piece_after(FEWEST, 400.0), FEWEST);
    }
}
