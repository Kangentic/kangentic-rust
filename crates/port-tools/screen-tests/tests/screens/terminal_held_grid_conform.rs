//! The core can keep a terminal at a size of its own, for example while a phone shows it too. The terminal then takes that size and picks
//! the largest letters that fit. If it kept its own size, the lines of the agent would be broken or cut off.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::expect::poll;
use crate::layout_change::read_terminal_trace;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "a held answer conforms the terminal to the held grid at a smaller font",
        takes_the_held_grid,
    ),
    (
        "a held answer conforms at the LARGEST font that fits, not the first one the linear proposal names",
        takes_the_largest_font,
    ),
    (
        "an accepted probe releases the hold and the terminal returns to its own fit",
        goes_back_to_its_own_fit,
    ),
    (
        "a held grid much smaller than the pane stays at the configured font, letterboxed",
        never_grows_its_letters,
    ),
    (
        "a refusal without a held grid conforms nothing",
        plain_refusal_changes_nothing,
    ),
    (
        "a second held grid the pane cannot show releases the hold instead of keeping the first",
        lets_go_of_what_it_cannot_show,
    ),
    (
        "a held grid that walks past the old budget of four steps is still taken",
        looks_far_enough_for_a_font,
    ),
]);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct Grid {
    cols: u32,
    rows: u32,
}

/// Wider than what the window shows by itself.
const HELD: Grid = Grid {
    cols: 154,
    rows: 37,
};
/// The size of the letters that the user has set, in pixels.
const FONT: f64 = 14.0;
/// The sizes that the terminal tries are this far apart.
const FONT_STEP: f64 = 0.25;

/// What the core answers when it refuses a size, and keeps this one if there is one.
fn refusal(held: Option<Grid>) -> Value {
    let mut answer = json!({ "colsChanged": false, "refused": true });
    if let Some(grid) = held {
        answer["held"] = json!(grid);
    }
    answer
}

/// The app with the core that answers so. `after` is one more seed.
#[track_caller]
fn launch(answer: &Value, after: String) -> Page {
    OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "description": "A terminal main holds at a grid",
            "worktree_path": "/mock/worktrees/held-grid",
            "branch_name": "feature/held-grid",
            "base_branch": "main",
        }),
        before: format!("window.__mockResizeResult = {answer};"),
        after,
        size: Some((1600, 1000)),
        ..OneAgent::default()
    }
    .launch()
}

#[track_caller]
fn answer_with(page: &Page, answer: &Value) {
    page.evaluate_with(
        "(answer) => { window.__mockResizeResult = answer; }",
        answer,
    );
}

fn terminal(page: &Page) -> Locator {
    page.locator(r#"[data-testid="task-detail-terminal-dim"] .xterm"#)
        .first()
}

#[track_caller]
fn open_window(page: &Page) {
    page.locator(&format!(r#"[data-task-id="{TASK}"]"#))
        .first()
        .click();
    terminal(page).wait_visible(15_000);
}

/// The window opens, and the terminal takes the size that the core holds.
#[track_caller]
fn open_held(held: Grid) -> Page {
    let page = launch(&refusal(Some(held)), String::new());
    open_window(&page);
    poll(|| read_grid(&page)).timeout(15_000).to_be(Some(held));
    page
}

#[track_caller]
fn read_grid(page: &Page) -> Option<Grid> {
    page.read(
        "(session) => window.__kangenticTerminalGrids().find((grid) => grid.sessionId === session) ?? null",
        SESSION,
    )
}

/// The size once the window around it has stopped moving: it was the same four times.
#[track_caller]
fn settled_grid(page: &Page) -> Grid {
    let mut previous = None;
    let mut times_unchanged = 0;
    let look_again = || {
        let grid = read_grid(page);
        let is_unchanged = grid.is_some() && grid == previous;
        times_unchanged = if is_unchanged { times_unchanged + 1 } else { 0 };
        previous = grid;
        times_unchanged
    };
    poll(look_again)
        .timeout(10_000)
        .pauses(&[100, 150, 200])
        .until(|times| *times >= 3);
    read_grid(page).expect("the terminal stays where it is")
}

/// What the terminal noted of this kind. `conform` is a held size that it took, `conform-declined` one that it could not take, and `unhold`
/// that it let go.
#[track_caller]
fn noted(page: &Page, event: &str) -> Vec<Value> {
    read_terminal_trace(page, 0, &[event])
        .into_iter()
        .filter(|one| one.session_id.as_deref() == Some(SESSION))
        .map(|one| one.detail)
        .collect()
}

/// The size of the letters that it took last. The first can be from a window that was still opening.
fn last_font(conforms: &[Value]) -> Option<f64> {
    conforms.last()?["fontSize"].as_f64()
}

/// In pixels: the room for letters inside the terminal, and one cell as it is drawn now.
#[derive(Deserialize)]
struct Pane {
    width: f64,
    height: f64,
    cell_width: f64,
    cell_height: f64,
}

#[track_caller]
fn measure(page: &Page) -> Pane {
    let measured = terminal(page).evaluate(
        "(xterm) => {
          const outer = getComputedStyle(xterm.parentElement);
          const inner = getComputedStyle(xterm);
          const viewport = xterm.querySelector('.xterm-viewport');
          const screen = xterm.querySelector('.xterm-screen').getBoundingClientRect();
          const [grid] = window.__kangenticTerminalGrids();
          const whole = (text) => parseInt(text, 10);
          return {
            width: whole(outer.width) - whole(inner.paddingLeft) - whole(inner.paddingRight)
              - (viewport.offsetWidth - viewport.clientWidth),
            height: whole(outer.height) - whole(inner.paddingTop) - whole(inner.paddingBottom),
            cell_width: screen.width / grid.cols,
            cell_height: screen.height / grid.rows,
          };
        }",
    );
    serde_json::from_value(measured).expect("the numbers of the terminal")
}

/// How wide and how high a cell is with letters of this size. A cell has whole pixels of the screen.
#[track_caller]
fn cell_at(page: &Page, font: f64) -> (f64, f64) {
    page.read(
        "async (size) => {
          const { fontFamily } = (await window.electronAPI.config.getGlobal()).terminal;
          const context = new OffscreenCanvas(16, 16).getContext('2d');
          context.font = `${size}px ${fontFamily}`;
          const letter = context.measureText('W');
          const height = letter.fontBoundingBoxAscent + letter.fontBoundingBoxDescent;
          const scale = window.devicePixelRatio;
          return [Math.floor(letter.width * scale) / scale, Math.ceil(height * scale) / scale];
        }",
        font,
    )
}

fn takes_the_held_grid() {
    let page = open_held(HELD);
    let conforms = noted(&page, "conform");
    assert!(!conforms.is_empty());
    let font = last_font(&conforms);
    assert!(font.is_some(), "{conforms:?}");
    assert!(font < Some(FONT), "{font:?}");
    assert!(font > Some(4.0), "{font:?}");
    // It asks the core for the size that it took, and that is no reason to let go of it.
    assert_eq!(noted(&page, "unhold").len(), 0);
}

/// Several sizes of letters have a cell of the same width. The smallest of them would leave rows empty that a larger one fills.
fn takes_the_largest_font() {
    let page = open_held(HELD);
    let font = last_font(&noted(&page, "conform")).expect("it took the held size");
    assert!(font < FONT, "{font}");

    let larger = font + FONT_STEP;
    let (width, height) = cell_at(&page, larger);
    let pane = measure(&page);
    let fits =
        f64::from(HELD.cols) * width <= pane.width && f64::from(HELD.rows) * height <= pane.height;
    assert!(
        larger > FONT || !fits,
        "it took {font} pixels, and {larger} fit too"
    );
}

fn goes_back_to_its_own_fit() {
    let page = open_held(HELD);
    // The core lets go. The terminal asks again when its window changes.
    answer_with(&page, &Value::Null);
    page.set_viewport_size(1500, 1000);
    poll(|| noted(&page, "unhold").len())
        .timeout(15_000)
        .until(|count| *count > 0);
    let has_another = || read_grid(&page).is_some_and(|grid| grid != HELD);
    poll(has_another).timeout(15_000).to_be(true);

    // From now on it fits itself into the window, as if nothing had been held.
    let conforms = noted(&page, "conform").len();
    let before = settled_grid(&page);
    page.set_viewport_size(1450, 1000);
    poll(|| read_grid(&page).map(|grid| grid.cols)).until(|cols| *cols != Some(before.cols));
    settled_grid(&page);
    assert_eq!(noted(&page, "conform").len(), conforms);
}

/// This one would fit with letters of several times the size. They would be larger than in the panel beside it.
fn never_grows_its_letters() {
    let page = open_held(Grid { cols: 60, rows: 12 });
    let conforms = noted(&page, "conform");
    assert!(!conforms.is_empty());
    assert_eq!(last_font(&conforms), Some(FONT));
}

fn plain_refusal_changes_nothing() {
    let page = launch(&refusal(None), String::new());
    open_window(&page);
    poll(|| read_grid(&page))
        .timeout(15_000)
        .until(Option::is_some);
    // It would take another size as soon as the answer comes. So wait until nothing moves.
    settled_grid(&page);
    assert_eq!(noted(&page, "conform").len(), 0);
    assert!(read_grid(&page).is_some_and(|grid| grid != HELD));
}

fn lets_go_of_what_it_cannot_show() {
    let page = open_held(HELD);
    assert!(!noted(&page, "conform").is_empty());

    // No window can show this one, however small the letters are.
    let too_big = Grid {
        cols: 4000,
        rows: 2000,
    };
    // Read before the core changes its mind: a question can be on its way already, and its answer may be the one that lets go.
    let before = noted(&page, "unhold").len();
    answer_with(&page, &refusal(Some(too_big)));
    // A larger window makes it ask. In a smaller one the first size might not fit any more, which would be another reason to let go.
    page.set_viewport_size(1900, 1000);
    poll(|| noted(&page, "unhold").len())
        .timeout(15_000)
        .until(|count| *count > before);

    let declined = noted(&page, "conform-declined");
    assert!(!declined.is_empty());
    assert_matches(&declined[declined.len() - 1], &json!(too_big));
}

const WALK_FAMILY: &str = r#"Consolas, "Courier New", monospace"#;

/// The size of letters at which the search for one that fits takes about seven steps, on the fonts of this computer.
///
/// A cell loses a pixel only when the letters are small enough, and how far away that is depends on the font.
#[track_caller]
fn size_with_a_long_walk() -> u8 {
    let page = Page::open(&Open::default());
    // The width of a cell for each quarter of a pixel, up to 20 pixels.
    let widths: Vec<u32> = page.read(
        "(family) => {
          const context = new OffscreenCanvas(16, 16).getContext('2d');
          return Array.from({ length: 81 }, (_, quarters) => {
            context.font = `${quarters / 4}px ${family}`;
            return Math.floor(context.measureText('W').width * window.devicePixelRatio);
          });
        }",
        WALK_FAMILY,
    );
    let width_at = |quarters: u8| widths[usize::from(quarters)];
    // From a quarter below the size, down to the first cell that is a pixel narrower. Four pixels are the least.
    let steps_from = |size: u8| {
        (16..size * 4)
            .rev()
            .take_while(|quarters| width_at(*quarters) >= width_at(size * 4))
            .count()
    };
    (10..=20)
        .min_by_key(|size| steps_from(*size).abs_diff(7) * 100 + usize::from(size.abs_diff(14)))
        .expect("there are sizes")
}

/// The terminal works out about how large the letters can be, and goes down from there in small steps until they fit. If it gives up too
/// early, it does not take the held size at all.
fn looks_far_enough_for_a_font() {
    set_timeout(45_000);
    let font = size_with_a_long_walk();
    let look = json!({ "fontFamily": WALK_FAMILY, "fontSize": font });
    let own_font = format!(
        "window.__mockPreConfigure((state) => {{ Object.assign(state.config.terminal, {look}); }});"
    );
    let page = launch(&refusal(None), own_font);
    open_window(&page);
    let own = settled_grid(&page);
    let first = measure(&page);
    assert_eq!(noted(&page, "conform").len(), 0);
    // By an event of the page, because a terminal with the keyboard takes the key itself.
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    terminal(&page).wait_detached(5_000);

    // One column more than the window shows by itself, so only the width counts.
    let held = Grid {
        cols: own.cols + 1,
        ..own
    };
    answer_with(&page, &refusal(Some(held)));
    open_window(&page);
    let what_it_did = || {
        if let Some(why) = noted(&page, "conform-declined").first() {
            return format!("declined {why}");
        }
        let is_taken = read_grid(&page) == Some(held);
        String::from(if is_taken { "taken" } else { "waiting" })
    };
    poll(what_it_did).timeout(10_000).to_be("taken");

    // The window is as large as it was, so this is still one column too many.
    let pane = measure(&page);
    assert!((pane.width - first.width).abs() <= 1.0, "{}", pane.width);
    assert!((pane.height - first.height).abs() <= 1.0, "{}", pane.height);

    // Where the search began: as if a cell became smaller just as its letters do.
    let conforms = noted(&page, "conform");
    assert!(!conforms.is_empty());
    let taken = last_font(&conforms).expect("it says which size it took");
    let across = pane.width / (f64::from(held.cols) * first.cell_width);
    let down = pane.height / (f64::from(held.rows) * first.cell_height);
    let font = f64::from(font);
    let began = ((font * across.min(down)) / FONT_STEP).floor() * FONT_STEP;
    let steps = ((began.min(font) - taken) / FONT_STEP).round();
    assert!(
        steps >= 4.0,
        "only {steps} steps from {began} down to {taken}, with {font} set"
    );
    assert!(steps < 12.0, "{steps}");

    // And it stays so.
    assert_eq!(noted(&page, "unhold").len(), 0);
    assert_eq!(noted(&page, "conform-declined").len(), 0);
    assert_eq!(read_grid(&page), Some(held));
}
