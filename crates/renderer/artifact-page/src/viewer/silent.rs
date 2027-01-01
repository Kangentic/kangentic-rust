//! Boards that have loaded and have not said how high they are.
//!
//! A board measures itself when the browser first lays it out. The browser stops drawing what is out of view, so a
//! board that had no turn before that stays silent, at the height every board starts with, until somebody moves to
//! it. A new height of its frame still reaches it. So its frame gets one pixel more and loses it again, until the
//! board answers or has had its turns.

use super::boards::BoardFrame;
use super::{Page, Timer, Viewer, px};

const ASK_EVERY_MS: f64 = 150.0;
/// Even, so that after the last turn each frame has its own height again.
const ASK_TURNS: u32 = 6;
const NUDGE: f64 = 1.0;

impl<Node> BoardFrame<Node> {
    fn nudge(&self) -> f64 {
        if self.nudged.get() { NUDGE } else { 0.0 }
    }

    /// How high the frame is drawn.
    pub fn frame_height(&self) -> f64 {
        self.sizing.get().height + self.nudge()
    }

    /// The height a board means with its first answer. A page that fills its frame says the frame's height, and the
    /// pixel that asked is not part of it. The frame may have lost that pixel before the answer is here.
    ///
    /// Two pages end a pixel off, because one number does not tell them apart: one that really is that high, and
    /// one that is higher than its frame by a fixed part.
    pub fn said_height(&self, height: Option<f64>) -> Option<f64> {
        let own = self.sizing.get().height;
        let answers = self.asked.get() && !self.heard.get();
        height.map(|height| {
            if answers && height.to_bits() == (own + NUDGE).to_bits() {
                own
            } else {
                height
            }
        })
    }
}

impl<P: Page> Viewer<P> {
    /// Asks each board that has not said its height.
    pub(super) fn ask_silent_boards(&mut self) {
        self.stop_asking();
        // A picture is taken of one board, which is in view, and has a wait of its own. A page that is read as a
        // whole names no board.
        if !self.still.on || self.page.query("b").is_none() {
            self.ask_turns = ASK_TURNS;
            self.ask_once_more();
        }
    }

    pub(super) fn ask_once_more(&mut self) {
        let mut asks = false;
        for page in self.frames() {
            if !page.heard.get() {
                page.asked.set(true);
                self.set_nudged(page, !page.nudged.get());
                asks = true;
            }
        }
        self.ask_turns = self.ask_turns.saturating_sub(1);
        if asks && self.ask_turns > 0 {
            self.page.start_timer(Timer::SilentBoards, ASK_EVERY_MS);
        }
    }

    /// Gives every frame its own height again.
    pub(super) fn stop_asking(&self) {
        self.page.stop_timer(Timer::SilentBoards);
        for page in self.frames() {
            self.stop_nudge(page);
        }
    }

    pub(super) fn stop_nudge(&self, page: &BoardFrame<P::Node>) {
        if page.nudged.get() {
            self.set_nudged(page, false);
        }
    }

    fn set_nudged(&self, page: &BoardFrame<P::Node>, nudged: bool) {
        page.nudged.set(nudged);
        self.page
            .set_style(&page.frame, "height", &px(page.frame_height()));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::fake::play;

    const TOKEN: &str = "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

    fn height_of(board: u32, height: u32) -> Value {
        json!({ "do": "message", "from": board, "data": { "kngBoardHeight": height } })
    }

    fn wait(milliseconds: u32) -> Value {
        json!({ "do": "advance", "wait": milliseconds })
    }

    fn load(nth: u32) -> Value {
        json!({ "do": "load", "on": "iframe", "nth": nth })
    }

    /// Opens a canvas of two boards, 800 wide. Both load and paint, and only the first says its height. Returns
    /// the heights of the two frames and the state of the page after each of the steps.
    fn after_each(query: &str, steps: &[Value]) -> Vec<(Vec<String>, String)> {
        let painted = |from: u32| json!({ "do": "message", "from": from, "data": { "kngBoardPainted": true } });
        let drawn = [load(0), height_of(0, 700), load(1), painted(0), painted(1)];
        after_each_from(query, &json!({ "version": 1 }), &drawn, steps)
    }

    /// The same for a canvas that is asked for with `request`, and did `before` once its boards were known.
    fn after_each_from(
        query: &str,
        request: &Value,
        before: &[Value],
        steps: &[Value],
    ) -> Vec<(Vec<String>, String)> {
        let board =
            |name: &str| json!({ "file": format!("{name}.html"), "title": name, "width": 800 });
        let manifest = json!({ "title": "Two", "boards": [board("first"), board("second")] });
        // A page whose address names the version opens it by itself.
        let show = json!({ "do": "call", "command": "show", "with": [request] });
        let mut played = if query.contains("v=") {
            vec![]
        } else {
            vec![show]
        };
        played.push(
            json!({ "do": "answer", "url": "canvas.json", "status": 200, "text": manifest.to_string() }),
        );
        played.extend_from_slice(before);
        for step in steps {
            played.extend([step.clone(), json!({ "do": "page" })]);
        }
        let query = format!("?a={TOKEN}{query}");
        let log = play(&json!({ "query": query, "steps": played }));
        let pages = log.iter().filter(|entry| entry[0] == "page");
        pages
            .map(|entry| read(entry[1].as_str().unwrap()))
            .collect()
    }

    fn read(html: &str) -> (Vec<String>, String) {
        let between = |text: &str, from: &str, to: &str| {
            let rest = text.split_once(from).unwrap().1;
            rest.split_once(to).unwrap().0.to_owned()
        };
        let frames = html.split("<iframe ").skip(1);
        let heights = frames
            .filter(|frame| frame.starts_with("referrerpolicy"))
            .map(|frame| between(frame, "height:", ";"));
        (
            heights.collect(),
            between(html, "data-viewer-state=\"", "\""),
        )
    }

    fn stands(second: &str, state: &str) -> (Vec<String>, String) {
        (
            vec!["700px".to_owned(), second.to_owned()],
            state.to_owned(),
        )
    }

    #[test]
    fn asks_a_board_that_said_no_height_until_it_answers() {
        let steps = [
            wait(200),
            wait(150),
            wait(150),
            height_of(1, 1568),
            wait(2000),
        ];
        assert_eq!(
            after_each("", &steps),
            [
                stands("501px", "loading"),
                stands("500px", "loading"),
                stands("501px", "loading"),
                stands("1568px", "laid-out"),
                stands("1568px", "laid-out"),
            ]
        );
    }

    /// Publishing reads all boards of a page that is out of sight, and takes its heights from it.
    #[test]
    fn asks_the_boards_of_a_page_that_is_read_as_a_whole() {
        let steps = [wait(200), height_of(1, 1568), wait(150)];
        assert_eq!(
            after_each("&v=1&still=1", &steps),
            [
                stands("501px", "loading"),
                stands("1568px", "laid-out"),
                stands("1568px", "laid-out"),
            ]
        );
    }

    #[test]
    fn leaves_a_board_that_never_answers_at_its_own_height() {
        assert_eq!(
            after_each("", &[wait(5000), wait(200)]),
            [stands("500px", "loading"), stands("500px", "loading")]
        );
    }

    #[test]
    fn takes_the_asking_pixel_off_a_page_that_fills_its_frame() {
        assert_eq!(
            after_each("", &[wait(200), height_of(1, 501), height_of(1, 500)])[1..],
            [stands("500px", "laid-out"), stands("500px", "laid-out")]
        );
    }

    /// The frame has lost its pixel by the time the answer arrives.
    #[test]
    fn takes_the_asking_pixel_off_an_answer_that_comes_late() {
        let steps = [wait(200), wait(150), height_of(1, 501), height_of(1, 500)];
        assert_eq!(
            after_each("", &steps)[1..],
            [
                stands("500px", "loading"),
                stands("500px", "laid-out"),
                stands("500px", "laid-out"),
            ]
        );
    }

    /// 501 is one more than the height the board starts with, and no pixel asked for it.
    #[test]
    fn keeps_the_height_of_a_board_that_was_never_asked() {
        let before = [load(0), height_of(0, 700), load(1), height_of(1, 501)];
        assert_eq!(
            after_each_from("", &json!({ "version": 1 }), &before, &[wait(400)]),
            [stands("501px", "laid-out")]
        );
    }

    #[test]
    fn takes_a_pixel_that_a_board_grows_by_after_its_answer() {
        let steps = [wait(200), height_of(1, 500), height_of(1, 501)];
        assert_eq!(
            after_each("", &steps),
            [
                stands("501px", "loading"),
                stands("500px", "laid-out"),
                stands("501px", "laid-out"),
            ]
        );
    }

    #[test]
    fn keeps_asking_while_another_board_changes_its_height() {
        let (heights, _) = &after_each("", &[wait(200), height_of(0, 950)])[1];
        assert_eq!(heights, &["950px", "501px"]);
    }

    #[test]
    fn asks_a_silent_original_beside_the_boards() {
        let request = json!({ "version": 1, "beside": "original" });
        let before = [
            load(0),
            height_of(0, 700),
            load(1),
            height_of(1, 600),
            load(2),
        ];
        let steps = [wait(100), wait(300), height_of(0, 950), height_of(2, 1568)];
        let states = after_each_from("", &request, &before, &steps);
        let beside = |state: usize| -> f64 {
            let height = states[state].0[2].trim_end_matches("px");
            height.parse().unwrap()
        };
        assert_eq!(beside(1) - beside(0), 1.0);
        assert_eq!(beside(2) - beside(0), 1.0);
        assert_eq!(states[3].0, ["950px", "600px", "1568px"]);
        assert_eq!(states[3].1, "laid-out");
    }

    #[test]
    fn asks_once_the_last_board_has_loaded_late() {
        let before = [load(0), height_of(0, 700)];
        let steps = [wait(1600), load(1), wait(400)];
        assert_eq!(
            after_each_from("", &json!({ "version": 1 }), &before, &steps),
            [
                stands("500px", "timed-out"),
                stands("500px", "timed-out"),
                stands("501px", "timed-out"),
            ]
        );
    }

    /// A picture waits for its board in a way of its own.
    #[test]
    fn asks_no_board_that_a_picture_is_taken_of() {
        let states = after_each_from("&v=1&still=1&b=1", &Value::Null, &[load(0)], &[wait(400)]);
        assert_eq!(states, [(vec!["500px".to_owned()], "loading".to_owned())]);
    }

    #[test]
    fn asks_no_board_that_goes_for_another_version() {
        let next = json!({ "do": "call", "command": "show", "with": [{ "version": 2 }] });
        let manifest = json!({ "title": "One", "boards": [{ "file": "new.html", "title": "new", "width": 800 }] });
        let answer = json!({ "do": "answer", "url": "canvas.json", "status": 200, "text": manifest.to_string() });
        let states = after_each("", &[wait(200), next, answer, wait(400)]);
        assert_eq!(states[1], stands("501px", "loading"));
        for (heights, _) in &states[2..] {
            assert!(!heights.contains(&"501px".to_owned()), "{heights:?}");
        }
    }
}
