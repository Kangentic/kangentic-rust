//! A terminal fits into its place each time a task's window opens, also when somebody opens and closes it fast.
//!
//! A terminal that is wider than its place loses its last columns and gets a scrollbar, and it stays so until the window is resized by hand.
//! One that takes two widths as it opens makes the agent draw twice, and the user sees the picture jump. The panel and the window have
//! different widths, so each opening changes the size under an agent that is still drawing for the one before. Only a real terminal with an
//! agent that draws anew shows it.
use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::echoes::{
    Drawing, Echo, drawn_width, echoes, keep_echoes, settled_echoes, watch_window_widths,
    window_widths,
};
use crate::expect::poll;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[(
    "terminal fit invariant across rapid detail open/close > a terminal grid never renders wider than its viewport",
    fits_each_time,
)]);

const ROUNDS: usize = 8;
/// So short that the next change comes while the one before still settles.
const STAY: u64 = 150;

/// A terminal on the page, in whole pixels.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Terminal {
    is_in_window: bool,
    width: u32,
    place: u32,
}

fn terminals(page: &Page) -> Vec<Terminal> {
    page.read(
        "() => [...document.querySelectorAll('.xterm')].flatMap((terminal) => {
          const screen = terminal.querySelector('.xterm-screen');
          const viewport = terminal.querySelector('.xterm-viewport');
          if (!screen || !viewport) return [];
          return [{
            isInWindow: terminal.closest('#window-layer-root') !== null,
            width: Math.round(screen.getBoundingClientRect().width),
            place: viewport.clientWidth,
          }];
        })",
        Value::Null,
    )
}

/// Whether the window has a terminal, and no terminal is wider than its place.
fn all_fit(terminals: &[Terminal]) -> bool {
    terminals.iter().any(|terminal| terminal.is_in_window)
        && terminals
            .iter()
            .all(|terminal| terminal.width <= terminal.place)
}

/// Closes the task's window with its own button. The terminal then goes back to the panel.
#[track_caller]
fn close_window(page: &Page) {
    page.locator("#window-layer-root [data-testid=\"task-detail-close\"]")
        .first()
        .click();
    page.locator("#window-layer-root .xterm-screen")
        .first()
        .wait_detached(15_000);
}

fn fits_each_time() {
    set_timeout(150_000);
    let drawing = Drawing::start("terminal-fit-invariant", "80");
    let page = &drawing.desk.page;
    keep_echoes(page, &drawing.session);

    // With one width for both places nothing would change, and all below would hold of nothing.
    let panel = terminals(page);
    watch_window_widths(page);
    drawing.open_window();
    pause(500);
    let widths = window_widths(page);
    close_window(page);
    pause(300);
    let in_panel: BTreeSet<u32> = panel
        .iter()
        .filter(|terminal| !terminal.is_in_window)
        .map(|terminal| terminal.width)
        .collect();
    assert!(
        !in_panel.is_empty() && !widths.is_subset(&in_panel),
        "the window has the widths {widths:?} and the panel {panel:?}"
    );

    // The terminal is back in the panel, so the last size is the panel's.
    let before = settled_echoes(page, 15_000);
    let panel_size = before.last().expect("a size of the panel").size();

    let mut too_wide = Vec::new();
    let mut opened = Vec::new();
    for round in 1..=ROUNDS {
        watch_window_widths(page);
        drawing.open_window();
        pause(STAY);
        let shown = terminals(page);
        if !all_fit(&shown) {
            too_wide.push((round, shown));
        }
        opened.push(window_widths(page));
        close_window(page);
        pause(STAY);
    }

    // The agent has the size of the panel again. The rounds have to bring echoes, or the one from before would answer for them.
    poll(|| {
        let now = echoes(page);
        let is_new = now.len() > before.len();
        now.last().filter(|_| is_new).map(Echo::size)
    })
    .timeout(15_000)
    .pauses(&[250])
    .to_be(Some(panel_size));
    poll(|| drawn_width(page, &drawing.session))
        .timeout(15_000)
        .pauses(&[250])
        .to_be(Some(panel_size.0));

    assert!(
        opened.iter().all(|widths| !widths.is_empty()),
        "a window opened without a terminal of its own: {opened:?}"
    );
    assert!(
        too_wide.is_empty(),
        "a terminal is wider than its place, or the window has none: {too_wide:?}"
    );
    assert!(
        opened.iter().all(|widths| widths.len() <= 1),
        "a terminal took more than one width as its window opened: {opened:?}"
    );
}
