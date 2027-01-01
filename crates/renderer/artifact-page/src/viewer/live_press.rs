//! Clicks on a live board while a tool is on. The board is covered then, so that a drag marks it. Its page is handed
//! the click, presses the button, link or field that is there, and answers what it found.

use std::collections::BTreeMap;
use std::rc::Rc;

use kangentic_shared_content::artifacts::viewer_protocol::ViewerPoint;

use super::boards::MountedBoard;
use super::requests::index_of;
use super::{BoardPress, Page, Timer, Viewer};
use crate::loose::Loose;

/// How long a board has to take a click. It answers at once unless its page is busy, and a busy page takes a real
/// click late too.
const LIVE_PRESS_MS: f64 = 1000.0;
/// How long it has after that to say what the click was.
const LIVE_PRESS_ANSWER_MS: f64 = 250.0;

/// A click that the board has not answered.
#[derive(Debug)]
struct LivePress<Node> {
    entry: Rc<MountedBoard<Node>>,
    board: usize,
    point: ViewerPoint,
    count: i32,
    /// When nothing there takes the click, it picks the element under it.
    picks: bool,
    /// The board was asked again, with its frame focused.
    focused: bool,
}

#[derive(Debug)]
pub(super) struct LivePresses<Node> {
    last_id: u32,
    waiting: BTreeMap<u32, LivePress<Node>>,
}

impl<Node> Default for LivePresses<Node> {
    fn default() -> Self {
        Self {
            last_id: 0,
            waiting: BTreeMap::new(),
        }
    }
}

impl<P: Page> Viewer<P> {
    pub(super) fn forget_live_presses(&mut self) {
        for id in std::mem::take(&mut self.live_presses.waiting).into_keys() {
            self.page.stop_timer(Timer::LivePress(id));
        }
    }

    /// The clicks still waiting work the page, but pick nothing when they find nothing there.
    pub(super) fn drop_live_misses(&mut self) {
        for press in self.live_presses.waiting.values_mut() {
            press.picks = false;
        }
    }

    pub(super) fn press_live_page(
        &mut self,
        entry: Rc<MountedBoard<P::Node>>,
        board: usize,
        point: &ViewerPoint,
        count: i32,
        picks: bool,
    ) {
        self.live_presses.last_id += 1;
        let id = self.live_presses.last_id;
        let press = LivePress {
            entry,
            board,
            point: *point,
            count,
            picks,
            focused: false,
        };
        self.ask_live_page(id, &press);
        self.live_presses.waiting.insert(id, press);
    }

    /// Each ask has its own time, so a slow board that found a field still gets the press that focuses it.
    fn ask_live_page(&self, id: u32, press: &LivePress<P::Node>) {
        self.page.post_press(
            &press.entry.page.frame,
            &BoardPress {
                id,
                x: press.point.x,
                y: press.point.y,
                count: press.count,
                until: (self.page.wall_clock() + LIVE_PRESS_MS).into(),
                focused: press.focused,
            },
        );
        self.page
            .start_timer(Timer::LivePress(id), LIVE_PRESS_MS + LIVE_PRESS_ANSWER_MS);
    }

    pub(super) fn live_press_unanswered(&mut self, id: u32) {
        if let Some(press) = self.live_presses.waiting.remove(&id) {
            self.miss_live_press(&press);
        }
    }

    fn miss_live_press(&mut self, press: &LivePress<P::Node>) {
        if press.picks {
            self.send_pick(press.board, &press.point);
        }
    }

    /// A board's answer, taken only from the board that was handed the click.
    pub(super) fn hear_live_press(&mut self, entry: &Rc<MountedBoard<P::Node>>, answer: &Loose) {
        let id = answer.get("id").as_integer().and_then(index_of);
        let Some(id) = id.and_then(|id| u32::try_from(id).ok()) else {
            return;
        };
        let waiting = self.live_presses.waiting.remove(&id);
        let Some(mut press) = waiting else { return };
        if !Rc::ptr_eq(&press.entry, entry) {
            self.live_presses.waiting.insert(id, press);
            return;
        }
        self.page.stop_timer(Timer::LivePress(id));
        // A field takes the keyboard, so its frame gets that first and the board is asked once more.
        if answer.get("field").is_true() && !press.focused {
            press.focused = true;
            self.page.focus(&press.entry.page.frame);
            self.ask_live_page(id, &press);
            self.live_presses.waiting.insert(id, press);
            return;
        }
        if !answer.get("found").is_true() {
            self.miss_live_press(&press);
        }
    }
}
