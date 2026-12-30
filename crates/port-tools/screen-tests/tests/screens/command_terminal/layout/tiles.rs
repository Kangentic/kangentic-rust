//! What the terminals do inside of the panel: one fills it while the others go on behind it, the seam between two is dragged, and a
//! terminal changes places with another by its header.
//!
//! The agent of a terminal draws its whole screen again for each new size. So a terminal gets one size for each change, and keeps its last
//! frame until the new one is drawn.
use serde::Deserialize;
use serde_json::{Value, json};

use super::{HOLD, Hold, PANEL_AREA, Panel, STEP, TOLERANCE, WITH_DRAGS, expect_near, is_near};
use crate::app::{WINDOW, page_now, settle_frames};
use crate::expect::{expect, poll};
use crate::layout_change::{
    expect_no_frame_hold, expect_no_frame_hold_recovery, is_manager_resize_gate_open,
    record_layout_change,
};
use crate::locator::{Area, Find, Locator, pattern};
use crate::steps::set_timeout;

/// The least that a terminal needs.
const LEAST_WIDTH: f64 = 630.0;
const LEAST_HEIGHT: f64 = 200.0;
/// The least width of the panel with one terminal, or with one in front: the narrowest rail, the terminal and a border on each side.
const PANEL_FOR_ONE: f64 = 200.0 + LEAST_WIDTH + 2.0;
/// With two side by side.
const PANEL_FOR_TWO: f64 = 200.0 + 2.0 * LEAST_WIDTH + 2.0;
/// Its least height: the header, the terminals and the border.
const PANEL_OF_ONE_ROW: f64 = 40.0 + LEAST_HEIGHT + 2.0;
const PANEL_OF_TWO_ROWS: f64 = 40.0 + 2.0 * LEAST_HEIGHT + 2.0;

/// What `record_layout_change` looks at.
const SCOPE: &str = r#"[data-testid="command-terminal-panel-area"]"#;
const SEAM: &str = r#"[data-testid^="tile-splitter-"]"#;
/// The order that three terminals open in, and the one after the first and the third have changed places.
const OPENED: [&str; 3] = ["slot-1", "slot-2", "slot-3"];
const SWAPPED: [&str; 3] = ["slot-3", "slot-2", "slot-1"];

/// What lies between the terminals and the sides of their room.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fit {
    left_gap: f64,
    right_gap: f64,
}

/// What was seen in the middle of a drag.
#[derive(Debug)]
struct Seen {
    resizes: usize,
    holds: usize,
    is_gate_open: bool,
    fit: Option<Fit>,
}

// One terminal in front of the others.
impl Panel {
    /// Two terminals with their agents on screen, and their sessions. Seven claims.
    #[track_caller]
    fn with_two_ready() -> (Self, [String; 2]) {
        let panel = Self::with(2);
        let sessions = panel.make_ready(["slot-1", "slot-2"]);
        // The first one got another size as the second one came.
        panel.expect_no_hold();
        (panel, sessions)
    }

    /// One claim.
    #[track_caller]
    fn expect_expanded(&self, slot: &str) {
        expect(&self.frame_in(slot)).to_have_attribute("data-expanded", "true");
    }

    /// The row of a terminal in the list of those that run.
    fn running_row(&self, slot: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="command-terminal-running-row"][data-command-slot="{slot}"]"#
        ))
    }

    /// The slots of that list, from top to bottom.
    #[track_caller]
    fn running_slots(&self) -> Vec<String> {
        let rows = self.page.get_by_test_id("command-terminal-running-row");
        let slots = rows.evaluate_all("(rows) => rows.map((row) => row.dataset.commandSlot)");
        serde_json::from_value(slots).expect("each row has a slot")
    }

    /// The terminal that the list marks as the one in front.
    #[track_caller]
    fn front_slot(&self) -> Option<String> {
        self.page
            .locator(r#"[data-testid="command-terminal-running-row"][data-front="true"]"#)
            .get_attribute("data-command-slot")
    }

    /// The frames that lie behind another one.
    fn frames_behind(&self) -> Locator {
        self.page
            .locator(r#"[data-testid^="window-frame-"][aria-hidden="true"]"#)
    }

    fn maximize_button(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-panel-maximize")
    }
}

// The size of the panel and of its tiles.
impl Panel {
    /// Pulls an edge of the panel to a place far past the one where it stops. That is from the left side of the window, and for the lower
    /// edge from its top.
    #[track_caller]
    fn pull_edge(&self, side: &str, to: f64) {
        let (x, y) = self.edge(side);
        let way = if side == "s" {
            (0.0, to - y)
        } else {
            (to - x, 0.0)
        };
        self.drag((x, y), way, 8);
    }

    /// The panel comes to be at most this wide. One claim.
    #[track_caller]
    fn expect_shrunk_to(&self, width: f64) {
        poll(|| self.panel_area().width)
            .timeout(STEP)
            .until(|seen| *seen <= width + TOLERANCE);
    }

    /// The panel comes to be at least this wide. One claim.
    #[track_caller]
    fn expect_grown_to(&self, width: f64) {
        poll(|| self.panel_area().width)
            .timeout(STEP)
            .until(|seen| *seen >= width - TOLERANCE);
    }

    #[track_caller]
    fn tile_width(&self, slot: &str) -> f64 {
        let area = self.frame_in(slot).try_bounding_box();
        area.map_or(0.0, |area| area.width)
    }

    #[track_caller]
    fn tile_height(&self, slot: &str) -> f64 {
        let area = self.frame_in(slot).try_bounding_box();
        area.map_or(0.0, |area| area.height)
    }

    /// None is in front, and each has the room it needs. The tiles follow the panel a frame later. One claim, and two for each slot.
    #[track_caller]
    fn expect_all_have_room(&self, slots: &[&str]) {
        expect(&self.expanded()).to_have_count(0);
        for slot in slots {
            poll(|| self.tile_width(slot))
                .timeout(STEP)
                .until(|width| *width >= LEAST_WIDTH - TOLERANCE);
            poll(|| self.tile_height(slot))
                .timeout(STEP)
                .until(|height| *height >= LEAST_HEIGHT - TOLERANCE);
        }
    }

    /// The first two terminals come to be equally wide. One claim.
    #[track_caller]
    fn expect_even(&self) {
        poll(|| (self.tile_width("slot-1") - self.tile_width("slot-2")).abs())
            .timeout(STEP)
            .until(|apart| *apart <= 2.0);
    }

    #[track_caller]
    fn fit(&self) -> Option<Fit> {
        self.page.read(
            r#"() => {
              const room = document.querySelector('[data-testid="command-terminal-area"]')?.getBoundingClientRect();
              const frames = [...document.querySelectorAll('[data-testid="command-terminal-panel"] [data-testid^="window-frame-"]')]
                .map((frame) => frame.getBoundingClientRect())
                .filter((box) => box.width > 0)
                .sort((one, other) => one.left - other.left);
              if (!room || frames.length === 0) return null;
              return {
                leftGap: Math.round(frames[0].left - room.left),
                rightGap: Math.round(room.right - frames.at(-1).right),
              };
            }"#,
            (),
        )
    }

    /// The terminals come to fill their room from side to side. One claim.
    #[track_caller]
    fn expect_filled(&self) {
        poll(|| self.fit()).timeout(STEP).until(|fit| {
            fit.as_ref()
                .is_some_and(|fit| is_near(fit.left_gap, 0.0) && is_near(fit.right_gap, 0.0))
        });
    }

    /// The width of each frame in whole pixels.
    #[track_caller]
    fn frame_widths(&self) -> Vec<f64> {
        self.page.read(
            r#"() => [...document.querySelectorAll('[data-testid="command-terminal-panel"] [data-testid^="window-frame-"]')]
              .map((frame) => Math.round(frame.getBoundingClientRect().width))"#,
            (),
        )
    }
}

// The seam between two terminals.
impl Panel {
    fn seam(&self) -> Locator {
        self.page.locator(SEAM)
    }

    #[track_caller]
    fn seam_x(&self) -> f64 {
        self.seam().try_bounding_box().map_or(0.0, |area| area.x)
    }

    /// Drags the seam to the right, or to the left when it is less than 0.
    #[track_caller]
    fn drag_seam(&self, right: f64) {
        self.drag(self.seam().bounding_box().middle(), (right, 0.0), 8);
    }

    /// The part of the room that each terminal has, by what the page keeps. There is none with fewer than two.
    #[track_caller]
    fn shares(&self) -> Vec<f64> {
        self.tiles().map(|tiles| tiles.sizes).unwrap_or_default()
    }

    /// The first terminal comes to have half of the room. One claim.
    #[track_caller]
    fn expect_first_has_half(&self) {
        poll(|| self.shares()).timeout(STEP).until(|shares| {
            shares
                .first()
                .is_some_and(|first| (first - 0.5).abs() < 0.0005)
        });
    }
}

pub fn expand_and_restore() {
    let panel = Panel::with(1);
    let buttons = panel.page.get_by_test_id("command-bar-expand");
    expect(&buttons).to_have_count(0);
    panel.add_terminal(2);
    expect(&buttons).to_have_count(2);

    let toggle = panel.expand_button("slot-1");
    toggle.click();
    panel.expect_expanded("slot-1");
    expect(&toggle).to_have_accessible_name("Restore the grid");
    let room = panel.page.get_by_test_id("command-terminal-area");
    expect_near(
        panel.tile_width("slot-1"),
        room.bounding_box().width,
        "width of the one in front",
    );
    // The other one goes on behind it, where neither the mouse nor a key gets to it.
    let behind = panel.frame_in("slot-2");
    expect(&behind).to_have_attribute("aria-hidden", "true");
    expect(&behind).to_have_attribute("inert", "");
    expect(&panel.seam()).to_have_count(0);
    assert_eq!(panel.running_slots(), ["slot-1", "slot-2"]);
    assert_eq!(panel.front_slot().as_deref(), Some("slot-1"));

    toggle.click();
    expect(&panel.frames_behind()).to_have_count(0);
    assert_eq!(panel.running_slots(), ["slot-1", "slot-2"]);
    expect(&panel.seam()).to_have_count(1);
}

pub fn edge_stops_for_two() {
    // In this window the panel opens a little too narrow for two, so it has grown.
    let panel = Panel::sized(WINDOW, 2);
    expect(&panel.seam()).to_have_count(1);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);

    // The seam lies far to one side first. By its share alone, one terminal would get less than it needs.
    panel.drag_seam(600.0);
    panel.pull_edge("e", 10.0);
    panel.expect_shrunk_to(PANEL_FOR_TWO);
    assert!(panel.panel_area().width >= PANEL_FOR_TWO - TOLERANCE);
    expect(&panel.page.get_by_test_id("command-terminal-rail"))
        .to_have_js_property("offsetWidth", 200);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    assert_eq!(panel.running_slots(), ["slot-1", "slot-2"]);
}

pub fn shrunk_while_expanded() {
    let panel = Panel::sized(WINDOW, 2);
    let toggle = panel.expand_button("slot-1");
    toggle.click();
    panel.expect_expanded("slot-1");
    let left = panel.panel_area().x;
    panel.pull_edge("e", 10.0);
    panel.expect_shrunk_to(PANEL_FOR_ONE);

    // There is no room for two now. The button still works, and the panel makes the room.
    expect(&toggle).to_be_enabled();
    toggle.click();
    panel.expect_grown_to(PANEL_FOR_TWO);
    expect_near(panel.panel_area().x, left, "left side");
    panel.expect_all_have_room(&["slot-1", "slot-2"]);

    let grown = panel.panel_area().width;
    toggle.click();
    panel.expect_expanded("slot-1");
    expect_near(panel.panel_area().width, grown, "width that it keeps");
}

pub fn add_grows_the_panel() {
    let panel = Panel::sized(WINDOW, 1);
    panel.pull_edge("e", 10.0);
    panel.pull_edge("s", 10.0);
    panel.expect_shrunk_to(PANEL_FOR_ONE);
    poll(|| panel.panel_area().height)
        .timeout(STEP)
        .until(|height| *height <= PANEL_OF_ONE_ROW + TOLERANCE);

    panel.add_terminal(2);
    panel.expect_grown_to(PANEL_FOR_TWO);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);

    panel.add_terminal(3);
    poll(|| panel.panel_area().height)
        .timeout(STEP)
        .until(|height| *height >= PANEL_OF_TWO_ROWS - TOLERANCE);
    panel.expect_all_have_room(&OPENED);
}

pub fn window_too_small() {
    // It cannot hold two of the least width beside the rail, whatever the panel does.
    let panel = Panel::sized((1000, 700), 2);
    expect(&panel.expanded()).to_have_count(0);
    expect(&panel.frames_behind()).to_have_count(0);
    expect(&panel.seam()).to_have_count(1);
    let room = panel.page.get_by_test_id(PANEL_AREA).bounding_box();
    expect_near(panel.panel_area().width, room.width, "width of the panel");
    for slot in ["slot-1", "slot-2"] {
        let width = panel.tile_width(slot);
        assert!(width > 300.0, "{slot}: {width}");
        assert!(width < LEAST_WIDTH, "{slot}: {width}");
    }
}

pub fn stays_expanded() {
    let panel = Panel::with(2);
    let toggle = panel.expand_button("slot-1");
    toggle.click();
    panel.expect_expanded("slot-1");
    panel.maximize_button().click();
    expect(&panel.panel()).to_have_attribute("data-maximized", "true");
    panel.expect_expanded("slot-1");
    expect(&toggle).to_be_enabled();
}

pub fn running_row() {
    let panel = Panel::with(3);
    panel.expand_button("slot-1").click();
    panel.expect_expanded("slot-1");
    assert_eq!(panel.running_slots(), OPENED);
    assert_eq!(panel.front_slot().as_deref(), Some("slot-1"));

    // The title of a row brings its terminal to the front.
    panel
        .running_row("slot-3")
        .get_by_test_id("command-terminal-running-expand")
        .click();
    panel.expect_expanded("slot-3");
    assert_eq!(panel.front_slot().as_deref(), Some("slot-3"));

    // The mark of a row stops its terminal, which stays behind the other one until it is gone.
    let stop_of = |slot: &str| {
        panel
            .running_row(slot)
            .get_by_test_id("command-terminal-running-stop")
    };
    let stop = stop_of("slot-2");
    expect(&stop).to_have_accessible_description(
        "Ends the terminal, and Earlier keeps its conversation if it was used",
    );
    stop.click();
    panel.expect_windows(2);
    panel.expect_expanded("slot-3");
    poll(|| panel.running_slots())
        .timeout(STEP)
        .to_be(["slot-1", "slot-3"]);

    // The last one that is left has nothing to be in front of.
    stop_of("slot-1").click();
    panel.expect_windows(1);
    expect(&panel.expanded()).to_have_count(0);
    poll(|| panel.running_slots())
        .timeout(STEP)
        .to_be(["slot-3"]);
    expect(&panel.page.get_by_test_id("command-bar-expand")).to_have_count(0);
}

pub fn seam_pressed_only() {
    let (panel, _) = Panel::with_two_ready();
    let width = panel.tile_width("slot-1");
    let before = panel.shares();
    assert_eq!(before.len(), 2);
    panel.press_at(panel.seam().bounding_box().middle());
    // This shows that the press was on the seam.
    panel.expect_gate(true);
    panel.page.mouse_up();
    panel.expect_gate(false);

    // Long enough for a new share to be drawn, if the press had set one.
    settle_frames(&panel.page, 10);
    let after = panel.shares();
    assert_eq!(after.len(), 2);
    for (seen, wanted) in after.iter().zip(&before) {
        assert!(
            (seen - wanted).abs() <= 0.001,
            "{after:?} and not {before:?}"
        );
    }
    assert!((panel.tile_width("slot-1") - width).abs() <= 2.0);
}

pub fn seam_double_click() {
    let (panel, _) = Panel::with_two_ready();
    panel.drag(panel.seam().bounding_box().middle(), (160.0, 0.0), 6);
    poll(|| panel.shares())
        .timeout(STEP)
        .until(|shares| shares.first().is_some_and(|first| *first > 0.5 + 0.001));
    panel.seam().dblclick();
    panel.expect_first_has_half();
    panel.expect_even();
}

pub fn grown_after_a_double_click() {
    set_timeout(WITH_DRAGS);
    let (panel, _) = Panel::with_two_ready();
    panel.drag_seam(160.0);
    panel.seam().dblclick();
    panel.expect_first_has_half();

    // As far to the left as the window lets it.
    let width = panel.panel_area().width;
    panel.pull_edge("w", 5.0);
    panel.expect_wider_than(width + 100.0);
    panel.expect_filled();

    // The seam goes along with the mouse, and does not stop after a few pixels.
    let before = panel.seam().bounding_box().x;
    panel.drag_seam(250.0);
    poll(|| panel.seam_x() - before)
        .timeout(STEP)
        .until(|way| *way >= 240.0);
    panel.expect_filled();
}

pub fn grown_from_the_minimum() {
    set_timeout(WITH_DRAGS);
    let (panel, _) = Panel::with_two_ready();
    // As far to the left as it goes, where the first terminal has the least width.
    panel.drag_seam(-900.0);
    poll(|| panel.shares())
        .timeout(STEP)
        .until(|shares| shares.first().is_some_and(|first| *first < 0.45));
    poll(|| panel.tile_width("slot-1"))
        .timeout(STEP)
        .until(|width| *width <= LEAST_WIDTH + TOLERANCE);

    // In the smallest panel both have the least width, so they are even.
    panel.pull_edge("e", 10.0);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    panel.expect_even();

    // They grow as they looked, and not by the share that the seam had before.
    panel.pull_edge("e", 2_500.0);
    panel.expect_wider_than(2_000.0);
    panel.expect_even();
    panel.expect_filled();
}

pub fn seam_without_room() {
    let (panel, _) = Panel::with_two_ready();
    let seam = panel.seam();
    let cursor_and_line = || {
        seam.evaluate(
            "(seam) => [getComputedStyle(seam).cursor, getComputedStyle(seam.firstElementChild).backgroundColor]",
        )
    };
    expect(&seam).to_have_attribute("data-movable", "true");
    assert_eq!(cursor_and_line()[0], "col-resize");

    panel.pull_edge("e", 10.0);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    expect(&seam).to_have_attribute("data-movable", "false");
    // The mouse is over it, and it shows nothing.
    let (x, y) = seam.bounding_box().middle();
    panel.page.mouse_move(x, y);
    let hovered = cursor_and_line();
    assert_ne!(hovered[0], "col-resize");
    assert_eq!(hovered[1], "rgba(0, 0, 0, 0)");
    panel.page.mouse_down();
    assert!(!is_manager_resize_gate_open(&panel.page));
    panel.page.mouse_up();

    panel.pull_edge("e", 2_500.0);
    expect(&seam)
        .timeout(STEP)
        .to_have_attribute("data-movable", "true");
    assert_eq!(cursor_and_line()[0], "col-resize");
}

pub fn maximized_from_the_minimum() {
    let (panel, _) = Panel::with_two_ready();
    panel.drag_seam(-900.0);
    poll(|| panel.tile_width("slot-1"))
        .timeout(STEP)
        .until(|width| *width <= LEAST_WIDTH + TOLERANCE);
    panel.pull_edge("e", 10.0);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);

    panel.maximize_button().click();
    panel.expect_wider_than(2_000.0);
    panel.expect_even();
}

pub fn seam_range_after_growing() {
    set_timeout(WITH_DRAGS);
    let (panel, _) = Panel::with_two_ready();
    panel.pull_edge("e", 10.0);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    // The seam has no room here, so this changes nothing.
    panel.seam().dblclick();

    panel.pull_edge("e", 2_500.0);
    panel.expect_wider_than(2_000.0);
    panel.expect_filled();
    let before = panel.seam().bounding_box().x;
    panel.drag_seam(250.0);
    poll(|| panel.seam_x() - before)
        .timeout(STEP)
        .until(|way| *way >= 240.0);
    panel.drag_seam(-500.0);
    poll(|| before - panel.seam_x())
        .timeout(STEP)
        .until(|way| *way >= 240.0);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    panel.expect_filled();
}

pub fn shrinking_with_an_uneven_seam() {
    set_timeout(WITH_DRAGS);
    let (panel, sessions) = Panel::with_two_ready();
    let page = &panel.page;
    // What opening them brought is forgotten, so the next sizes are those of the seam.
    panel.settle_resizes();
    panel.drag_seam(-200.0);
    panel.make_still(&sessions);
    // They come after the terminals have held their frames, on a busy computer two seconds later. That none has come for a moment does not
    // mean that none will, and a late one would count as one of the drag below.
    for session in &sessions {
        poll(|| panel.resizes_of(session).len())
            .timeout(10_000)
            .until(|count| *count > 0);
    }
    expect_no_frame_hold(page, 10_000);
    // The same size is sent once more a while after the hold.
    panel.settle_resizes_after(&[1_000]);
    panel.watch_holds();

    let before = panel.frame_widths();
    // Each frame of the drag counts. A terminal that jumps back inside of one step could not be seen later.
    page.evaluate(
        r#"() => {
          window.__dragFrames = [];
          window.__recording = true;
          const record = () => {
            if (!window.__recording) return;
            const frames = document.querySelectorAll('[data-testid="command-terminal-panel"] [data-testid^="window-frame-"]');
            window.__dragFrames.push([...frames].map((frame) => Math.round(frame.getBoundingClientRect().width)));
            requestAnimationFrame(record);
          };
          requestAnimationFrame(record);
        }"#,
    );
    let (x, y) = panel.edge("e");
    panel.press_at((x, y));
    let mut steps = Vec::new();
    for step in 1..=14 {
        page.mouse_move_in(x - f64::from(step) * 60.0, y, 4);
        settle_frames(page, 3);
        steps.push(Seen {
            resizes: panel.resize_count(),
            holds: panel.holds().len(),
            is_gate_open: is_manager_resize_gate_open(page),
            fit: panel.fit(),
        });
    }
    page.mouse_up();
    let frames: Vec<Vec<f64>> = page.read(
        "() => { window.__recording = false; return window.__dragFrames; }",
        (),
    );
    // No terminal grows or comes while the panel shrinks. One claim, because how many frames are painted depends on the computer.
    let has_grown = |pair: &&[Vec<f64>]| {
        let mut widths = pair[1].iter().zip(&pair[0]);
        pair[1].len() > pair[0].len() || widths.any(|(width, before)| *width > before + 1.0)
    };
    let grown: Vec<&[Vec<f64>]> = frames.windows(2).filter(has_grown).collect();
    assert!(grown.is_empty(), "widths before and after: {grown:?}");
    // Until the release no terminal got a size or held its frame, and they filled the panel.
    for (place, seen) in steps.iter().enumerate() {
        assert_eq!(
            (seen.resizes, seen.holds, seen.is_gate_open),
            (0, 0, true),
            "step {}",
            place + 1
        );
        let gaps = seen.fit.as_ref();
        let (left, right) = gaps.map_or((99.0, 99.0), |fit| (fit.left_gap, fit.right_gap));
        expect_near(left, 0.0, &format!("gap on the left in step {}", place + 1));
        expect_near(
            right,
            0.0,
            &format!("gap on the right in step {}", place + 1),
        );
    }

    // Then each one that is narrower now got one size, and one that is not got none.
    panel.expect_no_hold();
    settle_frames(page, 10);
    let after = panel.frame_widths();
    for (place, session) in sessions.iter().enumerate() {
        let is_resized = (after[place] - before[place]).abs() > 8.0;
        assert_eq!(
            panel.resizes_of(session).len(),
            usize::from(is_resized),
            "terminal {}, from {before:?} to {after:?}",
            place + 1
        );
    }
    let mut pairs = after.iter().zip(&before);
    assert!(pairs.any(|(after, before)| *after < before - 8.0));
    assert!(panel.holds().len() <= 1);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    panel.expect_filled();
}

pub fn growing_back() {
    set_timeout(WITH_DRAGS);
    let (panel, sessions) = Panel::with_two_ready();
    let page = &panel.page;
    panel.settle_resizes();
    let before = panel.frame_widths();
    panel.pull_edge("e", 10.0);
    panel.expect_all_have_room(&["slot-1", "slot-2"]);
    panel.make_still(&sessions);
    panel.expect_no_hold();
    settle_frames(page, 10);
    // Each one that is narrower now gets one size. A late one would count as one of the drag below, so this waits for it.
    let after = panel.frame_widths();
    for (place, session) in sessions.iter().enumerate() {
        if (after[place] - before[place]).abs() > 8.0 {
            poll(|| panel.resizes_of(session).len())
                .timeout(8_000)
                .until(|count| *count >= 1);
        }
    }
    panel.settle_resizes();
    panel.expect_no_hold();

    let (x, y) = panel.edge("e");
    panel.press_at((x, y));
    for step in 1..=8 {
        page.mouse_move(x + f64::from(step) * 60.0, y);
        settle_frames(page, 3);
        let gap = panel.fit().map_or(99.0, |fit| fit.right_gap);
        expect_near(gap, 0.0, &format!("gap on the right in step {step}"));
        assert_eq!(panel.resize_count(), 0, "step {step}");
    }
    page.mouse_up();
    for session in &sessions {
        poll(|| panel.resizes_of(session).len())
            .timeout(STEP)
            .to_be(1);
    }
    panel.expect_filled();
}

pub fn seam_drag_without_its_release() {
    let (panel, _) = Panel::with_two_ready();
    let before = panel.tile_width("slot-1");
    panel.drag_without_release(SEAM, true);
    // The mouse moves on with no button down, and the seam stays where it is.
    panel.page.mouse_move(20.0, 20.0);
    poll(|| panel.tile_width("slot-1")).until(|width| *width < before - 60.0);
    let dragged = panel.tile_width("slot-1");

    // The lost drag is over, so the seam takes the next one.
    panel.expect_no_hold();
    panel.drag(panel.seam().bounding_box().middle(), (120.0, 0.0), 4);
    poll(|| panel.tile_width("slot-1")).until(|width| *width > dragged + 100.0);
}

pub fn expanding_the_other() {
    set_timeout(WITH_DRAGS);
    let (panel, _) = Panel::with_two_ready();
    panel.expand_button("slot-1").click();
    panel.expect_expanded("slot-1");
    // The one behind it is as large already.
    let front = panel.tile_width("slot-1");
    expect_near(panel.tile_width("slot-2"), front, "width of the one behind");
    panel.expect_no_hold();
    panel.settle_resizes();
    panel.watch_holds();

    panel
        .running_row("slot-2")
        .get_by_test_id("command-terminal-running-expand")
        .click();
    panel.expect_expanded("slot-2");
    settle_frames(&panel.page, 20);
    assert_eq!(panel.resize_count(), 0);
    let holds = panel.holds();
    assert!(holds.is_empty(), "{holds:?}");
}

pub fn output_waits_with_its_frame() {
    let (panel, [first, _]) = Panel::with_two_ready();
    let since = page_now();
    panel.watch_holds();
    // As soon as a terminal holds its frame, its agent begins to draw: something each 10 ms, from 100 to 400 ms after that. A terminal
    // shows its new frame once nothing has come for 40 ms.
    panel.page.evaluate_with(
        r"([session, hold]) => {
          const fire = (text) => window.__mockFireSessionData(session, text);
          const observer = new MutationObserver(() => {
            if (!document.querySelector(`[${hold}]`)) return;
            observer.disconnect();
            for (let at = 100; at < 400; at += 10) setTimeout(() => fire('x'), at);
            setTimeout(() => fire('last held output\r\n'), 400);
          });
          observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: [hold] });
        }",
        [first.as_str(), HOLD],
    );
    panel.expand_button("slot-1").click();
    // The layout does not wait for it.
    panel.expect_expanded("slot-1");
    poll(|| panel.holds().first().and_then(|hold| hold.drawn))
        .timeout(STEP)
        .until(Option::is_some);
    let Hold { held, drawn } = panel.holds()[0].clone();
    let took = drawn.expect("it was drawn just now") - held;
    // Without the output it would take about 200 ms.
    assert!(took >= 300.0, "{took}");
    assert!(took <= 1_500.0, "{took}");
    // What came in between is drawn too.
    poll(|| {
        panel.page.evaluate_with(
            "(session) => {
              const [grid] = window.__kangenticTerminalGridRows(session);
              return grid?.viewportRows.some((row) => row.includes('last held output')) ?? false;
            }",
            &first,
        )
    })
    .timeout(STEP)
    .to_be(true);

    panel.expand_button("slot-1").click();
    poll(|| panel.holds().len()).timeout(STEP).to_be(2);
    expect(&panel.expanded()).to_have_count(0);
    panel.expect_no_hold();
    expect_no_frame_hold_recovery(&panel.page, since);
}

pub fn click_right_after_expand() {
    let (panel, _) = Panel::with_two_ready();
    panel.expand_button("slot-1").click();
    let stop = panel
        .running_row("slot-2")
        .get_by_test_id("command-terminal-running-stop");
    expect(&stop).to_be_visible();
    // The mouse alone, which waits for nothing. The terminal in front still holds its last frame, and that must not catch the click.
    let (x, y) = stop.bounding_box().middle();
    panel.page.mouse_click(x, y);
    panel.expect_windows(1);
}

pub fn expand_shows_at_once() {
    set_timeout(WITH_DRAGS);
    let (panel, sessions) = Panel::with_two_ready();
    let toggle = panel.expand_button("slot-1");
    panel.make_still(&sessions);
    settle_frames(&panel.page, 10);
    panel.settle_resizes();
    let since = page_now();

    record_layout_change(&panel.page, SCOPE, || toggle.click()).expect_hold_then_draw(2);
    panel.expect_expanded("slot-1");
    assert_eq!(panel.resizes_of(&sessions[0]).len(), 1);

    panel.settle_resizes();
    record_layout_change(&panel.page, SCOPE, || toggle.click()).expect_hold_then_draw(2);
    expect(&panel.expanded()).to_have_count(0);
    assert_eq!(panel.resizes_of(&sessions[0]).len(), 1);
    expect_no_frame_hold_recovery(&panel.page, since);
}

pub fn maximize_shows_at_once() {
    set_timeout(WITH_DRAGS);
    let (panel, sessions) = Panel::with_two_ready();
    panel.make_still(&sessions);
    settle_frames(&panel.page, 10);
    panel.settle_resizes();
    let since = page_now();

    let maximize = || panel.maximize_button().click();
    record_layout_change(&panel.page, SCOPE, maximize).expect_hold_then_draw(2);
    for session in &sessions {
        assert_eq!(panel.resizes_of(session).len(), 1);
    }
    expect_no_frame_hold_recovery(&panel.page, since);
    expect(&panel.panel()).to_have_attribute("data-maximized", "true");
}

// A terminal that is dragged by its header, and the picture of it under the mouse.
impl Panel {
    /// One tall terminal on the left, and two on the right, one above the other. Seven claims.
    #[track_caller]
    fn with_three() -> Self {
        let panel = Self::with(3);
        poll(|| panel.tiles().map_or(0, |tiles| tiles.slots.len()))
            .timeout(STEP)
            .to_be(2);
        // Each one that came gave the others another size.
        panel.expect_no_hold();
        panel
    }

    /// The slots as one reads them: from the left, and in each column from the top.
    #[track_caller]
    fn order(&self) -> Vec<String> {
        self.page.read(
            "() => {
              const { windows, tileTree } = window.__zustandStores.commandWindow.getState();
              const slotsOf = (tile) => {
                if (!tile) return [];
                if (tile.kind === 'leaf' && tile.windowId) return [windows[tile.windowId]?.anchor ?? '?'];
                return (tile.children ?? []).flatMap(slotsOf);
              };
              return slotsOf(tileTree);
            }",
            (),
        )
    }

    /// One claim.
    #[track_caller]
    fn expect_order(&self, slots: [&str; 3]) {
        poll(|| self.order()).timeout(STEP).to_be(slots);
    }

    /// The core has a picture of the terminal. Any will do.
    #[track_caller]
    fn have_picture(&self) {
        self.page.evaluate(
            "() => {
              const canvas = document.createElement('canvas');
              canvas.width = 4;
              canvas.height = 4;
              window.__mockCaptureRegion = canvas.toDataURL('image/jpeg');
            }",
        );
    }

    /// Takes a terminal by the name in its header and moves it to the middle of a tile. The button stays down.
    #[track_caller]
    fn carry(&self, slot: &str, onto: Area) {
        let name = self.window_in(slot).get_by_test_id("command-bar-label");
        self.press_at(name.bounding_box().middle());
        let (x, y) = onto.middle();
        self.page.mouse_move_in(x, y, 8);
    }

    /// What follows the mouse.
    fn float(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-swap-float")
    }

    /// The picture of the terminal in it.
    fn picture(&self) -> Locator {
        self.float().get_by_test_id("command-terminal-swap-picture")
    }

    /// The mark on the tile where the terminal would land.
    fn landing(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-swap-landing")
    }
}

/// As high and as far down as that. Two claims.
#[track_caller]
fn expect_in_tile(seen: &Locator, tile: Area, what: &str) {
    let area = seen.try_bounding_box();
    let (top, height) = area.map_or((0.0, 0.0), |area| (area.y, area.height));
    expect_near(top, tile.y, &format!("top of {what}"));
    expect_near(height, tile.height, &format!("height of {what}"));
}

pub fn swap() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::with_three();
    let page = &panel.page;
    let [first, _, third] = panel.make_ready(OPENED);
    panel.settle_resizes();
    assert_eq!(panel.order(), OPENED);
    panel.have_picture();
    panel.watch_holds();
    let tall = panel.frame_in("slot-1").bounding_box();
    let small = panel.frame_in("slot-3").bounding_box();
    panel.carry("slot-3", tall);

    // The picture is as large as the smallest tile, which is its own, and stands upright.
    let float = panel.float();
    expect(&panel.picture()).to_be_visible();
    expect(&float).to_have_css("transform", pattern(r"^matrix\(1, 0, 0, 1, ", ""));
    let area = float.bounding_box();
    expect_near(area.width, small.width, "width of the picture");
    expect_near(area.height, small.height, "height of the picture");
    // There is no second copy of the terminal beside it.
    let parts = page.locator(r#"[data-testid^="command-terminal-swap-"]"#);
    poll(|| parts.evaluate_all("(all) => all.map((one) => one.dataset.testid).sort()"))
        .timeout(STEP)
        .to_be(json!([
            "command-terminal-swap-float",
            "command-terminal-swap-landing",
            "command-terminal-swap-picture",
        ]));

    // The tall tile is marked. The mark has the ground of a terminal, so that nobody sees the one below it draw itself anew.
    let landing = panel.landing();
    expect(&landing).to_be_visible();
    expect_in_tile(&landing, tall, "the mark");
    expect(&landing).to_have_css("pointer-events", "none");
    let grounds: Value = page.evaluate(
        r#"() => {
          const mark = document.querySelector('[data-testid="command-terminal-swap-landing"]');
          const pane = document.querySelector('[data-command-slot="slot-2"] [data-testid="command-bar-terminal-pane"]');
          return [mark, pane?.parentElement].map((one) => (one ? getComputedStyle(one).backgroundColor : ''));
        }"#,
    );
    assert_eq!(grounds[0], grounds[1]);
    let ground = grounds[0].as_str().unwrap_or_default();
    assert!(
        ground.starts_with("rgb("),
        "{ground} lets something through"
    );

    // The real terminals show already how it will be: each is in the tile of the other, with the size for it.
    let dragged = panel.frame_in("slot-3");
    expect_in_tile(&dragged, tall, "the terminal that is dragged");
    expect(&dragged).to_have_css("opacity", "1");
    expect_in_tile(
        &panel.frame_in("slot-1"),
        small,
        "the terminal that makes room",
    );
    poll(|| {
        let rows = [&third, &first].map(|session| panel.resizes_of(session).last().copied());
        matches!(rows, [Some(dragged), Some(other)] if dragged > other)
    })
    .timeout(STEP)
    .to_be(true);
    panel.expect_no_hold();
    assert!(!panel.holds().is_empty());
    assert_eq!(panel.resizes_of(&third).len(), 1);
    assert_eq!(panel.resizes_of(&first).len(), 1);
    // Until the release it is only shown.
    assert_eq!(panel.order(), OPENED);

    panel.settle_resizes();
    page.mouse_up();
    // The picture is gone at once, because the terminals are where they belong.
    assert_eq!(float.count(), 0);
    panel.expect_order(SWAPPED);
    expect(&landing).to_have_count(0);
    expect_near(
        panel.tile_height("slot-3"),
        tall.height,
        "height after the release",
    );
    expect(&dragged).to_have_css("pointer-events", "auto");
    settle_frames(page, 20);
    assert_eq!(panel.resize_count(), 0);
}

pub fn tall_terminal_floats() {
    let panel = Panel::with_three();
    let tall = panel.frame_in("slot-1").bounding_box();
    let small = panel.frame_in("slot-3").bounding_box();
    panel.have_picture();
    panel.carry("slot-1", small);

    let picture = panel.picture();
    expect(&picture).to_be_visible();
    let float = panel.float().bounding_box();
    let picture = picture.bounding_box();
    expect_near(float.height, small.height, "height of what is shown");
    expect_near(float.width, small.width, "width of what is shown");
    // The picture is not made smaller. What is too much is cut off below.
    expect_near(picture.height, tall.height, "height of the picture");
    expect_near(picture.y, float.y, "top of the picture");
    // The mouse is still on it.
    let (x, y) = small.middle();
    assert!(x > float.x);
    assert!(x < float.right());
    assert!(y > float.y);
    assert!(y < float.bottom());

    panel.page.mouse_up();
    expect(&panel.float()).to_have_count(0);
    panel.expect_order(SWAPPED);
}

pub fn float_without_a_picture() {
    let panel = Panel::with_three();
    let tall = panel.frame_in("slot-1").bounding_box();
    panel.carry("slot-3", tall);
    expect(&panel.float()).to_contain_text("Command Terminal 3");
    expect(&panel.picture()).to_have_count(0);
    // The core has answered that it has none, so the terminals still show how it will be.
    poll(|| panel.tile_height("slot-3"))
        .timeout(STEP)
        .until(|height| is_near(*height, tall.height));
    panel.page.mouse_up();
    panel.expect_order(SWAPPED);
}

pub fn order_after_a_swap() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::with_three();
    panel.carry("slot-3", panel.frame_in("slot-1").bounding_box());
    expect(&panel.float()).to_be_visible();
    panel.page.mouse_up();
    panel.expect_order(SWAPPED);

    // The new one takes the slot that is free, and still comes last.
    panel.stop("slot-2");
    panel.page.get_by_test_id("command-terminal-new").click();
    poll(|| panel.order()).to_be(["slot-3", "slot-1", "slot-2"]);
}

pub fn escape_while_swapping() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::with_three();
    let [_, _, third] = panel.make_ready(OPENED);
    panel.settle_resizes();
    let tall = panel.frame_in("slot-1").bounding_box();
    panel.carry("slot-3", tall);
    expect(&panel.float()).to_be_visible();
    poll(|| panel.resizes_of(&third).len())
        .timeout(STEP)
        .until(|count| *count > 0);
    let rows = panel.resizes_of(&third).last().copied().unwrap_or(0);
    panel.settle_resizes();

    let landing = panel.landing();
    expect(&landing).to_be_visible();
    panel.page.press("Escape");
    expect(&landing).to_have_count(0);
    // Back in its own tile, the terminal is lower again.
    poll(|| panel.resizes_of(&third).last().copied().unwrap_or(rows))
        .timeout(STEP)
        .until(|now| *now < rows);
    expect(&panel.float()).to_have_count(0);
    panel.page.mouse_up();
    assert_eq!(panel.order(), OPENED);
    expect_near(
        panel.tile_height("slot-1"),
        tall.height,
        "height of the tall one",
    );
    expect(&panel.frame_in("slot-3")).to_have_css("pointer-events", "auto");
    // The key was for the drag, and not for the panel, which closes on it too.
    panel.expect_windows(3);
}

pub fn no_swap_in_the_menu() {
    let panel = Panel::with_three();
    panel
        .window_in("slot-3")
        .locator(r#"[aria-label="Actions"]"#)
        .click();
    expect(&panel.page.get_by_test_id("command-bar-kebab-stop")).to_be_visible();
    expect(&panel.page.get_by_text(pattern("^Swap with", ""))).to_have_count(0);
}
