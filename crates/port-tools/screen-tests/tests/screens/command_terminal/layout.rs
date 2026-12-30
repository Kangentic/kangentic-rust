//! Where the panel is and how large: as it opens, while somebody moves it or pulls at its edge, and the place that it keeps for each
//! number of terminals. Three and four terminals have one place together, which is saved as `grid`.
//!
//! `tiles` has what the terminals do inside of it.
use std::collections::BTreeMap;
use std::ops::Deref;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::common::{App, MULTI, Setup, WIDE};
use crate::app::{WINDOW, mark_first_output, page_now, settle_frames};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::layout_change::{
    expect_no_frame_hold, is_manager_resize_gate_open, read_terminal_trace,
};
use crate::locator::{Area, Find, Locator, Role, pattern};
use crate::steps::set_timeout;
use crate::terminal::fire_session_data;

pub mod tiles;

/// What one step may take.
const STEP: u64 = 3_000;
/// For a case that drags, or waits until its terminals have settled. On a busy computer that takes longer than a case has.
const WITH_DRAGS: u64 = 45_000;
/// Parts of a pixel are rounded otherwise on other systems.
const TOLERANCE: f64 = 3.0;
/// What the element around a terminal has while the terminal holds its last frame.
const HOLD: &str = "data-terminal-frame-hold";
const PANEL_AREA: &str = "command-terminal-panel-area";

/// The app with its panel open.
struct Panel(App);

impl Deref for Panel {
    type Target = App;

    fn deref(&self) -> &App {
        &self.0
    }
}

/// The place of the panel as it is saved, in parts of the room between the bars at the top and at the bottom.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Place {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    maximized: bool,
}

/// The room for the terminals, and the frame of the one in each slot, all read at the same moment.
#[derive(Debug, Deserialize)]
struct Layout {
    area: Tile,
    panes: BTreeMap<String, Tile>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct Tile {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// A time in which some terminal held its last frame, in milliseconds since the page opened. `drawn` is its end.
#[derive(Clone, Debug, Deserialize)]
struct Hold {
    held: f64,
    drawn: Option<f64>,
}

fn is_near(seen: f64, wanted: f64) -> bool {
    (seen - wanted).abs() <= TOLERANCE
}

/// One claim.
#[track_caller]
fn expect_near(seen: f64, wanted: f64, what: &str) {
    assert!(is_near(seen, wanted), "{what}: {seen} and not {wanted}");
}

/// Four claims.
#[track_caller]
fn expect_same_area(seen: Area, wanted: Area, what: &str) {
    expect_near(seen.x, wanted.x, &format!("left side of {what}"));
    expect_near(seen.y, wanted.y, &format!("top of {what}"));
    expect_near(seen.width, wanted.width, &format!("width of {what}"));
    expect_near(seen.height, wanted.height, &format!("height of {what}"));
}

// How the panel comes to be open.
impl Panel {
    /// With this many terminals. Two claims, and one for each terminal.
    #[track_caller]
    fn with(count: usize) -> Self {
        Self::sized(WIDE, count)
    }

    /// The same in another window.
    #[track_caller]
    fn sized(size: (u32, u32), count: usize) -> Self {
        let setup = Setup {
            size,
            ..Setup::numbered()
        };
        Self::of(setup, count)
    }

    #[track_caller]
    fn of(setup: Setup, count: usize) -> Self {
        let panel = Self(setup.launch());
        panel.open_terminals(count);
        panel
    }

    /// With one terminal that has got its size. How it came to it is forgotten, so what comes after is only what the case did. Four
    /// claims.
    #[track_caller]
    fn settled() -> Self {
        let panel = Self::with(1);
        // It gets one size as it opens, and another when the bar below it is there.
        let mut previous = 0;
        poll(|| {
            let count = panel.resize_count();
            let is_settled = count > 0 && count == previous;
            previous = count;
            is_settled
        })
        .timeout(10_000)
        .pauses(&[500])
        .to_be(true);
        panel.forget_resizes();
        panel
    }

    /// Has the agent of each slot on screen, and gives their sessions. Two claims.
    #[track_caller]
    fn make_ready<const COUNT: usize>(&self, slots: [&str; COUNT]) -> [String; COUNT] {
        let sessions = slots.map(|slot| {
            self.window_in(slot)
                .get_by_test_id("command-bar-terminal-pane")
                .get_attribute("data-session-id")
                .expect("the terminal has a session")
        });
        for session in &sessions {
            mark_first_output(&self.page, session);
        }
        expect(&self.windows().get_by_test_id("launch-overlay")).to_have_count(0);
        expect(&self.windows().locator(".xterm-helper-textarea"))
            .timeout(8_000)
            .to_have_count(COUNT);
        sessions
    }
}

// The hands of a user.
impl Panel {
    #[track_caller]
    fn press_at(&self, (x, y): (f64, f64)) {
        self.page.mouse_move(x, y);
        self.page.mouse_down();
    }

    /// Presses there, moves by so much in so many steps, and lets go.
    #[track_caller]
    fn drag(&self, from: (f64, f64), (right, down): (f64, f64), steps: u32) {
        self.press_at(from);
        self.page
            .mouse_move_in(from.0 + right, from.1 + down, steps);
        self.page.mouse_up();
    }

    /// Moves the panel by its header, and waits until it is there. Gives back where that is. One claim.
    #[track_caller]
    fn move_panel(&self, right: f64, down: f64) -> Area {
        let before = self.panel_area();
        self.drag_panel(right, down);
        poll(|| self.panel_area().x)
            .timeout(STEP)
            .until(|x| is_near(*x, before.x + right));
        self.panel_area()
    }

    /// The middle of an edge of the panel: `e` is the right one, `w` the left one and `s` the lower one.
    #[track_caller]
    fn edge(&self, side: &str) -> (f64, f64) {
        self.page
            .get_by_test_id(&format!("command-terminal-panel-resize-{side}"))
            .bounding_box()
            .middle()
    }

    /// Drags an element 80 pixels to the left, and the page never hears that the button was let go.
    #[track_caller]
    fn drag_without_release(&self, selector: &str, loses_capture: bool) {
        self.page.evaluate_with(
            "([selector, losesCapture]) => {
              const element = document.querySelector(selector);
              const box = element.getBoundingClientRect();
              const x = box.left + box.width / 2;
              const y = box.top + box.height / 2;
              const fire = (type, more) => element.dispatchEvent(new PointerEvent(type, {
                bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: 'mouse', isPrimary: true,
                buttons: 1, clientY: y, ...more,
              }));
              fire('pointerdown', { button: 0, clientX: x });
              fire('pointermove', { button: -1, clientX: x - 80 });
              if (losesCapture && element.hasPointerCapture(1)) element.releasePointerCapture(1);
            }",
            json!([selector, loses_capture]),
        );
    }

    /// Stops the terminal of a slot by the button in its header.
    #[track_caller]
    fn stop(&self, slot: &str) {
        self.window_in(slot)
            .get_by_test_id("command-bar-terminate-button")
            .click();
    }

    /// The button of a terminal that fills the panel with it, and that brings the others back.
    fn expand_button(&self, slot: &str) -> Locator {
        self.window_in(slot).get_by_test_id("command-bar-expand")
    }

    /// The frame that fills the panel, when one does.
    fn expanded(&self) -> Locator {
        self.page
            .locator(r#"[data-testid^="window-frame-"][data-expanded]"#)
    }
}

// What can be seen of the panel, and what is saved of it.
impl Panel {
    #[track_caller]
    fn layout(&self) -> Layout {
        self.page.read(
            r#"() => {
              const placeOf = (element) => {
                const { left, top, width, height } = element.getBoundingClientRect();
                return { left, top, width, height };
              };
              const windows = [...document.querySelectorAll('[data-testid="command-terminal-window"]')];
              return {
                area: placeOf(document.querySelector('[data-testid="command-terminal-area"]')),
                panes: Object.fromEntries(windows.map((one) => (
                  [one.dataset.commandSlot, placeOf(one.closest('[data-testid^="window-frame-"]') ?? one)]
                ))),
              };
            }"#,
            (),
        )
    }

    /// The panel comes to stand there. One claim.
    #[track_caller]
    fn expect_panel_at(&self, wanted: Area) {
        poll(|| self.panel_area()).timeout(STEP).until(|area| {
            is_near(area.x, wanted.x)
                && is_near(area.y, wanted.y)
                && is_near(area.width, wanted.width)
                && is_near(area.height, wanted.height)
        });
    }

    /// The panel comes to be wider than that. One claim.
    #[track_caller]
    fn expect_wider_than(&self, width: f64) {
        poll(|| self.panel_area().width)
            .timeout(STEP)
            .until(|seen| *seen > width);
    }

    /// The panel comes to be narrower than that. One claim.
    #[track_caller]
    fn expect_narrower_than(&self, width: f64) {
        poll(|| self.panel_area().width)
            .timeout(STEP)
            .until(|seen| *seen < width);
    }

    /// The saved places: `one`, `two` and `grid`. One is there only after the panel was put there.
    #[track_caller]
    fn saved_places(&self) -> BTreeMap<String, Place> {
        self.page.read(
            "async () => (await window.electronAPI.config.getGlobal()).commandTerminalPanelByShape ?? {}",
            (),
        )
    }

    #[track_caller]
    fn saved_place(&self, shape: &str) -> Option<Place> {
        self.saved_places().remove(shape)
    }

    #[track_caller]
    fn saved_shapes(&self) -> Vec<String> {
        self.saved_places().into_keys().collect()
    }

    /// The place for one terminal comes to be saved. One claim.
    #[track_caller]
    fn expect_place_for_one_saved(&self) {
        poll(|| self.saved_place("one"))
            .timeout(STEP)
            .until(Option::is_some);
    }

    /// One claim.
    #[track_caller]
    fn expect_saved_shapes(&self, shapes: &[&str]) {
        poll(|| self.saved_shapes()).timeout(STEP).to_be(shapes);
    }

    /// Somebody pulls at an edge, or no longer does. One claim.
    #[track_caller]
    fn expect_gate(&self, is_open: bool) {
        poll(|| is_manager_resize_gate_open(&self.page)).to_be(is_open);
    }
}

// Which sizes the terminals were given. For an agent each one means to draw its whole screen again.
impl Panel {
    /// How many since they were forgotten, for all terminals together.
    #[track_caller]
    fn resize_count(&self) -> usize {
        self.page
            .read("() => window.electronAPI.sessions.__resizeCalls.length", ())
    }

    #[track_caller]
    fn forget_resizes(&self) {
        self.page
            .evaluate("() => { window.electronAPI.sessions.__resizeCalls.length = 0; }");
    }

    /// The rows of each size that the terminal of a session was given, in their order.
    #[track_caller]
    fn resizes_of(&self, session: &str) -> Vec<u32> {
        self.page.read(
            "(id) => window.electronAPI.sessions.__resizeCalls.filter((one) => one.sessionId === id).map((one) => one.rows)",
            session,
        )
    }

    /// Waits until a moment has brought no terminal another size, and forgets those that came. One claim.
    #[track_caller]
    fn settle_resizes(&self) {
        self.settle_resizes_after(&[400]);
    }

    /// The same with a moment of another length, in milliseconds.
    #[track_caller]
    fn settle_resizes_after(&self, moment: &'static [u64; 1]) {
        let mut previous = None;
        poll(|| {
            let count = Some(self.resize_count());
            let is_settled = count == previous;
            previous = count;
            is_settled
        })
        .timeout(8_000 + 2 * moment[0])
        .pauses(moment)
        .to_be(true);
        self.forget_resizes();
    }
}

// The frames that terminals hold until their agent has drawn a new one.
impl Panel {
    /// Notes each hold from now on. One that came and went could not be seen later.
    #[track_caller]
    fn watch_holds(&self) {
        self.page.evaluate_with(
            "([area, hold]) => {
              const holds = [];
              window.__frameHolds = holds;
              const scope = document.querySelector(`[data-testid=\"${area}\"]`);
              new MutationObserver(() => {
                const isHolding = scope.querySelector(`[${hold}]`) !== null;
                const last = holds.at(-1);
                if (isHolding && (!last || last.drawn !== null)) holds.push({ held: performance.now(), drawn: null });
                if (!isHolding && last && last.drawn === null) last.drawn = performance.now();
              }).observe(scope, { subtree: true, attributes: true, attributeFilter: [hold] });
            }",
            [PANEL_AREA, HOLD],
        );
    }

    #[track_caller]
    fn holds(&self) -> Vec<Hold> {
        self.page.read("() => window.__frameHolds", ())
    }

    /// One claim.
    #[track_caller]
    fn expect_no_hold(&self) {
        expect_no_frame_hold(&self.page, STEP);
    }

    /// Fills the terminals with text and lets nothing move by itself: no cursor that blinks and no animation. Then only a change of the
    /// layout can change a pixel.
    #[track_caller]
    fn make_still(&self, sessions: &[String]) {
        let lines: String = (0..16)
            .map(|row| {
                let text = format!("frame text line {row} ");
                format!("{text:.<60}\r\n")
            })
            .collect();
        for session in sessions {
            fire_session_data(&self.page, session, &format!("{lines}\u{1b}[?25l"));
        }
        self.page
            .evaluate("() => { document.documentElement.classList.add('no-motion'); }");
    }
}

pub fn tiles_for_each_count() {
    let panel = Panel::with(1);
    // One fills all of the room.
    poll(|| {
        let Layout { area, panes } = panel.layout();
        let first = panes["slot-1"];
        is_near(first.width, area.width) && is_near(first.height, area.height)
    })
    .timeout(STEP)
    .to_be(true);

    // Two are side by side. They come to their halves a moment after they are there.
    panel.add_terminal(2);
    poll(|| {
        let Layout { area, panes } = panel.layout();
        let second = panes.get("slot-2");
        second.is_some_and(|second| is_near(second.left, area.left + area.width / 2.0))
    })
    .timeout(STEP)
    .to_be(true);
    let Layout { area, panes } = panel.layout();
    expect_near(panes["slot-1"].left, area.left, "left side of the first");
    expect_near(
        panes["slot-2"].left,
        area.left + area.width / 2.0,
        "left side of the second",
    );
    expect_near(panes["slot-1"].height, area.height, "height of the first");
    expect_near(panes["slot-2"].height, area.height, "height of the second");

    // Three are a tall one on the left, and two on the right, one above the other.
    panel.add_terminal(3);
    poll(|| {
        panel
            .layout()
            .panes
            .get("slot-3")
            .map_or(0.0, |third| third.top)
    })
    .timeout(STEP)
    .until(|top| *top > area.top + area.height / 4.0);
    let Layout { area, panes } = panel.layout();
    expect_near(
        panes["slot-1"].height,
        area.height,
        "height of the tall one",
    );
    expect_near(panes["slot-2"].top, area.top, "top of the second");
    expect_near(
        panes["slot-3"].top,
        area.top + area.height / 2.0,
        "top of the third",
    );
    expect_near(
        panes["slot-3"].left,
        panes["slot-2"].left,
        "left side of the third",
    );

    // Four are two rows: the first and the second, then the third and the fourth.
    panel.add_terminal(4);
    poll(|| panel.layout().panes["slot-1"].height)
        .timeout(STEP)
        .until(|height| *height < area.height * 0.75);
    let Layout { area, panes } = panel.layout();
    expect_near(panes["slot-1"].left, area.left, "left side of the first");
    expect_near(panes["slot-3"].left, area.left, "left side of the third");
    expect_near(panes["slot-2"].top, area.top, "top of the second");
    expect_near(
        panes["slot-4"].left,
        panes["slot-2"].left,
        "left side of the fourth",
    );
    expect_near(
        panes["slot-3"].top,
        area.top + area.height / 2.0,
        "top of the third",
    );

    // Without the second, the others lie as three do: only one of them is tall.
    panel.stop("slot-2");
    panel.expect_windows(3);
    poll(|| {
        let Layout { area, panes } = panel.layout();
        let tall = panes.values();
        tall.filter(|pane| is_near(pane.height, area.height))
            .count()
    })
    .timeout(STEP)
    .to_be(1);
}

pub fn centered_with_its_text_inside() {
    set_timeout(30_000);
    let panel = Panel::with(1);
    let page = &panel.page;

    // Nobody has moved it, so it is in the middle, and its terminal has 58 by 70 percent of the room.
    assert_eq!(panel.saved_places(), BTreeMap::new());
    let area = page.get_by_test_id(PANEL_AREA).bounding_box();
    let seen = panel.panel_area();
    poll(|| {
        let layout = panel.layout();
        let terminal = layout.panes.get("slot-1");
        terminal.map(|one| {
            let across = (one.width - area.width * 0.58).abs();
            across.max((one.height - area.height * 0.7).abs())
        })
    })
    .timeout(STEP)
    .until(|off| off.is_some_and(|off| off <= 2.0));
    expect_near(
        seen.x - area.x,
        area.right() - seen.right(),
        "room on the left and on the right",
    );
    expect_near(
        seen.y - area.y,
        area.bottom() - seen.bottom(),
        "room above and below",
    );

    // The panel moves, changes its size and is maximized. A terminal does none of it.
    expect(&page.locator(r#"[data-testid^="window-resize-"]"#)).to_have_count(0);
    let own_buttons = Role::named("button", pattern("pop out|maximize|restore", "i"));
    expect(&panel.windows().get_by_role(&own_buttons)).to_have_count(0);
    // Alone it is plainly the one that takes the keys, so its border does not say so.
    let shows_focus =
        page.locator(r#"[data-testid^="window-frame-"][class*="focus-within:border-accent"]"#);
    expect(&shows_focus).to_have_count(0);
    panel.add_terminal(2);
    expect(&shows_focus).to_have_count(2);

    // The border is all that shows it. No line above the terminal pulses.
    let frames = page.locator(r#"[data-testid^="window-frame-"]"#);
    frames.first().locator(".xterm-helper-textarea").focus();
    poll(|| {
        frames.evaluate_all(
            "(all) => {
              const colors = all.map((one) => getComputedStyle(one).borderTopColor);
              return colors.length === 2 && colors[0] !== colors[1];
            }",
        )
    })
    .to_be(true);
    expect(&page.locator(r#"[data-testid^="window-frame-"] > [class*="animate-pulse"]"#))
        .to_have_count(0);

    // The text begins 8 pixels from the left, the top and the bottom. Whole rows and columns seldom fill the room, so what is left of one
    // is added below and on the right. The scroll bar is the distance on the right.
    poll(|| {
        page.evaluate(
            r#"() => {
              const panes = [...document.querySelectorAll('[data-testid="command-bar-terminal-pane"]')];
              if (panes.length !== 2) return 'not there';
              const problems = [];
              for (const pane of panes) {
                const screen = pane.querySelector('.xterm-screen')?.getBoundingClientRect();
                const viewport = pane.querySelector('.xterm-viewport');
                if (!screen?.width || !viewport) return 'no screen';
                const box = pane.getBoundingClientRect();
                const scrollBar = viewport.offsetWidth - viewport.clientWidth;
                const left = screen.left - box.left;
                const top = screen.top - box.top;
                const bottom = box.bottom - screen.bottom;
                const right = box.right - screen.right;
                if (Math.abs(left - 8) > 0.5) problems.push(`left ${left}`);
                if (Math.abs(top - 8) > 0.5) problems.push(`top ${top}`);
                if (bottom < 7.5 || bottom > 8 + 30) problems.push(`bottom ${bottom}`);
                if (right < scrollBar - 0.5 || right > scrollBar + 20) problems.push(`right ${right}, scroll bar ${scrollBar}`);
              }
              return problems.length ? problems.join('; ') : 'inset';
            }"#,
        )
    })
    .to_be("inset");
}

pub fn whole_pixels() {
    let panel = Panel(Setup::numbered().launch());
    // Parts of the room that end between two pixels, as those of a dragged panel do.
    panel.page.evaluate(
        "() => {
          const place = { x: 0.0371, y: 0.0517, w: 0.8913, h: 0.8677, maximized: false };
          window.__zustandStores.config.getState().saveCommandTerminalPanelPlaces({ one: place, two: place });
        }",
    );
    panel.open_terminals(2);

    // The panel cuts off what lies outside of its room, and that would be a border.
    poll(|| {
        panel.page.evaluate(
            r#"() => {
              const panel = document.querySelector('[data-testid="command-terminal-panel"]');
              const room = document.querySelector('[data-testid="command-window-overlay"]')?.getBoundingClientRect();
              const frames = [...document.querySelectorAll('[data-testid^="window-frame-"]')]
                .filter((frame) => frame.querySelector('[data-command-slot]'))
                .map((frame) => frame.getBoundingClientRect());
              if (!panel || !room || frames.length !== 2) return 'not laid out';
              const { left, top, width, height } = panel.style;
              const isWhole = [left, top, width, height].every((value) => Number.isInteger(parseFloat(value)));
              if (!isWhole) return `parts of pixels: ${panel.style.cssText}`;
              const over = Math.max(...frames.map((frame) => Math.max(frame.bottom - room.bottom, frame.right - room.right)));
              return over <= 0.01 ? 'fits' : `${over} pixels are cut off`;
            }"#,
        )
    })
    .timeout(STEP)
    .to_be("fits");
}

pub fn moves_by_its_header() {
    let panel = Panel::with(1);
    let header = panel.page.get_by_test_id("command-terminal-panel-header");
    let areas = panel.panel().try_bounding_box();
    let (before, _) = present(
        areas.zip(header.try_bounding_box()),
        "place of the panel and of its header",
    );
    panel.drag_panel(-20.0, 30.0);
    poll(|| panel.panel_area().y)
        .timeout(STEP)
        .until(|y| *y > before.y + 20.0);
    let moved = panel.panel_area();
    panel.expect_place_for_one_saved();

    panel.hide();
    panel.open_with(1);
    let reopened = panel.panel_area();
    expect_near(reopened.x, moved.x, "left side after it was hidden");
    expect_near(reopened.y, moved.y, "top after it was hidden");
}

pub fn edge_drag() {
    let panel = Panel::settled();
    let room = panel.layout().area;
    let edge = panel.page.get_by_test_id("command-terminal-panel-resize-e");
    let areas = panel.panel().try_bounding_box();
    let (before, edge) = present(
        areas.zip(edge.try_bounding_box()),
        "place of the panel and of its edge",
    );
    let (x, y) = edge.middle();
    panel.press_at((x, y));
    panel.page.mouse_move_in(x - 120.0, y, 6);

    // The button is still down. The panel and its terminal are narrower already, no line stands for them, and the agent knows nothing.
    panel.expect_narrower_than(before.width - 100.0);
    poll(|| {
        let Layout { area, panes } = panel.layout();
        is_near(panes["slot-1"].width, area.width) && area.width < room.width - 100.0
    })
    .timeout(STEP)
    .to_be(true);
    let preview = panel
        .page
        .get_by_test_id("command-terminal-panel-resize-preview");
    expect(&preview).to_have_count(0);
    panel.page.mouse_move_in(x - 200.0, y, 6);
    assert_eq!(panel.resize_count(), 0);

    panel.page.mouse_up();
    poll(|| panel.resize_count()).timeout(STEP).to_be(1);
    expect_near(
        panel.panel_area().width,
        before.width - 200.0,
        "width after the drag",
    );
    panel.expect_place_for_one_saved();
}

pub fn edge_drag_without_its_release() {
    let panel = Panel::settled();
    assert_eq!(panel.saved_place("one"), None);
    let before = panel.panel_area();
    let since = page_now();
    panel.drag_without_release(r#"[data-testid="command-terminal-panel-resize-e"]"#, false);
    panel.expect_gate(true);
    panel.expect_narrower_than(before.width - 60.0);
    assert_eq!(panel.resize_count(), 0);

    // The mouse moves on with no button down, so the drag must be over. It ends as it stands.
    panel.page.mouse_move(20.0, 20.0);
    panel.expect_gate(false);
    let given_up = read_terminal_trace(&panel.page, since, &["manager-resize-abandoned"]);
    assert_eq!(given_up.len(), 1);
    assert_eq!(given_up[0].detail["owner"], "command-terminal-panel");
    // The browser says that the mouse is over another element before it says that it moved.
    let reason = given_up[0].detail["reason"].as_str().unwrap_or_default();
    assert!(["pointermove", "pointerover"].contains(&reason), "{reason}");
    expect_near(
        panel.panel_area().width,
        before.width - 80.0,
        "width that it keeps",
    );
    panel.expect_place_for_one_saved();
    poll(|| panel.resize_count())
        .timeout(STEP)
        .until(|count| *count > 0);
}

pub fn escape_while_resizing() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::settled();
    assert_eq!(panel.saved_place("one"), None);
    let before = panel.panel_area();
    let (x, y) = panel.edge("e");
    panel.press_at((x, y));
    panel.page.mouse_move_in(x - 120.0, y, 6);
    panel.expect_narrower_than(before.width - 100.0);
    panel.expect_gate(true);

    panel.page.press("Escape");
    // The button is still down. When it is let go, a drag that goes on by mistake would end too, and nobody would see it.
    panel.expect_gate(false);
    expect_same_area(panel.panel_area(), before, "the panel after Escape");
    // The key was for the drag, and not for the panel, which closes on it too.
    panel.expect_windows(1);

    panel.page.mouse_up();
    // Long enough for a wrong place to be saved.
    settle_frames(&panel.page, 20);
    assert_eq!(panel.saved_place("one"), None);
    expect_same_area(panel.panel_area(), before, "the panel after the release");
}

pub fn escape_while_moving() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::settled();
    assert_eq!(panel.saved_place("one"), None);
    let before = panel.panel_area();
    let header = panel.page.get_by_test_id("command-terminal-panel-header");
    let (x, y) = header.bounding_box().middle();
    panel.press_at((x, y));
    panel.page.mouse_move_in(x - 40.0, y + 60.0, 6);
    poll(|| panel.panel_area().y)
        .timeout(STEP)
        .until(|top| *top > before.y + 40.0);

    panel.page.press("Escape");
    poll(|| panel.panel_area().y)
        .timeout(STEP)
        .until(|top| *top <= before.y + 3.0);
    expect_same_area(panel.panel_area(), before, "the panel after Escape");
    expect(&panel.panel()).to_have_css("transform", "none");
    panel.expect_windows(1);

    panel.page.mouse_up();
    settle_frames(&panel.page, 20);
    assert_eq!(panel.saved_place("one"), None);
    expect_same_area(panel.panel_area(), before, "the panel after the release");
}

pub fn place_for_each_count() {
    // In this window the panel opens too narrow for two terminals, so the second one makes it grow.
    let panel = Panel::sized(WINDOW, 1);
    let for_one = panel.move_panel(-200.0, 40.0);
    panel.expect_place_for_one_saved();

    // It grows to both sides, and not from its left side alone.
    panel.add_terminal(2);
    panel.expect_wider_than(for_one.width + 20.0);
    let grown = panel.panel_area();
    expect_near(
        grown.middle().0,
        for_one.middle().0,
        "middle of the panel that grew",
    );
    expect_near(grown.y, for_one.y, "top of the panel that grew");
    panel.expect_saved_shapes(&["one", "two"]);
    let for_two = panel.move_panel(120.0, -30.0);

    // Each number of terminals has the place back that the user gave it.
    panel.stop("slot-2");
    panel.expect_windows(1);
    poll(|| panel.panel_area().width)
        .timeout(STEP)
        .until(|width| is_near(*width, for_one.width));
    expect_same_area(panel.panel_area(), for_one, "the panel with one");
    panel.add_terminal(2);
    poll(|| panel.panel_area().x)
        .timeout(STEP)
        .until(|x| is_near(*x, for_two.x));
    expect_same_area(panel.panel_area(), for_two, "the panel with two");
}

pub fn hidden_by_its_button_while_resizing() {
    // The mouse is busy with the edge, so the button is told that it was clicked.
    hidden_while_resizing(|panel| {
        panel
            .page
            .get_by_test_id("command-terminal-panel-hide")
            .dispatch_event("click", &json!({}));
    });
}

pub fn hidden_by_its_keys_while_resizing() {
    hidden_while_resizing(|panel| panel.page.press("Control+Shift+W"));
}

#[track_caller]
fn hidden_while_resizing(hide: fn(&Panel)) {
    let panel = Panel::settled();
    let before = panel.panel_area();
    let (x, y) = panel.edge("e");
    panel.press_at((x, y));
    panel.page.mouse_move_in(x - 120.0, y, 6);
    panel.expect_narrower_than(before.width - 100.0);
    panel.expect_gate(true);

    hide(&panel);
    expect(&panel.page.get_by_test_id("command-terminal-layer"))
        .timeout(STEP)
        .to_have_count(0);
    panel.expect_gate(false);

    // The button stays down until the end, and only keys are used. So nothing but the hiding can have ended the drag. If it had not, no
    // terminal would get another size.
    panel.open_with(1);
    panel.settle_resizes();
    panel.page.press("Control+Shift+M");
    expect(&panel.panel()).to_have_attribute("data-maximized", "true");
    poll(|| panel.resize_count())
        .timeout(STEP)
        .until(|count| *count > 0);
    panel.page.mouse_up();
}

/// The session in the second slot, once the page has both. One claim.
#[track_caller]
fn second_session(panel: &Panel) -> String {
    poll(|| panel.terminals_of(MULTI).len()).to_be(2);
    let mut terminals = panel.terminals_of(MULTI).into_iter();
    let second = terminals.find(|one| one.slot == "slot-2");
    second.expect("a terminal in the second slot").session_id
}

/// Two terminals, after the panel was moved while it had one. So the two places differ. Seven claims.
#[track_caller]
fn two_after_a_move() -> Panel {
    let panel = Panel::sized(WINDOW, 1);
    panel.move_panel(-200.0, 40.0);
    panel.expect_place_for_one_saved();
    panel.add_terminal(2);
    panel.expect_saved_shapes(&["one", "two"]);
    settle_frames(&panel.page, 10);
    panel
}

pub fn ended_from_outside_goes_back() {
    let panel = Panel::sized(WINDOW, 1);
    let for_one = panel.move_panel(-200.0, 40.0);
    panel.expect_place_for_one_saved();
    panel.add_terminal(2);
    panel.expect_wider_than(for_one.width + 20.0);
    panel.expect_saved_shapes(&["one", "two"]);

    let second = second_session(&panel);
    panel.end_from_outside(MULTI, &second, "slot-2");
    panel.expect_windows(1);
    panel.expect_panel_at(for_one);
}

pub fn ended_from_outside_holds_frames() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::sized(WINDOW, 2);
    panel.make_ready(["slot-1", "slot-2"]);
    panel.expect_no_hold();
    panel.settle_resizes();
    let second = second_session(&panel);
    panel.watch_holds();

    panel.end_from_outside(MULTI, &second, "slot-2");
    panel.expect_windows(1);
    // The other one got more room, and kept its last frame until it had drawn.
    poll(|| panel.holds().len())
        .timeout(STEP)
        .until(|count| *count > 0);
    panel.expect_no_hold();
    assert!(panel.holds().iter().all(|hold| hold.drawn.is_some()));
}

pub fn old_single_place() {
    let old = Place {
        x: 0.05,
        y: 0.1,
        w: 0.7,
        h: 0.8,
        maximized: false,
    };
    let saved_before = format!(
        "window.__mockPreConfigure((state) => {{
          state.config.commandTerminalPanel = {};
          state.config.commandTerminalPanelByShape = {{}};
        }});",
        json!(old)
    );
    let setup = Setup {
        after: vec![saved_before],
        size: WINDOW,
        ..Setup::numbered()
    };
    let panel = Panel::of(setup, 1);
    let area = panel.page.get_by_test_id(PANEL_AREA).bounding_box();
    panel.expect_panel_at(Area {
        x: area.x + old.x * area.width,
        y: area.y + old.y * area.height,
        width: old.w * area.width,
        height: old.h * area.height,
    });

    panel.expect_place_for_one_saved();
    let saved = panel.saved_place("one").expect("it was there just now");
    for (what, seen, wanted) in [
        ("x", saved.x, old.x),
        ("y", saved.y, old.y),
        ("w", saved.w, old.w),
        ("h", saved.h, old.h),
    ] {
        assert!((seen - wanted).abs() <= 0.01, "{what}: {seen}");
    }
    // The old place is only read.
    let old_after: Option<Place> = panel.page.read(
        "async () => (await window.electronAPI.config.getGlobal()).commandTerminalPanel",
        (),
    );
    assert_eq!(old_after, Some(old));
}

pub fn three_to_four() {
    let panel = Panel::sized(WINDOW, 3);
    poll(|| panel.saved_shapes())
        .timeout(STEP)
        .until(|shapes| shapes.iter().any(|shape| shape == "grid"));
    settle_frames(&panel.page, 10);
    let with_three = panel.panel_area();
    let shapes = panel.saved_shapes();
    let place = panel.saved_place("grid");

    panel.add_terminal(4);
    settle_frames(&panel.page, 10);
    panel.expect_panel_at(with_three);
    assert_eq!(panel.saved_shapes(), shapes);
    assert_eq!(panel.saved_place("grid"), place);
}

pub fn expand_keeps_the_place() {
    let panel = two_after_a_move();
    let area = panel.panel_area();
    let places = panel.saved_places();

    // With one terminal in front, the panel does not go to the place for one.
    panel.expand_button("slot-1").click();
    let expanded = panel
        .window_in("slot-1")
        .locator(r#"xpath=ancestor::*[@data-expanded="true"]"#);
    expect(&expanded).to_have_count(1);
    settle_frames(&panel.page, 10);
    panel.expect_panel_at(area);
    assert_eq!(panel.saved_places(), places);

    panel.expand_button("slot-1").click();
    expect(&panel.expanded()).to_have_count(0);
    settle_frames(&panel.page, 10);
    panel.expect_panel_at(area);
    assert_eq!(panel.saved_places(), places);
}

pub fn rail_edge_drag() {
    set_timeout(WITH_DRAGS);
    let panel = two_after_a_move();
    let before = panel.saved_places();
    // On the right half of the edge something else can lie over it.
    let edge = panel.page.get_by_test_id("command-terminal-rail-edge");
    let edge = edge.bounding_box();
    panel.drag((edge.x + 2.0, edge.middle().1), (60.0, 0.0), 6);

    poll(|| panel.saved_place("two").map_or(0.0, |place| place.w))
        .timeout(STEP)
        .until(|width| *width > before["two"].w);
    assert_eq!(panel.saved_place("one").as_ref(), before.get("one"));
}
