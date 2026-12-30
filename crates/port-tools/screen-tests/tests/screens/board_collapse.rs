//! Columns that are narrow while they are empty, and columns that the user folds to a strip. Without these a board of eight columns
//! does not fit, a strip takes no card or never opens again, or columns move under the mouse that have nothing to do with a drop.
use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::json;

use crate::app::{WINDOW, create_project, fill, launch_seeded, open_app, run_id};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Board columns: shrink and collapse > an empty column is narrower than one with a task, and keeps its whole name",
        empty_is_narrow,
    ),
    (
        "Board columns: shrink and collapse > every empty column is one width, and no header is cut short at it",
        empty_are_alike,
    ),
    (
        "Board columns: shrink and collapse > Collapse folds a column to a strip, and the strip expands it",
        fold_and_expand,
    ),
    (
        "Board columns: shrink and collapse > the column menu's Edit column opens the Column Manager on that column",
        edit_planning,
    ),
    (
        "Board columns: shrink and collapse > the Done column's menu opens the Column Manager on Done",
        edit_done,
    ),
    (
        "Board columns: shrink and collapse > a card dropped on a collapsed column lands in it and opens it",
        drop_on_strip,
    ),
    (
        "Board columns: shrink and collapse > a task that arrives without a drop leaves the column collapsed and raises its count",
        arrives_without_drop,
    ),
    (
        "Board columns: shrink and collapse > a strip takes the drop highlight at once, with no colour easing into its outline",
        highlight_at_once,
    ),
    (
        "Board columns: shrink and collapse > while one column folds, no other column leaves the span between its old and new width",
        others_stay_in_span,
    ),
    (
        "Board columns: filter, completed count and neighbouring strips > with the setting at its default, an empty column keeps the width of one with a task",
        no_shrink_by_default,
    ),
    (
        "Board columns: filter, completed count and neighbouring strips > a column whose cards are all filtered out keeps its width, and a truly empty one still shrinks",
        filtered_is_not_empty,
    ),
    (
        "Board columns: filter, completed count and neighbouring strips > a collapsed Done strip counts the completed tasks as well as the ones still in the column",
        done_strip_counts,
    ),
    (
        "Board columns: filter, completed count and neighbouring strips > with two strips side by side, a card dropped on the second lands there and opens it",
        second_of_two_strips,
    ),
    (
        "Board columns: a drop that empties one column and fills another > the columns hold still while the card is in the air, and only the two that changed move after the drop",
        only_two_move,
    ),
    (
        "Board columns: Fill > fits a board that the same columns at Narrow would not, with even gutters",
        fill_fits,
    ),
]);

/// How wide a column is at the Column width Narrow: the `minPx` that `laneWidthRange` gives for it.
const NARROW: f64 = 240.0;
/// How narrow a column gets at Fill before the board scrolls: `FILL_FLOOR_PX`.
const FILL_FLOOR: f64 = 200.0;
/// Parts of a pixel come and go while widths move.
const TOLERANCE: f64 = 2.0;

/// The page that the first group shares: a new project, with Shrink empty columns on. Its cases leave cards and strips behind, and
/// each brings the columns it needs into the shape it needs.
#[track_caller]
fn shared_board() -> Page {
    let page = launch_seeded(include_str!("seeds/board_collapse_shrink.js"));
    create_project(&page, &format!("Collapse Test {}", run_id()));
    page
}

/// A board that a case has for itself.
struct Start {
    size: (u32, u32),
    /// Settings, as code of the page.
    config: &'static str,
    /// Titles, each with its column.
    cards: &'static [(&'static str, &'static str)],
    archived: u32,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            size: WINDOW,
            config: "{ shrinkEmptyColumns: true }",
            cards: &[],
            archived: 0,
        }
    }
}

#[track_caller]
fn open_seeded(start: &Start) -> Page {
    let seed = fill(
        include_str!("seeds/board_collapse.js"),
        &[
            ("CONFIG", start.config),
            ("CARDS", &json!(start.cards).to_string()),
            ("ARCHIVED", &start.archived.to_string()),
        ],
    );
    let how = Open {
        size: Some(start.size),
        ..Open::default()
    };
    let page = open_app(&how, &[&seed]);
    page.locator("[data-lane-wrapper]")
        .first()
        .wait_visible(15_000);
    page
}

fn lane(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="swimlane"][data-swimlane-name="{name}"]"#
    ))
}

/// The column while it is folded.
fn strip(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="swimlane"][data-swimlane-name="{name}"][data-collapsed]"#
    ))
}

/// The box around a column, which has its width.
fn wrapper(page: &Page, name: &str) -> Locator {
    page.locator("[data-lane-wrapper]")
        .having(&lane(page, name))
}

fn shrunk(page: &Page) -> Locator {
    page.locator(r#"[data-lane-wrapper][data-lane-shape="shrunk"]"#)
}

#[track_caller]
fn width_of(page: &Page, name: &str) -> f64 {
    wrapper(page, name).bounding_box().width
}

/// The least and the most of some widths.
fn span(widths: impl Iterator<Item = f64>) -> (f64, f64) {
    widths.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), width| {
        (low.min(width), high.max(width))
    })
}

/// Waits until no column is on its way to another width.
#[track_caller]
fn widths_settled(page: &Page) {
    page.evaluate(
        "async () => {
          const running = Array.from(document.querySelectorAll('[data-lane-wrapper]'))
            .flatMap((wrapper) => wrapper.getAnimations({ subtree: true }));
          await Promise.all(running.map((animation) => animation.finished.catch(() => undefined)));
        }",
    );
}

/// Makes a task and waits for its card.
#[track_caller]
fn add_card(page: &Page, title: &str) {
    create_task(page, title, "");
    lane(page, "To Do")
        .locator(&format!("text={title}"))
        .wait_visible(5_000);
}

#[track_caller]
fn collapse_from_menu(page: &Page, name: &str) {
    lane(page, name).get_by_test_id("column-menu-btn").click();
    page.get_by_test_id("column-menu-collapse").click();
}

/// Folds a column, unless it is a strip already.
#[track_caller]
fn collapse(page: &Page, name: &str) {
    if strip(page, name).count() == 0 {
        collapse_from_menu(page, name);
        expect(&strip(page, name)).to_be_visible();
    }
    widths_settled(page);
}

/// Opens a column from its strip, unless it is open already.
#[track_caller]
fn expand(page: &Page, name: &str) {
    if strip(page, name).count() > 0 {
        strip(page, name).click();
        expect(&strip(page, name)).to_have_count(0);
    }
    widths_settled(page);
}

/// Takes a card out of its column and holds it over another one, whatever shape that has.
#[track_caller]
fn drag_over(page: &Page, from: &str, title: &str, target: &Locator) {
    let card = lane(page, from).locator(&format!("text={title}")).first();
    card.wait_visible(5_000);
    let (x, y) = card.bounding_box().middle();
    let target = target.bounding_box();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 10.0, y, 3);
    page.locator(".drag-overlay")
        .having_text(title)
        .wait_visible(3_000);
    page.mouse_move_in(target.middle().0, target.y + 120.0, 30);
}

fn empty_is_narrow() {
    let page = shared(shared_board);
    let title = format!("Fits {}", run_id());
    create_task(&page, &title, "");
    expect(&lane(&page, "To Do").locator(&format!("text={title}"))).to_be_visible();

    expect(&wrapper(&page, "To Do")).to_have_attribute("data-lane-shape", "shared");
    expect(&wrapper(&page, "Planning")).to_have_attribute("data-lane-shape", "shrunk");
    widths_settled(&page);
    let (empty, full) = (width_of(&page, "Planning"), width_of(&page, "To Do"));
    assert!(empty < full, "{empty} pixels against {full}");

    let is_cut_short = lane(&page, "Planning")
        .locator(r#"[data-testid="swimlane-header"] span.truncate"#)
        .first()
        .evaluate("(node) => node.scrollWidth > node.clientWidth + 1");
    assert_eq!(is_cut_short, false, "the name does not fit");
}

/// Columns of many widths side by side are hard to aim at, so all empty ones are as wide as the widest header.
fn empty_are_alike() {
    let page = shared(shared_board);
    poll(|| shrunk(&page).count()).until(|count| *count > 1);
    widths_settled(&page);
    let widths: Vec<f64> = page.read(
        r#"() => Array.from(
          document.querySelectorAll('[data-lane-wrapper][data-lane-shape="shrunk"]'),
          (wrapper) => wrapper.getBoundingClientRect().width,
        )"#,
        (),
    );
    let (low, high) = span(widths.iter().copied());
    assert!(high - low < 1.0, "they are {widths:?} pixels wide");

    let is_any_cut_short = shrunk(&page)
        .locator(r#"[data-testid="swimlane-header"] span.truncate"#)
        .evaluate_all("(names) => names.some((node) => node.scrollWidth > node.clientWidth + 1)");
    assert_eq!(is_any_cut_short, false, "a name does not fit");
}

fn fold_and_expand() {
    let page = shared(shared_board);
    expand(&page, "To Do");
    add_card(&page, &format!("Folds {}", run_id()));
    widths_settled(&page);
    let open_width = width_of(&page, "To Do");

    collapse_from_menu(&page, "To Do");
    let strip = strip(&page, "To Do");
    expect(&strip).to_be_visible();
    expect(&wrapper(&page, "To Do")).to_have_attribute("data-lane-shape", "collapsed");
    // It says which column it is and how many tasks it has, and hides its cards.
    expect(&strip).to_have_accessible_name(pattern(r"Expand To Do column, \d+ tasks?", ""));
    expect(&strip.locator("[data-task-id]")).to_have_count(0);
    poll(|| width_of(&page, "To Do")).until(|width| *width < open_width / 2.0);
    // A click on the header opens the Column Manager, and the menu lies in the header.
    expect(&page.get_by_test_id("board-manager-tab")).to_have_count(0);

    strip.click();
    expect(&strip).to_have_count(0);
    expect(&wrapper(&page, "To Do")).to_have_attribute("data-lane-shape", "shared");
    expect(&lane(&page, "To Do").locator("[data-task-id]").first()).to_be_visible();
}

/// Chooses Edit column in the menu of a column, and closes the Column Manager again.
#[track_caller]
fn check_edit_column(name: &str) {
    let page = shared(shared_board);
    expand(&page, name);
    lane(&page, name).get_by_test_id("column-menu-btn").click();
    page.get_by_test_id("column-menu-edit").click();

    let tab = page.locator(&format!(
        r#"[data-testid="board-manager-tab"][data-tab-name="{name}"]"#
    ));
    expect(&tab).to_have_attribute("aria-selected", "true");
    expect(&page.get_by_test_id("column-menu")).to_have_count(0);

    page.locator(r#"[data-testid="board-manager-dialog"] button[aria-label="Close"]"#)
        .click();
    expect(&tab).to_have_count(0);
}

fn edit_planning() {
    check_edit_column("Planning");
}

/// Done is drawn by a part of its own, which has the menu a second time.
fn edit_done() {
    check_edit_column("Done");
}

fn drop_on_strip() {
    let page = shared(shared_board);
    expand(&page, "To Do");
    let title = format!("Dropped {}", run_id());
    add_card(&page, &title);
    collapse(&page, "Planning");

    let strip = strip(&page, "Planning");
    drag_over(&page, "To Do", &title, &strip);
    // Under the card it lights up and stays a strip.
    expect(&strip).to_have_class(pattern("drop-highlight", ""));
    expect(&wrapper(&page, "Planning")).to_have_attribute("data-lane-shape", "collapsed");
    page.mouse_up();

    expect(&strip).to_have_count(0);
    expect(&lane(&page, "Planning").locator(&format!("text={title}"))).to_be_visible();
}

fn arrives_without_drop() {
    let page = shared(shared_board);
    expand(&page, "To Do");
    let title = format!("Pushed {}", run_id());
    add_card(&page, &title);
    collapse(&page, "Executing");
    let strip = strip(&page, "Executing");
    let count = strip.get_by_test_id("swimlane-task-count");
    let before = count.inner_text();

    // An agent moves it: the core writes that down and then tells the board.
    page.evaluate_with(
        "async (title) => {
          const core = window.electronAPI;
          const project = await core.projects.getCurrent();
          const task = (await core.tasks.list()).find((one) => one.title === title);
          const target = (await core.swimlanes.list()).find((one) => one.name === 'Executing');
          if (!project || !task || !target) throw new Error('the project, the task or the column is not there');
          await core.tasks.move({ taskId: task.id, targetSwimlaneId: target.id, targetPosition: 0 }, project.id);
          window.__mockFireTaskUpdatedByAgent(task.id, task.title, project.id);
        }",
        &title,
    );

    expect(&lane(&page, "To Do").locator(&format!("text={title}"))).to_have_count(0);
    expect(&strip).to_be_visible();
    expect(&count).not().to_have_text(&before);
}

/// A drag puts the class right onto the element. An element without an outline has the color of its text there, so a strip that
/// eases its colors first flashes white.
fn highlight_at_once() {
    let page = shared(shared_board);
    collapse(&page, "Executing");
    let colors = strip(&page, "Executing").evaluate(
        "async (element) => {
          element.classList.add('drop-highlight');
          const atOnce = getComputedStyle(element).outlineColor;
          await new Promise((resolve) => setTimeout(resolve, 400));
          const settled = getComputedStyle(element).outlineColor;
          element.classList.remove('drop-highlight');
          return { atOnce, settled, text: getComputedStyle(element).color };
        }",
    );
    assert_eq!(colors["atOnce"], colors["settled"]);
    assert_ne!(
        colors["settled"], colors["text"],
        "this is also the color without an outline, so the test sees nothing"
    );
    expand(&page, "Executing");
}

/// The widths of all columns in each frame while one of them folds.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Folding {
    /// The column that folds.
    target_index: i64,
    before: Vec<f64>,
    after: Vec<f64>,
    frames: Vec<Vec<f64>>,
}

/// A column that remembers a wrong width, such as 0, eases in from there, and the whole board is squashed to the left.
fn others_stay_in_span() {
    let page = shared(shared_board);
    expand(&page, "To Do");
    expand(&page, "Planning");
    expand(&page, "Executing");
    add_card(&page, &format!("Watches {}", run_id()));
    widths_settled(&page);
    lane(&page, "To Do")
        .get_by_test_id("column-menu-btn")
        .click();
    expect(&page.get_by_test_id("column-menu-collapse")).to_be_visible();

    let seen: Folding = page.read(
        r#"async () => {
          const wrappers = Array.from(document.querySelectorAll('[data-lane-wrapper]'));
          const widths = () => wrappers.map((wrapper) => wrapper.getBoundingClientRect().width);
          const target = document.querySelector('[data-testid="swimlane"][data-swimlane-name="To Do"]');
          const targetIndex = wrappers.findIndex((wrapper) => target !== null && wrapper.contains(target));
          const before = widths();
          document.querySelector('[data-testid="column-menu-collapse"]')?.click();
          const frames = [];
          for (;;) {
            frames.push(widths());
            await new Promise((resolve) => requestAnimationFrame(resolve));
            const running = wrappers.flatMap((wrapper) => wrapper.getAnimations({ subtree: true }));
            if (frames.length > 2 && running.length === 0) break;
            if (frames.length > 600) break;
          }
          return { targetIndex, before, after: widths(), frames };
        }"#,
        (),
    );

    assert!(seen.target_index >= 0, "To Do is in none of the boxes");
    assert!(seen.frames.len() > 2, "{} frames", seen.frames.len());
    for (index, before) in seen.before.iter().enumerate() {
        if i64::try_from(index) == Ok(seen.target_index) {
            continue;
        }
        let after = seen.after[index];
        let low = before.min(after) - TOLERANCE;
        let high = before.max(after) + TOLERANCE;
        for frame in &seen.frames {
            let width = frame[index];
            assert!(width >= low, "column {index} mid-motion: {width} < {low}");
            assert!(width <= high, "column {index} mid-motion: {width} > {high}");
        }
    }
    expand(&page, "To Do");
}

/// Agents move cards by themselves. A column that changes its width each time it empties or fills would shift the row under the
/// user, so that has to be asked for.
fn no_shrink_by_default() {
    let page = open_seeded(&Start {
        config: "{}",
        cards: &[("Alpha work", "To Do")],
        ..Start::default()
    });
    expect(&lane(&page, "To Do").get_by_text("Alpha work")).to_be_visible();

    expect(&wrapper(&page, "Planning")).to_have_attribute("data-lane-shape", "shared");
    expect(&shrunk(&page)).to_have_count(0);
    let (full, empty) = (width_of(&page, "To Do"), width_of(&page, "Planning"));
    assert!((empty - full).abs() < 1.0, "{empty} pixels against {full}");
}

fn filtered_is_not_empty() {
    let page = open_seeded(&Start {
        cards: &[("Alpha work", "To Do"), ("Beta work", "Planning")],
        ..Start::default()
    });
    expect(&lane(&page, "Planning").get_by_text("Beta work")).to_be_visible();
    expect(&wrapper(&page, "Planning")).to_have_attribute("data-lane-shape", "shared");
    expect(&wrapper(&page, "Executing")).to_have_attribute("data-lane-shape", "shrunk");

    page.get_by_test_id("board-search").fill("Alpha");
    expect(&lane(&page, "Planning").get_by_text("Beta work")).to_have_count(0);
    expect(&lane(&page, "To Do").get_by_text("Alpha work")).to_be_visible();

    // Its card is only hidden.
    expect(&wrapper(&page, "Planning")).to_have_attribute("data-lane-shape", "shared");
    expect(&wrapper(&page, "Executing")).to_have_attribute("data-lane-shape", "shrunk");
}

#[track_caller]
fn number_in(element: &Locator) -> u32 {
    let text = element.inner_text();
    let Ok(number) = text.trim().parse() else {
        panic!("{text:?} is no number");
    };
    number
}

fn done_strip_counts() {
    let page = open_seeded(&Start {
        cards: &[("Live done", "Done")],
        archived: 2,
        ..Start::default()
    });
    let done = lane(&page, "Done");
    expect(&done.get_by_text("Live done")).to_be_visible();

    // The open column has its own cards in the header, and the archive beside "Completed".
    let in_column = number_in(&done.get_by_test_id("swimlane-task-count"));
    let archive = done.get_by_test_id("view-all-completed-count");
    expect(&archive).to_be_visible();
    let completed = number_in(&archive);
    assert_eq!(in_column, 1);
    assert_eq!(completed, 2);

    collapse_from_menu(&page, "Done");
    let strip = strip(&page, "Done");
    expect(&strip).to_be_visible();
    expect(&strip.get_by_test_id("swimlane-task-count"))
        .to_have_text((in_column + completed).to_string());
    expect(&strip).to_have_accessible_name("Expand Done column, 3 tasks");
}

fn second_of_two_strips() {
    let page = open_seeded(&Start {
        cards: &[("Mover card", "To Do")],
        ..Start::default()
    });
    for name in ["Planning", "Executing"] {
        collapse_from_menu(&page, name);
        expect(&strip(&page, name)).to_be_visible();
    }
    widths_settled(&page);

    let first = strip(&page, "Planning");
    let second = strip(&page, "Executing");
    drag_over(&page, "To Do", "Mover card", &second);
    expect(&second).to_have_class(pattern("drop-highlight", ""));
    expect(&first)
        .not()
        .to_have_class(pattern("drop-highlight", ""));
    page.mouse_up();

    expect(&second).to_have_count(0);
    expect(&lane(&page, "Executing").get_by_text("Mover card")).to_be_visible();
    // Nothing fell into the first one, and it stays a strip.
    expect(&first).to_be_visible();
    expect(&first.get_by_test_id("swimlane-task-count")).to_have_text("0");
}

/// The width of each column in one frame, by its name.
#[derive(Deserialize)]
struct Frame {
    /// `air` while the card is dragged, and `dropped` after it.
    phase: String,
    widths: BTreeMap<String, f64>,
}

/// Empty columns once took the width of the widest header among the empty ones. So a drop that changed which are empty moved columns
/// it had nothing to do with.
fn only_two_move() {
    let page = open_seeded(&Start {
        cards: &[("Lone card", "Planning"), ("Stays put", "To Do")],
        ..Start::default()
    });
    expect(&lane(&page, "Planning").locator("text=Lone card")).to_be_visible();
    expect(&shrunk(&page).first()).to_be_visible();
    // A board that has just come changes its widths without easing.
    page.wait_for_function("() => performance.now() > 2500", (), 15_000);

    page.evaluate(
        "() => {
          window.__laneFrames = [];
          window.__lanePhase = 'air';
          const sample = () => {
            const widths = {};
            document.querySelectorAll('[data-lane-wrapper]').forEach((wrapper) => {
              const name = wrapper.querySelector('[data-swimlane-name]')?.getAttribute('data-swimlane-name');
              if (name) widths[name] = wrapper.getBoundingClientRect().width;
            });
            window.__laneFrames.push({ phase: window.__lanePhase, widths });
            window.__laneSampler = requestAnimationFrame(sample);
          };
          sample();
        }",
    );

    let review = lane(&page, "Code Review");
    drag_over(&page, "Planning", "Lone card", &review);
    expect(&review).to_have_class(pattern("drop-highlight", ""));

    page.evaluate("() => { window.__lanePhase = 'dropped'; }");
    page.mouse_up();
    expect(&review.locator("text=Lone card")).to_be_visible();
    expect(&wrapper(&page, "Planning")).to_have_attribute("data-lane-shape", "shrunk");

    // Until nothing has moved for some frames.
    let frames: Vec<Frame> = page.read(
        "async () => {
          for (let quiet = 0; quiet < 5;) {
            await new Promise((resolve) => requestAnimationFrame(resolve));
            const running = Array.from(document.querySelectorAll('[data-lane-wrapper]'))
              .flatMap((wrapper) => wrapper.getAnimations({ subtree: true }));
            quiet = running.length === 0 ? quiet + 1 : 0;
          }
          cancelAnimationFrame(window.__laneSampler);
          return window.__laneFrames;
        }",
        (),
    );

    let in_phase = |phase: &'static str| frames.iter().filter(move |frame| frame.phase == phase);
    let dropped = in_phase("dropped").count();
    assert!(dropped > 3, "only {dropped} frames after the drop");

    let first = frames.first().expect("a frame was kept");
    let last = frames.last().expect("a frame was kept");
    for (name, before) in &first.widths {
        let (low, high) = span(in_phase("air").map(|frame| frame.widths[name]));
        assert!(
            high - low < TOLERANCE,
            "{name} while the card is in the air: {low} to {high}"
        );

        let (low, high) = span(in_phase("dropped").map(|frame| frame.widths[name]));
        let after = last.widths[name];
        if name == "Planning" || name == "Code Review" {
            // The two that changed go from the width they had to the one they get.
            assert!(
                (after - before).abs() > TOLERANCE,
                "{name} changes width: {before} to {after}"
            );
            assert!(
                low >= before.min(after) - TOLERANCE,
                "{name} after the drop: {low}, on its way from {before} to {after}"
            );
            assert!(
                high <= before.max(after) + TOLERANCE,
                "{name} after the drop: {high}, on its way from {before} to {after}"
            );
        } else {
            assert!(
                high - low < TOLERANCE,
                "{name} after the drop: {low} to {high}"
            );
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    columns: f64,
    widths: Vec<f64>,
    row_width: f64,
    scrolls: bool,
    gap: f64,
    left_gutter: f64,
    right_gutter: f64,
}

/// Fill is there to fit the columns to the window. With a floor that is too wide it stops just when it is needed, and the board
/// scrolls.
fn fill_fits() {
    // With the sidebar, the row is narrower than the columns need at Narrow and wider than they need at the floor of Fill.
    let page = open_seeded(&Start {
        size: (2000, 900),
        config: "{ columnWidth: 'fill', shrinkEmptyColumns: false }",
        ..Start::default()
    });
    let seen: Row = page.read(
        "() => {
          const wrappers = Array.from(document.querySelectorAll('[data-lane-wrapper]'));
          const row = wrappers[0].parentElement;
          const scroller = row.parentElement;
          const box = scroller.getBoundingClientRect();
          const first = wrappers[0].getBoundingClientRect();
          const last = wrappers[wrappers.length - 1].getBoundingClientRect();
          return {
            columns: wrappers.length,
            widths: wrappers.map((wrapper) => wrapper.getBoundingClientRect().width),
            rowWidth: row.clientWidth,
            scrolls: scroller.scrollWidth > scroller.clientWidth + 1,
            gap: Number.parseFloat(getComputedStyle(row).columnGap) || 0,
            leftGutter: first.left - box.left,
            rightGutter: box.right - last.right,
          };
        }",
        (),
    );

    // Otherwise the window has the wrong size for this test.
    let gaps = (seen.columns - 1.0) * seen.gap;
    let row = seen.row_width;
    let at_narrow = seen.columns * NARROW + gaps;
    let at_floor = seen.columns * FILL_FLOOR + gaps;
    assert!(at_narrow > row, "Narrow needs {at_narrow} of {row} pixels");
    assert!(at_floor < row, "Fill needs {at_floor} of {row} pixels");

    assert!(!seen.scrolls, "the board scrolls");
    let (low, high) = span(seen.widths.iter().copied());
    assert!(high - low < 1.0, "the columns are {low} to {high} wide");
    let (left, right) = (seen.left_gutter, seen.right_gutter);
    assert!(
        (left - right).abs() < 3.0,
        "{left} pixels on the left and {right} on the right"
    );
}
