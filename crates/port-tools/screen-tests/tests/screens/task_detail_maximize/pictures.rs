//! What is seen of the terminal while the window grows and shrinks, frame by frame.
//! A busy computer may draw no frame while the terminal holds its last one. What only such a frame can show is asked for only when there
//! was one, in a claim that is made each time.
use serde_json::json;

use super::{OVERLAY, Window, expect_square};
use crate::app::page_now;
use crate::counted::present;
use crate::expect::poll;
use crate::layout_change::{
    Recording, expect_no_frame_hold, expect_no_frame_hold_recovery, read_terminal_trace,
    record_layout_change,
};
use crate::locator::{Area, Find};
use crate::one_agent::SESSION;
use crate::steps::set_timeout;

/// A part of the picture with at least so many bright points has text in it.
const HAS_TEXT: usize = 10;

impl Window {
    /// Records what is seen while the button of the window is pressed.
    #[track_caller]
    fn record(&self) -> Recording {
        record_layout_change(&self.page, OVERLAY, || self.button().click())
    }

    /// An agent that draws a new frame for each new size, 130 ms after it.
    #[track_caller]
    fn have_agent_answer(&self, is_full_screen: bool) {
        self.page.evaluate_with(
            include_str!("../seeds/task_detail_maximize_agent.js").trim_end(),
            json!({ "session": SESSION, "isFullScreen": is_full_screen }),
        );
    }

    /// The same with a banner at the top and the box to type into at the bottom, as Claude Code draws it.
    #[track_caller]
    pub fn have_full_screen_agent(&self) {
        self.have_agent_answer(true);
        self.expect_whole_frame();
    }

    /// The agent's frame fits the terminal: its last line is in the last row.
    #[track_caller]
    fn expect_whole_frame(&self) {
        poll(|| {
            let rows = self.rows();
            rows.last()
                .is_some_and(|row| row.starts_with(">> accept edits on"))
        })
        .timeout(8_000)
        .to_be(true);
    }

    /// Where the terminal is. A small picture rounds a part outward, so this stays away from the border of the window and from the
    /// scrollbar, which is drawn also when the text is not.
    #[track_caller]
    fn terminal_area(&self) -> Area {
        let host = self.dialog().locator("[data-terminal-host]").bounding_box();
        let inset = 16.0;
        Area {
            x: host.x + inset,
            y: host.y + inset,
            width: host.width - inset - 32.0,
            height: host.height - inset * 2.0,
        }
    }
}

/// How many bright points this part has in each frame from the change on.
fn bright_since_change(recording: &Recording, part: Area) -> Vec<usize> {
    let changed = recording.stages()[1];
    recording.frames[changed..]
        .iter()
        .map(|frame| recording.bright_points(&frame.picture, part))
        .collect()
}

/// Whether the first frame with the new text is right. Before it comes one without, if any was drawn while the terminal held its own.
fn comes_after_a_held_one(recording: &Recording, first: Option<usize>) -> bool {
    first.is_some_and(|first| first > 0 || recording.held_frames().is_empty())
}

pub fn shows_at_once() {
    set_timeout(45_000);
    let window = Window::open_still();
    let since = page_now();
    window.record().expect_hold_then_draw(1);
    window.expect_one_size(since);
    expect_no_frame_hold_recovery(&window.page, since);
    expect_square(&window.frame());
}

/// The wait for the agent ends right after its first whole frame. That is right only if the terminal has drawn the frame by then.
pub fn ends_on_the_agents_frame() {
    set_timeout(45_000);
    let window = Window::open_still();
    window.have_agent_answer(false);
    let since = page_now();
    let recording = window.record();
    recording.expect_hold_then_draw(1);
    // At most three pictures: the one before, the old text in the large window, and the agent's frame. The console's own lines never show,
    // and neither does the old text laid out for the new width.
    let count = recording.stages().len();
    let told = recording.told();
    assert!(count <= 3, "{told}");
    assert!(recording.held_frames().is_empty() || count == 3, "{told}");
    window.expect_one_size(since);
    expect_no_frame_hold_recovery(&window.page, since);

    // It was the frame that ended the wait, and no time that ran out.
    let ended = read_terminal_trace(&window.page, 0, &["repaint-wait-settled"]);
    let reason = ended.last().map(|one| &one.detail["reason"]);
    assert_eq!(reason, Some(&json!("frame")));
    let grid = window.grid();
    let is_drawn = grid.is_some_and(|grid| {
        let start = format!("{}x", grid.cols);
        grid.viewport_rows.iter().any(|row| row.starts_with(&start))
    });
    assert!(is_drawn, "the agent's frame is not in the terminal");
}

/// The old text does not fill the larger window. Drawn there it would stand small in a corner, so nothing is drawn.
pub fn grows() {
    set_timeout(45_000);
    let window = Window::open_still();
    window.have_full_screen_agent();
    let recording = window.record();
    recording.expect_hold_then_draw(1);

    let shown = bright_since_change(&recording, window.terminal_area());
    let last = shown.last().copied().unwrap_or_default();
    assert!(last > 50, "{shown:?}");
    let first = shown.iter().position(|bright| *bright >= HAS_TEXT);
    let told = recording.told();
    assert!(
        comes_after_a_held_one(&recording, first),
        "{shown:?} ({told})"
    );
    // From then on it is the agent's whole frame, and not the few lines of the console.
    let is_whole = shown[first.unwrap_or_default()..]
        .iter()
        .all(|bright| bright.abs_diff(last) * 10 <= last);
    assert!(is_whole, "{shown:?}");
}

/// An agent has the box to type into at the bottom. So the old text stays at the bottom of the smaller window, and the box is always seen.
pub fn shrinks() {
    set_timeout(45_000);
    let window = Window::open_still();
    window.have_full_screen_agent();
    window.button().click();
    expect_no_frame_hold(&window.page, 3_000);
    window.expect_whole_frame();
    let recording = window.record();
    recording.expect_hold_then_draw(1);

    let area = window.terminal_area();
    let height = area.height * 0.12;
    let top = bright_since_change(&recording, Area { height, ..area });
    let bottom = Area {
        y: area.bottom() - height,
        height,
        ..area
    };
    let bottom = bright_since_change(&recording, bottom);
    let shown = format!("top {top:?}, bottom {bottom:?}");

    // To take the new size the terminal hides its text once, for a moment. The page noted when, and how many frames were drawn meanwhile.
    let trace = read_terminal_trace(
        &window.page,
        0,
        &["frame-hold-finish-start", "frame-hold-finished"],
    );
    let last = |event: &str| trace.iter().rfind(|one| one.event == event);
    let started = last("frame-hold-finish-start").map(|one| one.ts);
    let started = present(started, "start of the new size");
    let finished = last("frame-hold-finished");
    let ended = present(finished.map(|one| one.ts), "end of the new size");
    let hidden = finished.and_then(|one| one.detail["framesHidden"].as_u64());
    let hidden = present(hidden, "count of the hidden frames");

    // The top is empty while the old text is held, and then has the banner for good.
    let filled = top.iter().position(|bright| *bright >= HAS_TEXT);
    let told = recording.told();
    assert!(
        comes_after_a_held_one(&recording, filled),
        "{shown} ({told})"
    );
    let filled = filled.unwrap_or_default();
    let stays = top[filled..].iter().all(|bright| *bright >= HAS_TEXT);
    assert!(stays, "{shown}");

    // Only the hidden moment may be blank. Its place is read from the order of the frames, because the clocks of the page and of the frames
    // are not the same.
    let blank: Vec<usize> = (0..bottom.len())
        .filter(|place| bottom[*place] <= 20)
        .collect();
    assert!(bottom[0] > 20, "the box is gone at the start: {shown}");
    let is_one_run = blank
        .last()
        .is_none_or(|last| last - blank[0] + 1 == blank.len());
    assert!(is_one_run, "it was blank more than once: {shown}");
    assert!(
        blank.last().is_none_or(|last| *last < filled),
        "it was blank after the agent's frame: {shown}"
    );
    assert!(
        blank.len() as u64 <= hidden,
        "{} blank, {hidden} hidden: {shown}",
        blank.len()
    );
    assert!(ended - started <= 1_000, "{} ms", ended - started);
}
