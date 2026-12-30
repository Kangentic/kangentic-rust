//! The rail beside the terminals of the Command Terminal: its width, and the narrow strip it folds to.
//!
//! Its edge can be dragged between 200 and 400 pixels. A pull past half the least width folds it. The rail gets its room from the panel,
//! so no terminal gets another size, which would make its agent draw again. Only a maximized panel has no room to give.
use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::app::{WINDOW_FLOOR, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::layout_change::is_manager_resize_gate_open;
use crate::locator::{Area, Click, Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "Command Terminal rail > opens at 300px; an edge drag widens it live and the panel with it, saves once on release, and the terminals keep their size",
        widens_with_the_panel,
    ),
    (
        "Command Terminal rail > the edge looks like the seam between terminals: nothing at rest, a thin accent line under the pointer",
        looks_like_a_seam,
    ),
    (
        "Command Terminal rail > the whole edge takes the drag, the half over the terminals too: a terminal focused since never covers it",
        whole_edge,
    ),
    (
        "Command Terminal rail > in a maximized panel there is no edge to move, so the terminals give the rail its room",
        maximized,
    ),
    (
        "Command Terminal rail > Escape cancels an edge drag: the rail goes back and nothing is saved",
        escape_cancels,
    ),
    (
        "Command Terminal rail > a drag below 200px holds the rail there down to 100, so a release in between keeps it open at its narrowest",
        held_at_the_least,
    ),
    (
        "Command Terminal rail > a drag past half the minimum folds the rail while it runs and the panel shrinks to it; back out it opens at 200 and grows the panel; the terminal never refits",
        folds_by_drag,
    ),
    (
        "Command Terminal rail > the footer button folds and opens the rail in place: Add terminal and the button keep their spots, and the panel shrinks and grows with it",
        folds_by_button,
    ),
    (
        "Command Terminal rail > past the room beside the terminals, an edge drag pushes the panel out: the terminals keep their size and refit nothing",
        pushes_the_panel,
    ),
    (
        "Command Terminal rail > Escape during a push puts the rail and the panel back where the drag found them",
        escape_during_a_push,
    ),
    (
        "Command Terminal rail > a panel sized down while the rail is folded still leaves a terminal its 630px floor once the rail opens",
        room_for_a_terminal,
    ),
    (
        "Command Terminal rail > folded and tiled, the strip shows every terminal as its activity mark, the focused one marked, and a click focuses that terminal",
        marks_of_tiles,
    ),
    (
        "Command Terminal rail > folded with one expanded, every terminal still shows, the expanded one in front: a click expands another, and its Rename opens the header field",
        marks_with_one_expanded,
    ),
    (
        "Command Terminal rail > a narrow panel shows the rail narrower without rewriting its width, which comes back with room",
        narrow_panel,
    ),
    (
        "Command Terminal rail > with four terminals in a short panel the rail body scrolls, so the search and two rows stay in reach",
        short_panel,
    ),
    (
        "Command Terminal rail > an Earlier name the rail cuts short shows in full on hover, and one shown whole has no tip",
        long_names,
    ),
]);

/// The project of the seed.
pub const PROJECT: &str = "project-panel";
/// A script after the seed: the project has the browser of Kangentic.
pub const WITH_BROWSER: &str = "window.__mockPreConfigure((state) => {
  state.projectConfigs['/mock/panel-project'] = { browser: { enabled: true } };
});";
/// So wide that two terminals of the least width, 630 pixels, lie beside the widest rail.
pub const WIDE: (u32, u32) = (2560, 1440);

/// What one step may take.
const STEP: u64 = 3_000;
/// For a case that drags, which first opens terminals and waits until they have their size.
const WITH_DRAGS: u64 = 45_000;
/// Parts of a pixel are rounded otherwise on other systems.
const TOLERANCE: f64 = 2.0;
/// The width of the folded rail.
const STRIP: f64 = 37.0;
/// What the panel loses when a rail of 300 pixels folds.
const FOLDED_AWAY: f64 = 300.0 - STRIP;

const RAIL: &str = "command-terminal-rail";
const EDGE: &str = "command-terminal-rail-edge";
const TOGGLE: &str = "command-terminal-rail-toggle";
const PANEL: &str = "command-terminal-panel";
const ADD: &str = "command-terminal-new";

/// The app with one project open. The scripts run after its seed.
#[track_caller]
pub fn launch_project(how: &Open, scripts: &[&str]) -> Page {
    let mut seeds = vec![include_str!("seeds/command_terminal_rail.js")];
    seeds.extend(scripts);
    let page = open_app(how, &seeds);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

/// Opens the panel, and has this many terminals in it.
#[track_caller]
pub fn open_terminals(page: &Page, count: usize) {
    let windows = page.get_by_test_id("command-terminal-window");
    open_command_terminal(page);
    expect(&windows).to_have_count(1);
    for opened in 2..=count {
        page.get_by_test_id(ADD).click();
        expect(&windows).to_have_count(opened);
    }
}

/// The frame around the terminal of a slot.
pub fn frame_of(page: &Page, slot: &str) -> Locator {
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having(&page.locator(&format!(r#"[data-command-slot="{slot}"]"#)))
}

/// The terminal of a slot, without its frame.
pub fn terminal_of(page: &Page, slot: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="command-terminal-window"][data-command-slot="{slot}"]"#
    ))
}

/// A script that puts ended conversations into the rail, each by its id and its name. The first one ended last.
pub fn earlier(project: &str, conversations: &[(String, String)], minutes_apart: u32) -> String {
    let list = json!([project, conversations, minutes_apart]);
    format!(
        "(([project, conversations, minutesApart]) => {{
          const now = Date.now();
          const entries = conversations.map(([agentSessionId, label], index) => ({{
            agentSessionId, agentName: 'claude', label, firstPrompt: null,
            endedAt: new Date(now - (index + 1) * minutesApart * 60_000).toISOString(),
          }}));
          window.__mockCommandTerminalHistory = {{ ...window.__mockCommandTerminalHistory, [project]: entries }};
        }})({list});"
    )
}

/// The saved place of the rail.
#[derive(Debug, Deserialize, PartialEq)]
struct Saved {
    width: f64,
    collapsed: bool,
}

fn open_at(width: f64) -> Option<Saved> {
    Some(Saved {
        width,
        collapsed: false,
    })
}

/// It keeps the width that it opens at again.
fn folded_from(width: f64) -> Option<Saved> {
    Some(Saved {
        width,
        collapsed: true,
    })
}

#[track_caller]
fn expect_near(seen: f64, wanted: f64, what: &str) {
    assert!(
        (seen - wanted).abs() <= TOLERANCE,
        "{what}: {seen} and not {wanted}"
    );
}

/// The line that an edge draws under the mouse.
#[derive(Debug, Deserialize, PartialEq)]
struct Line {
    width: f64,
    color: String,
}

struct Panel {
    page: Page,
}

impl Panel {
    #[track_caller]
    fn open(terminals: usize) -> Self {
        let panel = Self::launch(WIDE, &[]);
        open_terminals(&panel.page, terminals);
        panel
    }

    /// The app, with the panel still closed.
    #[track_caller]
    fn launch(size: (u32, u32), scripts: &[&str]) -> Self {
        let how = Open {
            size: Some(size),
            ..Open::default()
        };
        Self {
            page: launch_project(&how, scripts),
        }
    }

    #[track_caller]
    fn area(&self, id: &str) -> Area {
        self.page.get_by_test_id(id).first().bounding_box()
    }

    #[track_caller]
    fn width(&self) -> f64 {
        self.area(PANEL).width
    }

    #[track_caller]
    fn rail_width(&self) -> f64 {
        self.area(RAIL).width
    }

    #[track_caller]
    fn saved_rail(&self) -> Option<Saved> {
        self.page.read(
            "async () => (await window.electronAPI.config.getGlobal()).commandTerminalRail ?? null",
            (),
        )
    }

    /// Waits until the rail is saved so.
    #[track_caller]
    fn expect_saved(&self, wanted: Option<Saved>) {
        poll(|| self.saved_rail()).timeout(STEP).to_be(wanted);
    }

    /// The width that is saved for a panel with two terminals.
    #[track_caller]
    fn saved_panel_width(&self) -> f64 {
        self.page.read(
            "async () => {
              const config = await window.electronAPI.config.getGlobal();
              return config.commandTerminalPanelByShape?.two?.w ?? 0;
            }",
            (),
        )
    }

    #[track_caller]
    fn expect_folded(&self, is_folded: &str) {
        expect(&self.page.get_by_test_id(RAIL)).to_have_attribute("data-collapsed", is_folded);
    }

    fn toggle(&self) -> Locator {
        self.page.get_by_test_id(TOGGLE)
    }

    #[track_caller]
    fn terminal_widths(&self) -> Vec<f64> {
        let widths = self
            .page
            .locator(r#"[data-testid^="window-frame-"]"#)
            .evaluate_all(
                "(frames) => frames.map((frame) => Math.round(frame.getBoundingClientRect().width))",
            );
        serde_json::from_value(widths).expect("a list of widths")
    }

    #[track_caller]
    fn expect_terminal_widths(&self, before: &[f64], when: &str) {
        for (place, width) in self.terminal_widths().into_iter().enumerate() {
            expect_near(
                width,
                before[place],
                &format!("terminal {} {when}", place + 1),
            );
        }
    }

    /// The width of the frame of a slot, with its parts of a pixel.
    #[track_caller]
    fn frame_width(&self, slot: &str) -> f64 {
        frame_of(&self.page, slot)
            .try_bounding_box()
            .map_or(0.0, |area| area.width)
    }

    /// The session of each slot, once it has one.
    #[track_caller]
    fn sessions(&self, slots: &[&str]) -> Vec<String> {
        let mut sessions = Vec::new();
        for slot in slots {
            let pane = self
                .page
                .locator(&format!(r#"[data-command-slot="{slot}"]"#))
                .get_by_test_id("command-bar-terminal-pane");
            expect(&pane).to_have_attribute("data-session-id", pattern(".+", ""));
            sessions.push(pane.get_attribute("data-session-id").unwrap_or_default());
        }
        sessions
    }

    /// The sessions whose terminal was given another size since `settle_resizes`, once for each time.
    #[track_caller]
    fn resized(&self) -> Vec<String> {
        self.page.read(
            "() => window.electronAPI.sessions.__resizeCalls.map((call) => call.sessionId)",
            (),
        )
    }

    /// How often each terminal got another size, once half a second has brought no more of it.
    #[track_caller]
    fn settled_resizes(&self) -> BTreeMap<String, usize> {
        let mut previous = BTreeMap::new();
        let read = || {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for session in self.resized() {
                *counts.entry(session).or_default() += 1;
            }
            let is_settled = !counts.is_empty() && counts == previous;
            previous.clone_from(&counts);
            (is_settled, counts)
        };
        let (_, counts) = poll(read)
            .timeout(10_000)
            .pauses(&[500])
            .until(|(is_settled, _)| *is_settled);
        counts
    }

    /// Waits until each terminal has its size, and forgets how it came to it.
    #[track_caller]
    fn settle_resizes(&self) {
        self.settled_resizes();
        self.page
            .evaluate("() => { window.electronAPI.sessions.__resizeCalls.length = 0; }");
    }

    #[track_caller]
    fn expect_gate_closes(&self) {
        poll(|| is_manager_resize_gate_open(&self.page))
            .timeout(STEP)
            .to_be(false);
    }

    /// No terminal gets another size. The frames are more than one would need for that.
    #[track_caller]
    fn expect_no_resizes(&self) {
        self.expect_gate_closes();
        settle_frames(&self.page, 20);
        assert_eq!(self.resized(), [""; 0]);
    }

    /// Presses the edge of the rail, on the side where nothing else lies over it. Gives back where.
    #[track_caller]
    fn press_edge(&self) -> (f64, f64) {
        let edge = self.area(EDGE);
        assert!(edge.width > 0.0);
        let (x, y) = (edge.x + 2.0, edge.y + edge.height / 2.0);
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        (x, y)
    }

    /// Pulls the right edge of the panel to the left until it goes no further.
    #[track_caller]
    fn shrink_to_least(&self) {
        let edge = self.area("command-terminal-panel-resize-e");
        let (x, y) = (edge.x + edge.width / 2.0, edge.y + edge.height / 2.0);
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_move_in(x - 2_000.0, y, 10);
        self.page.mouse_up();
        self.expect_gate_closes();
    }

    /// The mark of a terminal in the folded rail.
    fn mark(&self, slot: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="command-terminal-running-chip"][data-command-slot="{slot}"]"#
        ))
    }

    /// Waits until the mark of a terminal is this one.
    #[track_caller]
    fn expect_mark(&self, slot: &str, mark: &str) {
        expect(&self.mark(slot).locator("[data-mark]")).to_have_attribute("data-mark", mark);
    }

    fn expanded(&self) -> Locator {
        self.page
            .locator(r#"[data-testid^="window-frame-"][data-expanded]"#)
    }
}

fn widens_with_the_panel() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(2);
    panel.sessions(&["slot-1", "slot-2"]);
    panel.settle_resizes();
    expect_near(panel.rail_width(), 300.0, "the rail as it opens");
    assert_eq!(panel.saved_rail(), open_at(300.0));
    let before = panel.area(PANEL);
    let terminals = panel.terminal_widths();

    let (x, y) = panel.press_edge();
    panel.page.mouse_move_in(x + 60.0, y, 6);
    // The panel grows while the mouse is still down, and no terminal is touched.
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width > 355.0);
    expect_near(panel.width(), before.width + 60.0, "the panel in the drag");
    assert_eq!(panel.resized(), [""; 0]);
    assert_eq!(panel.saved_rail(), open_at(300.0));

    panel.page.mouse_up();
    panel.expect_saved(open_at(360.0));
    expect_near(panel.rail_width(), 360.0, "the rail after the drag");
    let after = panel.area(PANEL);
    expect_near(after.width, before.width + 60.0, "the panel after the drag");
    expect_near(after.x, before.x, "the left edge of the panel");
    panel.expect_terminal_widths(&terminals, "after the drag");
    panel.expect_no_resizes();
}

fn looks_like_a_seam() {
    let panel = Panel::open(2);
    let line_of = |id: &str| -> Line {
        let line = panel.page.get_by_test_id(id).evaluate(
            "(element) => {
              const line = element.firstElementChild;
              return { width: Math.round(line.getBoundingClientRect().width), color: getComputedStyle(line).backgroundColor };
            }",
        );
        serde_json::from_value(line).expect("a line")
    };
    // The color fades in. Two equal looks would not show that it is over, because a slow computer can see nothing twice before the
    // fade begins.
    let hovered = |id: &str| {
        let area = panel.area(id);
        panel
            .page
            .mouse_move(area.x + area.width / 2.0, area.y + area.height / 2.0);
        let has_faded_in = || {
            panel.page.get_by_test_id(id).evaluate(
                r"(element) => {
                  const line = element.firstElementChild;
                  return line.getAnimations().length === 0 && !/, 0\)$/.test(getComputedStyle(line).backgroundColor);
                }",
            )
        };
        poll(has_faded_in).pauses(&[50]).to_be(true);
        line_of(id)
    };
    assert_eq!(line_of(EDGE).color, "rgba(0, 0, 0, 0)");

    let edge = hovered(EDGE);
    let seam = panel
        .page
        .locator(r#"[data-testid^="tile-splitter-"]"#)
        .first()
        .get_attribute("data-testid")
        .expect("two terminals have a seam");
    assert_eq!(edge, hovered(&seam));
    assert!((edge.width - 2.0).abs() < f64::EPSILON, "{edge:?}");
}

fn whole_edge() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(2);
    panel.sessions(&["slot-1", "slot-2"]);
    // Each focus lifts the window of a terminal a little higher.
    for slot in ["slot-1", "slot-2", "slot-1", "slot-2"] {
        frame_of(&panel.page, slot)
            .locator(".xterm-helper-textarea")
            .focus();
    }
    frame_of(&panel.page, "slot-1").click_with(Click {
        position: Some((200.0, 200.0)),
        ..Click::default()
    });
    panel.settle_resizes();

    // The right half lies over the border of the first terminal, and there the line is drawn.
    let edge = panel.area(EDGE);
    let (x, y) = (edge.right() - 2.0, edge.y + edge.height / 2.0);
    let is_edge: bool = panel.page.read(
        r#"([x, y]) => document.elementFromPoint(x, y)?.closest('[data-testid="command-terminal-rail-edge"]') !== null"#,
        [x, y],
    );
    assert!(is_edge);
    panel.page.mouse_move(x, y);
    panel.page.mouse_down();
    panel.page.mouse_move_in(x + 60.0, y, 6);
    panel.page.mouse_up();
    panel.expect_saved(open_at(360.0));
}

fn maximized() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(2);
    let sessions = panel.sessions(&["slot-1", "slot-2"]);
    panel
        .page
        .get_by_test_id("command-terminal-panel-maximize")
        .click();
    panel.settle_resizes();
    let before = panel.area(PANEL);
    let both = |widths: Vec<f64>| widths[0] + widths[1];
    let terminals = both(panel.terminal_widths());

    let (x, y) = panel.press_edge();
    panel.page.mouse_move_in(x + 60.0, y, 6);
    panel.page.mouse_up();

    panel.expect_saved(open_at(360.0));
    assert_eq!(panel.area(PANEL), before);
    assert!(both(panel.terminal_widths()) < terminals - 50.0);
    let once: BTreeMap<String, usize> = sessions.into_iter().map(|one| (one, 1)).collect();
    assert_eq!(panel.settled_resizes(), once);
}

fn escape_cancels() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(1);
    panel.settle_resizes();
    let before = panel.area(PANEL);
    let (x, y) = panel.press_edge();
    panel.page.mouse_move_in(x + 80.0, y, 6);
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width > 375.0);
    panel.page.press("Escape");
    panel.page.mouse_up();

    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width < 302.0);
    assert_eq!(panel.saved_rail(), open_at(300.0));
    assert_eq!(panel.area(PANEL), before);
    // The key was for the drag, and not for the panel, which closes on it too.
    expect(&panel.page.get_by_test_id(PANEL)).to_be_visible();
    panel.expect_gate_closes();
}

fn held_at_the_least() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(1);
    panel.settle_resizes();
    let before = panel.width();

    let (x, y) = panel.press_edge();
    // The mouse is 150 pixels from the left side of the rail: below the least width, and not yet where it folds.
    panel.page.mouse_move_in(x - 150.0, y, 8);
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width < 202.0);
    expect_near(panel.rail_width(), 200.0, "the rail in the drag");
    panel.expect_folded("false");

    panel.page.mouse_up();
    panel.expect_saved(open_at(200.0));
    panel.expect_folded("false");
    expect_near(panel.rail_width(), 200.0, "the rail after the drag");
    expect_near(panel.width(), before - 100.0, "the panel");
    panel.expect_no_resizes();
}

fn folds_by_drag() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(1);
    panel.sessions(&["slot-1"]);
    panel.settle_resizes();
    let before = panel.width();
    let terminal = panel.terminal_widths()[0];
    let expect_same_terminal = |when: &str| {
        let what = format!("the terminal {when}");
        expect_near(panel.terminal_widths()[0], terminal, &what);
    };

    let (x, y) = panel.press_edge();
    // The mouse is 80 pixels from the left side of the rail, and it folds at 100. The screen shows it before the mouse lets go.
    panel.page.mouse_move_in(x - 220.0, y, 10);
    panel.expect_folded("true");
    expect_near(panel.rail_width(), STRIP, "the strip in the drag");
    expect_near(panel.width(), before - FOLDED_AWAY, "the panel in the drag");
    assert_eq!(panel.resized(), [""; 0]);
    expect_same_terminal("in the drag");
    panel.page.mouse_up();
    panel.expect_saved(folded_from(300.0));
    expect_near(panel.width(), before - FOLDED_AWAY, "the panel, folded");
    expect_near(panel.rail_width(), STRIP, "the strip after the drag");
    expect_same_terminal("beside the strip");
    panel.expect_no_resizes();

    // Out of the strip it opens where it folded.
    let (x, y) = panel.press_edge();
    panel.page.mouse_move_in(x + 50.0, y, 5);
    panel.expect_folded("true");
    panel.page.mouse_move_in(x + 90.0, y, 5);
    panel.expect_folded("false");
    expect_near(panel.rail_width(), 200.0, "the rail as it opens");
    panel.page.mouse_up();
    panel.expect_saved(open_at(200.0));
    expect_near(panel.width(), before - 100.0, "the panel, open");
    expect_same_terminal("beside the open rail");
    panel.expect_no_resizes();

    panel.toggle().click();
    panel.expect_folded("true");
    expect_near(
        panel.width(),
        before - FOLDED_AWAY,
        "the panel, folded by the button",
    );
    panel.expect_no_resizes();
}

fn folds_by_button() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(2);
    panel.sessions(&["slot-1", "slot-2"]);
    panel.settle_resizes();
    let before = panel.area(PANEL);
    let terminals = panel.terminal_widths();
    let add = panel.area(ADD);
    let button = panel.area(TOGGLE);
    let toggle = panel.toggle();
    expect(&toggle).to_have_accessible_name("Hide rail");
    // The button is as wide as the rail, has a border before the mouse is on it, and has its word, so it needs no tip.
    assert!(button.width >= panel.rail_width() - 10.0);
    let border = toggle.evaluate("(button) => getComputedStyle(button).borderTopWidth");
    assert_eq!(border, "1px");
    expect(&toggle).to_have_text("Hide");
    expect(&toggle).to_have_accessible_description("");

    toggle.click();
    panel.expect_folded("true");
    expect_near(panel.rail_width(), STRIP, "the strip");
    expect(&toggle).to_have_accessible_name("Show rail");
    // The strip has no room for a word.
    expect(&toggle).to_have_text("");
    toggle.hover();
    expect(&panel.page.get_by_role(&Role::of("tooltip"))).to_have_text("Show rail");

    // Nothing moves away from under the mouse.
    let folded_add = panel.area(ADD);
    expect_near(
        folded_add.y + folded_add.height / 2.0,
        add.y + add.height / 2.0,
        "the row of Add terminal",
    );
    let folded_button = panel.area(TOGGLE);
    expect_near(folded_button.x, button.x, "the button from the left");
    expect_near(folded_button.y, button.y, "the button from above");
    let folded = panel.area(PANEL);
    expect_near(
        folded.width,
        before.width - FOLDED_AWAY,
        "the panel, folded",
    );
    expect_near(folded.x, before.x, "the left edge of the panel, folded");
    panel.expect_terminal_widths(&terminals, "beside the strip");
    assert_eq!(panel.saved_rail(), folded_from(300.0));
    panel.expect_no_resizes();

    toggle.click();
    panel.expect_folded("false");
    expect_near(panel.rail_width(), 300.0, "the rail, open again");
    assert_eq!(panel.saved_rail(), open_at(300.0));
    let opened = panel.area(PANEL);
    expect_near(opened.width, before.width, "the panel, open again");
    expect_near(opened.x, before.x, "the left edge of the panel, open again");
    panel.expect_terminal_widths(&terminals, "beside the open rail");
    panel.expect_no_resizes();

    // The button keeps the focus, so the same key takes it back.
    toggle.focus();
    for is_folded in ["true", "false"] {
        panel.page.press("Enter");
        panel.expect_folded(is_folded);
        expect(&toggle).to_be_focused();
    }
}

fn pushes_the_panel() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(2);
    panel.sessions(&["slot-1", "slot-2"]);
    panel.shrink_to_least();
    // In the smallest panel the rail is drawn with 200 pixels. Its own width stays 300.
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width <= 200.0 + TOLERANCE);
    panel.settle_resizes();
    let before = panel.area(PANEL);
    let terminals = ["slot-1", "slot-2"].map(|slot| panel.frame_width(slot));
    let saved = panel.saved_panel_width();

    let (x, y) = panel.press_edge();
    panel.page.mouse_move_in(x + 150.0, y, 8);
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width >= 350.0 - TOLERANCE);
    expect_near(panel.width(), before.width + 150.0, "the panel in the push");
    expect_near(panel.area(PANEL).x, before.x, "the left edge of the panel");
    assert!(is_manager_resize_gate_open(&panel.page));
    // The panel follows the mouse back too.
    panel.page.mouse_move_in(x + 60.0, y, 4);
    poll(|| panel.width())
        .timeout(STEP)
        .until(|width| *width <= before.width + 60.0 + TOLERANCE);
    panel.page.mouse_move_in(x + 150.0, y, 4);
    panel.page.mouse_up();

    panel.expect_saved(open_at(350.0));
    poll(|| panel.saved_panel_width())
        .timeout(STEP)
        .until(|width| *width > saved);
    expect_near(
        panel.width(),
        before.width + 150.0,
        "the panel after the push",
    );
    expect_near(panel.rail_width(), 350.0, "the rail after the push");
    expect_near(
        panel.frame_width("slot-1"),
        terminals[0],
        "the first terminal",
    );
    expect_near(
        panel.frame_width("slot-2"),
        terminals[1],
        "the second terminal",
    );
    // A terminal is told of another size only after a pause, so this looks at a stretch of time.
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(panel.resized(), [""; 0]);
}

fn escape_during_a_push() {
    set_timeout(WITH_DRAGS);
    let panel = Panel::open(2);
    panel.shrink_to_least();
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width <= 200.0 + TOLERANCE);
    let before = panel.width();
    let rail = panel.rail_width();

    let (x, y) = panel.press_edge();
    panel.page.mouse_move_in(x + 120.0, y, 6);
    poll(|| panel.width())
        .timeout(STEP)
        .until(|width| *width > before + 100.0);
    panel.page.press("Escape");
    panel.page.mouse_up();

    poll(|| panel.width())
        .timeout(STEP)
        .until(|width| *width <= before + TOLERANCE);
    expect_near(panel.rail_width(), rail, "the rail after Escape");
    assert_eq!(panel.saved_rail(), open_at(300.0));
}

fn room_for_a_terminal() {
    let panel = Panel::open(1);
    panel.toggle().click();
    panel.expect_folded("true");
    panel.shrink_to_least();

    panel.toggle().click();
    panel.expect_folded("false");
    poll(|| panel.area("command-terminal-area").width)
        .timeout(STEP)
        .until(|width| *width >= 630.0 - TOLERANCE);
    assert!(panel.rail_width() >= 200.0 - TOLERANCE);
}

fn marks_of_tiles() {
    let panel = Panel::open(2);
    let sessions = panel.sessions(&["slot-1", "slot-2"]);
    // How far down the middle of each icon is.
    let middles = |selector: &str| -> Vec<f64> {
        let middles = panel.page.locator(selector).evaluate_all(
            "(icons) => icons.map((icon) => {
              const box = icon.getBoundingClientRect();
              return box.top + box.height / 2;
            })",
        );
        serde_json::from_value(middles).expect("a list of heights")
    };
    let rows = middles(
        r#"[data-testid="command-terminal-running-row"] [data-testid="command-terminal-running-stop"] svg"#,
    );
    assert_eq!(rows.len(), 2);
    panel.toggle().click();
    panel.expect_folded("true");
    expect(&panel.expanded()).to_have_count(0);
    // Each mark is where the row of its terminal was.
    for (place, middle) in middles(r#"[data-testid="command-terminal-running-chip"] svg"#)
        .into_iter()
        .enumerate()
    {
        expect_near(middle, rows[place], &format!("mark {}", place + 1));
    }

    // The first one waits for an answer, and the second one works.
    panel.page.evaluate_with(
        "([question, working]) => {
          window.__zustandStores.session.setState((state) => (
            { sessionActivity: { ...state.sessionActivity, [question]: 'permission', [working]: 'thinking' } }
          ));
        }",
        &sessions,
    );
    let marks = panel.page.get_by_test_id("command-terminal-running-chip");
    expect(&marks).to_have_count(2);
    let slots =
        marks.evaluate_all("(all) => all.map((mark) => mark.getAttribute('data-command-slot'))");
    assert_eq!(slots, json!(["slot-1", "slot-2"]));
    panel.expect_mark("slot-1", "agent-question");
    expect(&panel.mark("slot-1")).to_have_accessible_name("Command Terminal 1 (needs you)");
    panel.expect_mark("slot-2", "agent-working");
    expect(&panel.mark("slot-2")).to_have_accessible_name("Command Terminal 2 (working)");
    let in_front = r#"[data-testid="command-terminal-running-chip"][data-front="true"]"#;
    expect(&panel.page.locator(in_front)).to_have_count(1);

    panel.mark("slot-1").click();
    expect(&panel.mark("slot-1")).to_have_attribute("data-front", "true");
    expect(&panel.mark("slot-2")).to_have_attribute("data-front", "false");
    // The terminals still lie side by side, and the keyboard is in that one.
    expect(&panel.expanded()).to_have_count(0);
    let with_keyboard = || {
        panel.page.evaluate(
            "() => document.activeElement?.closest('[data-command-slot]')?.getAttribute('data-command-slot') ?? null",
        )
    };
    poll(with_keyboard).timeout(STEP).to_be("slot-1");
}

fn marks_with_one_expanded() {
    let panel = Panel::open(2);
    let page = &panel.page;
    let expect_expanded = |slot: &str| {
        expect(&frame_of(page, slot)).to_have_attribute("data-expanded", "true");
    };
    panel.sessions(&["slot-1", "slot-2"]);
    terminal_of(page, "slot-1")
        .get_by_test_id("command-bar-expand")
        .click();
    expect_expanded("slot-1");
    panel.toggle().click();
    panel.expect_folded("true");

    expect(&page.get_by_test_id("command-terminal-running-chip")).to_have_count(2);
    expect(&panel.mark("slot-1")).to_have_attribute("data-front", "true");
    expect(&panel.mark("slot-2")).to_have_accessible_name("Command Terminal 2 (resting)");
    panel.expect_mark("slot-2", "agent-idle");

    panel.mark("slot-2").click();
    expect_expanded("slot-2");
    expect(&panel.mark("slot-2")).to_have_attribute("data-front", "true");

    // The strip has no room for a name, so the terminal comes to the front and takes it in its header.
    panel.mark("slot-1").right_click();
    expect(&page.get_by_test_id("command-terminal-row-menu")).to_be_visible();
    page.get_by_test_id("command-terminal-row-menu-rename")
        .click();
    expect_expanded("slot-1");
    expect(&terminal_of(page, "slot-1").get_by_test_id("command-bar-name-field")).to_be_focused();
    panel.expect_folded("true");
}

fn narrow_panel() {
    let panel = Panel::launch(WINDOW_FLOOR, &[]);
    // Another window saved this after this one had read its settings. The panel reads them again as it opens.
    panel.page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ commandTerminalRail: { width: 360, collapsed: false } });
        }",
    );
    open_terminals(&panel.page, 2);
    panel.page.press("Control+Shift+M");
    expect(&panel.page.get_by_test_id(PANEL)).to_have_attribute("data-maximized", "true");

    // Two terminals of the least width do not fit into this window, so the rail gives all it can.
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width <= 200.0 + TOLERANCE);
    assert!(panel.rail_width() >= 200.0 - TOLERANCE);
    assert_eq!(panel.saved_rail(), open_at(360.0));

    panel.page.set_viewport_size(WIDE.0, WIDE.1);
    poll(|| panel.rail_width())
        .timeout(STEP)
        .until(|width| *width > 358.0);
    expect_near(panel.rail_width(), 360.0, "the rail with room");
    assert_eq!(panel.saved_rail(), open_at(360.0));
}

fn short_panel() {
    let conversations: Vec<(String, String)> = (0..12)
        .map(|place| {
            (
                format!("conversation-{place}"),
                format!("Conversation {place}"),
            )
        })
        .collect();
    let panel = Panel::launch((1600, 620), &[&earlier(PROJECT, &conversations, 0)]);
    open_terminals(&panel.page, 4);
    let body = panel.page.get_by_test_id("command-terminal-rail-body");
    let search = panel.page.get_by_test_id("command-terminal-earlier-search");
    expect(&search).to_be_attached();
    let scrolls = body.evaluate("(element) => element.scrollHeight > element.clientHeight + 1");
    assert_eq!(scrolls, true);

    body.evaluate("(element) => { element.scrollTop = element.scrollHeight; }");
    expect(&search).to_be_in_viewport();
    let list = panel
        .page
        .get_by_test_id("command-terminal-earlier")
        .evaluate("(list) => list.clientHeight");
    // That is the height of two rows.
    assert!(list.as_f64().is_some_and(|height| height > 40.0), "{list}");
    expect(&panel.toggle()).to_be_in_viewport();
}

fn long_names() {
    let long = "Investigate the flaky window-edge drag tests on the starved CI runner and the seam settle points";
    let conversations =
        [("long", long), ("short", "Fix tests")].map(|(id, name)| (id.to_owned(), name.to_owned()));
    let panel = Panel::launch(WIDE, &[&earlier(PROJECT, &conversations, 0)]);
    open_terminals(&panel.page, 1);
    let row = |id: &str| {
        panel.page.locator(&format!(
            r#"[data-testid="command-terminal-earlier-row"][data-agent-session-id="{id}"]"#
        ))
    };
    expect(&row("long")).to_be_visible();
    expect(&row("short")).to_be_visible();
    row("long").hover();
    expect(&row("long")).to_have_accessible_description(long);
    row("short").hover();
    expect(&row("short")).to_have_accessible_description("");
}
