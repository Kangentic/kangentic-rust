//! How many cards a column draws while the first board of a page fills.
//!
//! A board of 500 tasks shows some 60 of them. Drawing the rest first held up its first picture, and nobody could see
//! them. So a page can start with the cards of one screen, and add the others in pieces shorter than a frame. The
//! column's number, its order and its drag list hold every task from the start, and the page at the end is the same.
//!
//! Nothing is held back unless the page calls [`draw_the_screen_first`], which it does before its first drawing.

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

/// Holds nothing back on a board of so few tasks. Call it before that board is drawn.
pub fn draw_a_small_board_whole(screens: &Screens, tasks: usize) {
    if tasks < WORTH_IT {
        let _screens = screens.enter();
        *LIMIT.write() = None;
    }
}

/// Holds back what does not fit on the screen. Call it before the first drawing.
pub fn draw_the_screen_first() {
    let (_, height) = page::window_size();
    if height > 0.0 {
        *LIMIT.write() = Some(that_fit(height));
    }
}

/// What makes a person need a card that is not there yet.
type Hurries = Rc<RefCell<Vec<Listener>>>;

/// Adds the cards that were held back, a few in each frame. `longest` is how many the longest column has. Scrolling a
/// column, pressing into one or a key in one brings all of them at once. A press elsewhere is answered first.
pub fn draw_the_rest(screens: Screens, longest: impl Fn() -> usize + 'static) {
    let is_whole = {
        let _screens = screens.enter();
        LIMIT.peek().is_none()
    };
    if is_whole {
        return;
    }
    let hurries = Hurries::default();
    let rests_until = Rc::new(Cell::new(0.0));
    if let Some(window) = page::window() {
        let hear = |name| {
            let (screens, hurries) = (screens.clone(), Rc::clone(&hurries));
            let rests_until = Rc::clone(&rests_until);
            Listener::capture(&window, name, move |event| {
                if !is_in_a_column(&event) {
                    rests_until.set(page::now() + AFTER_A_PRESS_MS);
                    return;
                }
                let _screens = screens.enter();
                *LIMIT.write() = None;
                // This is one of them, so they go after it.
                let hurries = hurries.take();
                next_frame(move || drop(hurries));
            })
        };
        hurries.replace(vec![hear("wheel"), hear("pointerdown"), hear("keydown")]);
    }
    let fill = Fill {
        screens,
        longest: Rc::new(longest),
        hurries,
        rests_until,
        piece: FEWEST,
        began: page::now(),
    };
    fill.go_on();
}

/// What is left to draw.
struct Fill {
    screens: Screens,
    longest: Rc<dyn Fn() -> usize>,
    hurries: Hurries,
    rests_until: Rc<Cell<f64>>,
    piece: usize,
    /// When the last piece was added.
    began: f64,
}

impl Fill {
    fn go_on(self) {
        next_frame(move || self.add());
    }

    fn add(mut self) {
        let now = page::now();
        if now < self.rests_until.get() {
            self.began = now;
            return self.go_on();
        }
        self.piece = piece_after(self.piece, now - self.began);
        self.began = now;
        let is_done = {
            let _screens = self.screens.enter();
            let limit = *LIMIT.peek();
            let next = limit.and_then(|limit| after(limit, self.piece, (self.longest)()));
            if limit != next {
                *LIMIT.write() = next;
            }
            next.is_none()
        };
        if is_done {
            self.hurries.take();
        } else {
            self.go_on();
        }
    }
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
