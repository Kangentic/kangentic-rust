//! The bars around the board in the smallest window the app can have. Beside a wide sidebar the bar over the board gets about half of the
//! room that its buttons want, so it hides their words step by step. Without this a word wraps to a second line, the search field is
//! squeezed to nothing, or a button leaves the window.
use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::app::{WINDOW_FLOOR, fill, open_app};
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::values::Soft;

pub const FILE: File = File::free(&[
    (
        "Chrome rows at the 964x600 floor > board toolbar survives the floor with the sidebar at its 400px default",
        board_beside_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > board toolbar survives the floor with the sidebar collapsed",
        board_without_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > backlog toolbar survives the floor with the sidebar at its 400px default",
        backlog_beside_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > backlog toolbar survives the floor with the sidebar collapsed",
        backlog_without_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > board toolbar survives the floor in ru with the sidebar at its 400px default",
        long_board_beside_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > board toolbar survives the floor in ru with the sidebar collapsed",
        long_board_without_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > backlog toolbar survives the floor in ru with the sidebar at its 400px default",
        long_backlog_beside_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > backlog toolbar survives the floor in ru with the sidebar collapsed",
        long_backlog_without_sidebar,
    ),
    (
        "Chrome rows at the 964x600 floor > a 1000+ item backlog keeps every digit of its count at the floor",
        long_count,
    ),
    (
        "Chrome rows at the 964x600 floor > the board toolbar holds at every width across the ladder",
        board_at_every_width,
    ),
    (
        "Chrome rows at the 964x600 floor > the backlog toolbar holds at every width across the ladder",
        backlog_at_every_width,
    ),
    (
        "Chrome rows at the 964x600 floor > the board toolbar holds at every width across the ladder in ru",
        long_board_at_every_width,
    ),
    (
        "Chrome rows at the 964x600 floor > the filter popover still opens over the board at the floor",
        filter_on_board,
    ),
    (
        "Chrome rows at the 964x600 floor > an active filter on the backlog keeps the search usable at the floor",
        filter_on_backlog,
    ),
    (
        "Chrome rows at the 964x600 floor > on the board, Command Terminal drops its word, then tightens beside a 400px panel and stays",
        command_terminal_on_board,
    ),
    (
        "Chrome rows at the 964x600 floor > on the backlog, Command Terminal drops its word, then tightens beside a 400px panel and stays",
        command_terminal_on_backlog,
    ),
    (
        "Chrome rows at the 964x600 floor > on the board, a toolbar control shows its name as a tip only while its label is hidden",
        tips_on_board,
    ),
    (
        "Chrome rows at the 964x600 floor > on the backlog, a toolbar control shows its name as a tip only while its label is hidden",
        tips_on_backlog,
    ),
    (
        "Chrome rows at the 964x600 floor > the status bar holds at the floor",
        status_bar,
    ),
    (
        "Chrome rows at the 964x600 floor > the title bar project name never reaches the right-hand icon cluster",
        title_bar,
    ),
]);

/// Wide enough for every word of the bar.
const WIDE: (u32, u32) = (1920, 900);
/// The language with the longest words in this bar. No Russian word stands here, so that a better translation breaks nothing.
const LONG: &str = "ru";
/// `TOOLTIP_DWELL_MS` of the app: how long the mouse rests on something before its tip comes.
const DWELL: f64 = 400.0;

/// What the search field has to keep. It is the only thing in the bar that gives way, so it pays for all that has no room. Each is some
/// pixels below what it has with the fonts of Windows, because those of Linux are wider.
const SEARCH_FLOOR: f64 = 102.0;
/// With a count of four digits in the backlog.
const SEARCH_FLOOR_LONG_COUNT: f64 = 90.0;
/// With a filter, whose count makes its button wider.
const SEARCH_FLOOR_FILTERED: f64 = 126.0;
const SEARCH_FLOOR_FILTERED_BACKLOG: f64 = 84.0;

/// The bar as the board or the backlog has it.
struct Bar {
    is_backlog: bool,
    /// The test ids of all in it, from left to right.
    controls: &'static [&'static str],
    /// Every word that shows when it has room.
    words: &'static [&'static str],
    /// The buttons whose tip is their name, and that name.
    named: &'static [(&'static str, &'static str)],
    /// The button that keeps its word the longest.
    last: &'static str,
}

const BOARD: Bar = Bar {
    is_backlog: false,
    controls: &[
        "view-toggle-group",
        "manage-labels-btn",
        "manage-priorities-btn",
        "board-search",
        "board-filter-btn",
        "column-manager-button",
        "board-command-terminal",
        "board-prompts-picker",
    ],
    words: &[
        "Board",
        "Backlog",
        "Labels",
        "Priorities",
        "Filter",
        "Column Manager",
        "Command Terminal",
    ],
    named: &[
        ("view-toggle-board", "Board"),
        ("view-toggle-backlog", "Backlog"),
        ("manage-labels-btn", "Labels"),
        ("manage-priorities-btn", "Priorities"),
        ("board-filter-btn", "Filter"),
        ("column-manager-button", "Column Manager"),
    ],
    last: "column-manager-button",
};

const BACKLOG: Bar = Bar {
    is_backlog: true,
    controls: &[
        "view-toggle-group",
        "manage-labels-btn",
        "manage-priorities-btn",
        "backlog-search",
        "backlog-filter-btn",
        "new-backlog-task-btn",
        "import-sources-btn",
        "board-command-terminal",
        "board-prompts-picker",
    ],
    words: &[
        "Board",
        "Backlog",
        "Labels",
        "Priorities",
        "Filter",
        "New Task",
        "Import Tasks",
        "Command Terminal",
    ],
    // Those of the switch between the two are looked at on the board.
    named: &[
        ("manage-labels-btn", "Labels"),
        ("manage-priorities-btn", "Priorities"),
        ("backlog-filter-btn", "Filter"),
        ("new-backlog-task-btn", "New Task"),
        ("import-sources-btn", "Import Tasks"),
    ],
    last: "new-backlog-task-btn",
};

/// The board in a wide window, in this language.
#[track_caller]
fn open_with(backlog_count: u32, language: &str) -> Page {
    let seed = fill(
        include_str!("seeds/toolbar_narrow_window.js"),
        &[
            ("LANGUAGE", language),
            ("BACKLOG_COUNT", &backlog_count.to_string()),
        ],
    );
    let how = Open {
        size: Some(WIDE),
        ..Open::default()
    };
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    poll(|| page.evaluate("() => document.documentElement.lang")).to_be(language);
    page
}

#[track_caller]
fn open() -> Page {
    open_with(3, "en")
}

#[track_caller]
fn to_smallest_window(page: &Page) {
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
}

/// Closes the sidebar, and waits until it has moved away. Until then the bar measures itself again and again.
#[track_caller]
fn close_sidebar(page: &Page) {
    page.get_by_test_id("sidebar-collapse-button").click();
    let sidebar = page.get_by_test_id("sidebar-area");
    expect(&sidebar).to_have_attribute("data-open", "false");
    poll(|| width_of(&sidebar)).until(|width| width.round() <= 1.0);
}

#[track_caller]
fn width_of(element: &Locator) -> f64 {
    let width = element.evaluate("(element) => element.getBoundingClientRect().width");
    width.as_f64().expect("a width")
}

/// Clicks until the backlog shows. A click that comes while the bar draws itself anew can go nowhere.
#[track_caller]
fn show_backlog(page: &Page) {
    until_it_passes(10_000, || {
        page.get_by_test_id("view-toggle-backlog").click();
        expect(&page.get_by_test_id("backlog-view"))
            .timeout(2_000)
            .to_be_visible();
    });
}

fn row(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle")
}

/// Where the bar and each control end, in whole pixels. What a parent cuts off still counts as visible, so to ask for that would prove
/// nothing.
#[derive(Deserialize)]
struct Ends {
    row: f64,
    controls: Vec<(String, f64)>,
}

impl Ends {
    #[track_caller]
    fn read(page: &Page, bar: &Bar) -> Self {
        page.read(
            r#"(ids) => {
              const row = document.querySelector('[data-testid="view-toggle"]');
              const padding = parseFloat(getComputedStyle(row).paddingRight) || 0;
              const controls = ids.map((id) => {
                const element = document.querySelector(`[data-testid="${id}"]`);
                if (!element) throw new Error(`there is no ${id}`);
                return [id, Math.round(element.getBoundingClientRect().right)];
              });
              return { row: Math.round(row.getBoundingClientRect().right - padding), controls };
            }"#,
            bar.controls,
        )
    }

    /// No control ends outside of the bar.
    #[track_caller]
    fn expect_inside(&self) {
        for (id, end) in &self.controls {
            assert!(*end <= self.row + 1.0, "{id}: {end}, the bar: {}", self.row);
        }
    }
}

/// The sidebar has a search field too, so this is the one inside the bar.
#[track_caller]
fn search_width(page: &Page) -> f64 {
    page.read(
        r#"() => {
          const input = document.querySelector('[data-testid="view-toggle"] input[type="text"]');
          return input ? Math.round(input.getBoundingClientRect().width) : 0;
        }"#,
        Value::Null,
    )
}

#[track_caller]
fn expect_search_of(page: &Page, floor: f64) {
    let width = search_width(page);
    assert!(width >= floor, "the search field has only {width} pixels");
}

/// The height of the highest control, once two looks agree. A word that wraps makes its button higher. The bar always has the same
/// height, so it would not show that.
#[track_caller]
fn highest(page: &Page) -> f64 {
    let mut before = None;
    let has_settled = || {
        let now: f64 = page.read(
            r#"() => {
              const { children } = document.querySelector('[data-testid="view-toggle"]');
              return Math.max(0, ...Array.from(children, (child) => child.getBoundingClientRect().height));
            }"#,
            Value::Null,
        );
        let is_same = before == Some(now);
        before = Some(now);
        is_same
    };
    poll(has_settled).timeout(10_000).to_be(true);
    before.expect("the bar has a height")
}

/// The words of each button, without the digits of a count. The switch stands for its two buttons, and a field for a text has none.
#[track_caller]
fn words_of_buttons(page: &Page, ids: &[&str]) -> Vec<(String, String)> {
    page.read(
        r#"(ids) => ids
          .flatMap((id) => (id === 'view-toggle-group' ? ['view-toggle-board', 'view-toggle-backlog'] : [id]))
          .map((id) => [id, document.querySelector(`[data-testid="${id}"]`)])
          .filter(([, element]) => element && element.tagName !== 'INPUT')
          .map(([id, element]) => [id, element.innerText.replace(/\d+/g, '').trim()])"#,
        ids,
    )
}

/// The bar in the wide window and then in the smallest one. No word wraps, the search field stays one, and nothing leaves the bar.
#[track_caller]
fn expect_to_survive(bar: &Bar, language: &str, has_sidebar: bool) {
    let page = open_with(3, language);
    if !has_sidebar {
        close_sidebar(&page);
    }
    if bar.is_backlog {
        show_backlog(&page);
    }

    // A bar that had lost its words for good would pass all that follows. So they are there first.
    let words = row(&page).inner_text();
    let is_english = language == "en";
    if is_english {
        for word in bar.words {
            assert!(words.contains(word), "no {word} in {words}");
        }
    } else {
        // Without its texts a language shows the English ones and says nothing.
        assert!(!words.contains("Column Manager"), "{words}");
        // The button for the prompts never has a word.
        let mut ids = bar.controls.to_vec();
        ids.retain(|id| *id != "board-prompts-picker");
        for (id, words) in words_of_buttons(&page, &ids) {
            assert_ne!(words, "", "{id} has no word");
        }
    }
    // With its count the switch is as wide as it gets.
    expect(&page.get_by_test_id("view-toggle-backlog-count")).to_have_text("3");
    if is_english {
        expect(&page.get_by_test_id("view-toggle-backlog"))
            .to_have_attribute("aria-label", "Backlog, 3 items");
    }

    let wide = highest(&page);
    assert!(wide > 0.0);
    to_smallest_window(&page);
    let narrow = highest(&page);
    assert!(
        (narrow - wide).abs() <= 1.0,
        "a word wrapped: a control has {narrow} pixels, and had {wide}"
    );
    expect_search_of(&page, SEARCH_FLOOR);
    Ends::read(&page, bar).expect_inside();
}

fn board_beside_sidebar() {
    expect_to_survive(&BOARD, "en", true);
}

fn board_without_sidebar() {
    expect_to_survive(&BOARD, "en", false);
}

fn backlog_beside_sidebar() {
    expect_to_survive(&BACKLOG, "en", true);
}

fn backlog_without_sidebar() {
    expect_to_survive(&BACKLOG, "en", false);
}

fn long_board_beside_sidebar() {
    expect_to_survive(&BOARD, LONG, true);
}

fn long_board_without_sidebar() {
    expect_to_survive(&BOARD, LONG, false);
}

fn long_backlog_beside_sidebar() {
    expect_to_survive(&BACKLOG, LONG, true);
}

fn long_backlog_without_sidebar() {
    expect_to_survive(&BACKLOG, LONG, false);
}

/// The count is never shortened to "1.2k", because the number is what it is for. The search field pays for the digits, down to a floor of
/// its own.
fn long_count() {
    let page = open_with(1204, "en");
    show_backlog(&page);
    let count = page.get_by_test_id("view-toggle-backlog-count");
    expect(&count).to_have_text("1204");
    let wide = highest(&page);
    to_smallest_window(&page);
    let narrow = highest(&page);
    assert!((narrow - wide).abs() <= 1.0, "{wide}, then {narrow}");

    let place = count.evaluate(
        r#"(count) => {
          const button = count.closest('[data-testid="view-toggle-backlog"]');
          return [count.scrollWidth > count.clientWidth, count.getBoundingClientRect().right, button.getBoundingClientRect().right];
        }"#,
    );
    let (is_cut, end, end_of_button): (bool, f64, f64) =
        serde_json::from_value(place).expect("the place of the count");
    assert!(!is_cut, "the count cuts off its own digits");
    assert!(end <= end_of_button + 0.5, "{end}, {end_of_button}");
    expect_search_of(&page, SEARCH_FLOOR_LONG_COUNT);
    Ends::read(&page, &BACKLOG).expect_inside();
}

/// Between the widest and the narrowest window there are steps, and one that is chosen badly breaks the bar only there. `widest` is past
/// the last step, which each language and each view has at another width.
#[track_caller]
fn expect_to_hold_at_every_width(bar: &Bar, language: &str, widest: u32) {
    let page = open_with(3, language);
    if bar.is_backlog {
        show_backlog(&page);
    }
    let usual = highest(&page);
    let mut broken = Vec::new();
    let mut steps = BTreeSet::new();
    for width in (WINDOW_FLOOR.0..=widest).step_by(25) {
        page.set_viewport_size(width, WINDOW_FLOOR.1);
        let height = highest(&page);
        if (height - usual).abs() > 1.0 {
            broken.push(format!(
                "{width}: a control has {height} pixels, not {usual}"
            ));
            continue;
        }
        let search = search_width(&page);
        if search < SEARCH_FLOOR {
            broken.push(format!("{width}: the search field has {search} pixels"));
        }
        steps.extend(row(&page).get_attribute("data-collapse-step"));
        let ends = Ends::read(&page, bar);
        for (id, end) in ends.controls {
            if end > ends.row + 1.0 {
                broken.push(format!(
                    "{width}: {id} ends at {end}, the bar at {}",
                    ends.row
                ));
            }
        }
    }
    assert!(broken.is_empty(), "{broken:#?}");
    // Both ends were there, so all steps were in between.
    assert!(steps.contains("0") && steps.contains("4"), "{steps:?}");
}

fn board_at_every_width() {
    expect_to_hold_at_every_width(&BOARD, "en", 1714);
}

fn backlog_at_every_width() {
    expect_to_hold_at_every_width(&BACKLOG, "en", 1864);
}

fn long_board_at_every_width() {
    expect_to_hold_at_every_width(&BOARD, LONG, 1864);
}

/// The list of the filter hangs in the bar and lies over the board below. Something of the board could cover it, or take its clicks.
fn filter_on_board() {
    let page = open();
    to_smallest_window(&page);
    let button = page.get_by_test_id("board-filter-btn");
    button.click();
    let list = page.get_by_test_id("board-filter-btn-popover");
    list.wait_visible(5_000);
    let place = list.evaluate(
        "(list) => {
          const { left, right, top, width, height } = list.getBoundingClientRect();
          const seen = document.elementFromPoint(Math.round(left + width / 2), Math.round(top + 20));
          return [Math.round(height), !!seen && list.contains(seen), Math.round(left), Math.round(right)];
        }",
    );
    let (height, is_on_top, left, right): (f64, bool, f64, f64) =
        serde_json::from_value(place).expect("the place of the list");
    assert!(height > 40.0, "{height}");
    assert!(is_on_top, "something covers the list");
    assert!(left >= 0.0, "{left}");
    assert!(right <= f64::from(WINDOW_FLOOR.0) + 1.0, "{right}");

    // It also works. The button has no word here, so the text that it gets is the count of its filters.
    list.locator("text=High").first().click();
    poll(|| button.inner_text()).to_be("1");

    // The button is wider then, so that the count is inside of it, and no higher than the one beside it.
    let [button, count, neighbor]: [[f64; 3]; 3] = page.read(
        r#"(ids) => ids.map((id) => {
          const { left, right, height } = document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
          return [left, right, height];
        })"#,
        ["board-filter-btn", "board-filter-btn-count", "manage-labels-btn"],
    );
    assert!(count[1] <= button[1] - 1.0, "{count:?} in {button:?}");
    assert!(count[0] >= button[0] + 1.0, "{count:?} in {button:?}");
    assert!(
        (button[2] - neighbor[2]).abs() <= 1.0,
        "{button:?} beside {neighbor:?}"
    );
    expect_search_of(&page, SEARCH_FLOOR_FILTERED);
}

/// The backlog has a button more than the board, so its search field has the least room of all.
fn filter_on_backlog() {
    let page = open();
    show_backlog(&page);
    to_smallest_window(&page);
    let button = page.get_by_test_id("backlog-filter-btn");
    button.click();
    page.get_by_test_id("backlog-filter-btn-popover")
        .locator("text=High")
        .first()
        .click();
    poll(|| button.inner_text()).to_be("1");
    expect_search_of(&page, SEARCH_FLOOR_FILTERED_BACKLOG);
    Ends::read(&page, &BACKLOG).expect_inside();
}

fn tip(page: &Page) -> Locator {
    page.locator("[data-tooltip]")
}

/// Takes the mouse away and waits until the tip is gone, so that nobody takes it for the next one.
#[track_caller]
fn leave(page: &Page) {
    page.mouse_move(0.0, 0.0);
    expect(&tip(page)).to_have_count(0);
}

/// Command Terminal and the button for the prompts beside it never leave the bar. Its tip says what the terminals do while its word shows,
/// so it is not among the names below.
#[track_caller]
fn expect_command_terminal_to_stay(bar: &Bar) {
    let page = open();
    if bar.is_backlog {
        show_backlog(&page);
    }
    let button = page.get_by_test_id("board-command-terminal");
    let both = page.get_by_test_id("board-command-terminal-group");
    let prompts = page.get_by_test_id("board-prompts-picker");
    expect(&button).to_contain_text("Command Terminal");
    expect(&button).to_have_accessible_description(pattern("^No terminals running", ""));

    to_smallest_window(&page);
    expect(&row(&page)).to_have_attribute("data-collapse-step", "4");
    poll(|| button.inner_text().trim().to_owned()).to_be("");
    expect(&button).to_be_visible();
    button.hover();
    expect(&tip(&page)).to_contain_text("Command Terminal");
    leave(&page);
    prompts.hover();
    expect(&tip(&page)).to_have_text("Prompts");
    leave(&page);
    let tight = width_of(&both);

    // Without the sidebar there is room again. The two get wider, and still have no word.
    close_sidebar(&page);
    poll(|| width_of(&both)).until(|width| *width > tight + 4.0);
    assert_eq!(button.inner_text().trim(), "");
    prompts.click();
    expect(&page.get_by_test_id("board-prompts-menu")).to_be_visible();
}

fn command_terminal_on_board() {
    expect_command_terminal_to_stay(&BOARD);
}

fn command_terminal_on_backlog() {
    expect_command_terminal_to_stay(&BACKLOG);
}

/// Lets this much time go by on the clock of the page, which is the one that its tips go by.
#[track_caller]
fn let_page_time_pass(page: &Page, milliseconds: f64) {
    let end = page.evaluate_with("(span) => performance.now() + span", milliseconds);
    page.wait_for_function("(end) => performance.now() >= end", end, 10_000);
}

/// A tip that repeats a word beside it says nothing. So a button has its name as a tip only while the bar hides the word. A screen reader
/// gets the name in both, so only the mouse can tell them apart.
#[track_caller]
fn expect_tips_only_without_words(page: &Page, bar: &Bar) {
    let mut soft = Soft::default();
    expect(&row(page)).to_have_attribute("data-collapse-step", "0");
    let words = row(page).inner_text();
    for (_, name) in bar.named {
        assert!(words.contains(name), "no {name} in {words}");
    }
    for (id, name) in bar.named {
        page.get_by_test_id(id).hover();
        // Nobody can wait for what must not come. So this looks once, when a tip would surely be there.
        let_page_time_pass(page, DWELL + 200.0);
        let count = tip(page).count();
        soft.check(|| assert_eq!(count, 0, "{id} has a tip beside its word {name}"));
        leave(page);
    }

    to_smallest_window(page);
    expect(&row(page)).to_have_attribute("data-collapse-step", "4");
    poll(|| page.get_by_test_id(bar.last).inner_text()).to_be("");
    for (id, name) in bar.named {
        page.get_by_test_id(id).hover();
        expect(&tip(page)).to_have_text(*name);
        leave(page);
    }
    soft.end();
}

fn tips_on_board() {
    // The mouse rests on one button after the other.
    set_timeout(45_000);
    let page = open();
    expect_tips_only_without_words(&page, &BOARD);
}

fn tips_on_backlog() {
    set_timeout(45_000);
    let page = open();
    show_backlog(&page);
    expect_tips_only_without_words(&page, &BACKLOG);
}

/// The bar at the bottom has nothing that gives way. It holds because it says little.
fn status_bar() {
    let page = open();
    let bar = page.get_by_test_id("app-status-bar");
    bar.wait_visible(10_000);
    // Its height, where its room ends, and where the last thing in it ends.
    let measure = || -> (f64, f64, f64) {
        let sizes = bar.evaluate(
            "(bar) => {
              const { height, right } = bar.getBoundingClientRect();
              const padding = parseFloat(getComputedStyle(bar).paddingRight) || 0;
              return [height, Math.round(right - padding), Math.round(bar.lastElementChild.getBoundingClientRect().right)];
            }",
        );
        serde_json::from_value(sizes).expect("three numbers")
    };
    let (wide, ..) = measure();
    to_smallest_window(&page);
    let (narrow, room, last) = measure();
    assert!((narrow - wide).abs() <= 1.0, "{wide}, then {narrow}");
    assert!(last <= room + 1.0, "{last}, and the room ends at {room}");
}

fn title_bar() {
    let page = open();
    to_smallest_window(&page);
    let name = page.get_by_test_id("titlebar-project-name");
    name.wait_visible(10_000);
    let (end_of_name, buttons): (f64, f64) = page.read(
        r#"() => {
          const place = (id) => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
          return [Math.round(place('titlebar-project-name').right), Math.round(place('titlebar-actions').left)];
        }"#,
        Value::Null,
    );
    assert!(
        end_of_name <= buttons + 1.0,
        "the name ends at {end_of_name}, and the buttons begin at {buttons}"
    );
}
