//! The columns of the backlog table and the menu of a row. Without this a long name or many labels push the other columns away, a
//! narrow window takes the titles, or the menu of one row changes others.
//!
//! Places are compared with those of other elements, with a pixel to spare, because fonts differ between computers.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW_FLOOR, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[("backlog table columns", columns)]);

/// The titles of the seed, or the start of them.
const SPRING: &str = "Filed in spring";
const VENDOR: &str = "Waiting on a vendor";
const NEWEST: &str = "Edited two hours ago";
/// The labels of the first row that have no room.
const FOLDED: &str = "multi-agent, agent-adapter";
const LONG_LABEL: &str = "infrastructure-and-self-hosting-follow-ups";

#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some((1440, 760)),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/backlog_list_columns.js")]);
    page.get_by_test_id("view-toggle-backlog").click();
    rows(&page).first().wait_visible(15_000);
    page
}

/// One page for all parts, in the order in which they leave it for the next one.
fn columns() {
    set_timeout(30_000);
    let page = open();
    meters_fit(&page);
    labels_fold(&page);
    label_tips(&page);
    row_heights(&page);
    empty_meter(&page);
    menu_under_its_button(&page);
    second_click_closes(&page);
    menu_by_keys(&page);
    sorts_by_updated(&page);
    drag_changes_updated(&page);
    created_in_the_tip(&page);
    meters_in_the_popover(&page);
    most_levels(&page);
    menu_wraps(&page);
    menu_of_one_row(&page);
    move_to_a_column(&page);
    narrow_window(&page);
    menu_opens_above(&page);
}

fn rows(page: &Page) -> Locator {
    page.get_by_test_id("backlog-task-row")
}

fn row(page: &Page, title: &str) -> Locator {
    rows(page).having_text(title)
}

fn checkbox(row: &Locator) -> Locator {
    row.get_by_test_id("backlog-task-checkbox")
}

fn menu_button(row: &Locator) -> Locator {
    row.get_by_test_id("backlog-row-menu-btn")
}

fn menu(page: &Page) -> Locator {
    page.get_by_test_id("backlog-row-menu")
}

fn updated_of(page: &Page, title: &str) -> Locator {
    row(page, title).get_by_test_id("backlog-updated")
}

fn tip(page: &Page) -> Locator {
    page.locator("[data-tooltip]")
}

fn color_buttons(page: &Page) -> Locator {
    page.get_by_role(&Role::named("button", "Change color"))
}

fn title_header(page: &Page) -> Locator {
    page.locator(r#"th[data-column-key="title"]"#)
}

/// How far the numbers lie apart.
fn spread(numbers: &[f64]) -> f64 {
    let highest = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let lowest = numbers.iter().copied().fold(f64::INFINITY, f64::min);
    highest - lowest
}

/// Waits until the rows have these titles, in this order.
#[track_caller]
fn expect_order(page: &Page, wanted: [&str; 3]) {
    let texts = || -> Vec<String> {
        let texts = rows(page).evaluate_all(
            r"(rows) => rows.map((row) => row.textContent.replace(/\s+/g, ' ').trim())",
        );
        serde_json::from_value(texts).expect("the text of each row")
    };
    poll(texts).until(|seen| {
        let mut left = seen.iter();
        wanted
            .iter()
            .all(|wanted| left.any(|text| text.contains(*wanted)))
    });
}

/// The longest name of a level is one that a user typed.
#[track_caller]
fn meters_fit(page: &Page) {
    let (rights, title_left): (Vec<f64>, f64) = page.read(
        r#"() => {
          const pills = document.querySelectorAll('[data-testid="backlog-task-row"] [data-testid="priority-pill"]');
          const title = document.querySelector('th[data-column-key="title"]');
          return [
            [...pills].map((pill) => pill.getBoundingClientRect().right),
            title ? title.getBoundingClientRect().left : 0,
          ];
        }"#,
        (),
    );
    assert_eq!(rights.len(), 3);
    for right in rights {
        assert!(
            right <= title_left + 1.0,
            "a meter ends at {right}, and Title begins at {title_left}"
        );
    }
}

#[derive(Deserialize)]
struct Labels {
    right: f64,
    tops: Vec<f64>,
    rights: Vec<f64>,
}

#[track_caller]
fn labels_fold(page: &Page) {
    let (heights, cells): (Vec<f64>, Vec<Labels>) = page.read(
        r#"() => {
          const boxes = (elements) => [...elements].map((element) => element.getBoundingClientRect());
          const cells = [...document.querySelectorAll('[data-testid="backlog-labels"]')];
          return [
            boxes(document.querySelectorAll('[data-testid="backlog-task-row"]')).map((box) => box.height),
            cells.map((cell) => {
              const pills = boxes(cell.children);
              return {
                right: cell.getBoundingClientRect().right,
                tops: pills.map((box) => box.top),
                rights: pills.map((box) => box.right),
              };
            }),
          ];
        }"#,
        (),
    );
    assert_eq!(heights.len(), 3);
    assert!(spread(&heights) <= 1.0, "the rows are {heights:?} high");
    assert_eq!(cells.len(), 3);
    for cell in cells {
        assert!(
            spread(&cell.tops) <= 1.0,
            "labels of one row begin at {:?}",
            cell.tops
        );
        for right in cell.rights {
            assert!(
                right <= cell.right + 1.0,
                "a label ends at {right}, and its cell at {}",
                cell.right
            );
        }
    }
}

#[track_caller]
fn label_tips(page: &Page) {
    let folded = row(page, SPRING);
    let chip = folded.get_by_test_id("backlog-labels-more");
    expect(&chip).to_have_text("+2");
    expect(&chip).to_have_accessible_name("2 more labels");
    expect(&chip).to_have_accessible_description(FOLDED);
    // The chip is the next stop after the checkbox, and Tab opens its tip at once.
    checkbox(&folded).focus();
    page.press("Tab");
    expect(&chip).to_be_focused();
    expect(&tip(page)).to_have_text(FOLDED);
    chip.blur();

    let long = row(page, VENDOR)
        .get_by_test_id("backlog-labels")
        .locator(".truncate");
    let is_cut = long.evaluate("(element) => element.scrollWidth > element.clientWidth");
    assert_eq!(is_cut, true, "the long label fits");
    long.hover();
    expect(&tip(page)).to_have_text(LONG_LABEL);
    page.mouse_move(0.0, 0.0);

    // A label that fits is not cut and has no tip.
    let short = row(page, NEWEST)
        .get_by_test_id("backlog-labels")
        .locator(".truncate");
    expect(&short).to_have_count(0);

    let header = page
        .locator("th")
        .having_text(pattern(r"^\s*labels\s*$", "i"));
    let width = header.bounding_box().width;
    // `LABELS_WIDTH_PX` of the table is 260.
    assert!((width - 260.0).abs() <= 2.0, "Labels is {width} wide");
}

/// A title without a description keeps the room for one.
#[track_caller]
fn row_heights(page: &Page) {
    let title_cell = |title: &str| {
        let cell = row(page, title).locator("td").having_text(title).first();
        cell.bounding_box().height
    };
    let described = title_cell(SPRING);
    let bare = title_cell(NEWEST);
    assert!(
        bare >= described - 1.0,
        "it is {bare} high without a description, and {described} with one"
    );
}

#[track_caller]
fn empty_meter(page: &Page) {
    let pill = row(page, NEWEST).get_by_test_id("priority-pill");
    expect(&pill).to_have_accessible_name("Priority: None");
    let filled = pill
        .get_by_test_id("priority-meter")
        .locator("[data-filled]");
    expect(&filled).to_have_count(0);
    // The table keeps the tinted pill. Only a task's row of pills has the bare meter.
    expect(&pill)
        .not()
        .to_have_attribute("data-variant", "bare");
}

#[track_caller]
fn menu_under_its_button(page: &Page) {
    let first = rows(page).first();
    let button = menu_button(&first);
    button.click();
    let menu = menu(page);
    expect(&menu).to_be_visible();
    let order = menu.evaluate(
        r#"(element) => [...element.querySelectorAll('[role="menuitem"]')].map((item) => item.dataset.testid ?? '')"#,
    );
    let order: Vec<String> = serde_json::from_value(order).expect("a list of test ids");
    assert_eq!(order[0], "context-edit-item");
    assert_eq!(order[order.len() - 1], "context-delete-item");
    assert!(
        order[1..order.len() - 1]
            .iter()
            .all(|id| id == "context-move-to-board"),
        "the menu has {order:?}"
    );

    let boxes = button.try_bounding_box().zip(menu.try_bounding_box());
    assert!(boxes.is_some(), "the button or its menu is drawn nowhere");
    let (button, below) = boxes.expect("both boxes");
    assert!(
        (below.right() - button.right()).abs() <= 1.0,
        "the button is at {button:?}, and its menu at {below:?}"
    );
    assert!(
        below.y >= button.bottom() - 1.0,
        "the button is at {button:?}, and its menu at {below:?}"
    );
    expect(&checkbox(&first)).not().to_be_checked();
    page.press("Escape");
    expect(&menu).to_have_count(0);
}

#[track_caller]
fn second_click_closes(page: &Page) {
    let button = menu_button(&rows(page).first());
    button.click();
    expect(&menu(page)).to_be_visible();
    expect(&button).to_have_attribute("aria-expanded", "true");
    button.click();
    expect(&menu(page)).to_have_count(0);
    expect(&button).to_have_attribute("aria-expanded", "false");
}

#[track_caller]
fn menu_by_keys(page: &Page) {
    let button = menu_button(&rows(page).first());
    button.focus();
    page.press("Enter");
    expect(&page.get_by_test_id("context-edit-item")).to_be_focused();
    page.press("ArrowDown");
    expect(&page.get_by_test_id("context-move-to-board").first()).to_be_focused();
    page.press("End");
    expect(&page.get_by_test_id("context-delete-item")).to_be_focused();
    page.press("Escape");
    expect(&menu(page)).to_have_count(0);
    expect(&button).to_be_focused();
}

/// By the date of Created the row that was never edited would come first.
#[track_caller]
fn sorts_by_updated(page: &Page) {
    let header = page.locator(r#"th[data-column-key="updated"]"#);
    expect(&header).to_have_text(pattern("updated", "i"));
    expect(&page.locator(r#"th[data-column-key="created"]"#)).to_have_count(0);
    header.click();
    expect_order(page, [NEWEST, VENDOR, SPRING]);
    header.click();
    expect_order(page, [SPRING, VENDOR, NEWEST]);
    // The third click ends the sorting, and only then can a row be dragged.
    header.click();
}

#[track_caller]
fn drag_changes_updated(page: &Page) {
    let handle = row(page, SPRING).get_by_test_id("row-drag-handle");
    expect(&handle).to_be_visible();
    let vendor_before = updated_of(page, VENDOR).inner_text();
    let spring_before = updated_of(page, SPRING).inner_text();

    let boxes = handle
        .try_bounding_box()
        .zip(row(page, NEWEST).try_bounding_box());
    assert!(
        boxes.is_some(),
        "the handle or the last row is drawn nowhere"
    );
    let (handle, last) = boxes.expect("both boxes");
    let (x, y) = handle.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x, y + 10.0, 3);
    page.mouse_move_in(x, last.y + last.height * 0.75, 15);
    page.mouse_up();

    expect_order(page, [VENDOR, NEWEST, SPRING]);
    expect(&updated_of(page, SPRING))
        .not()
        .to_have_text(spring_before);
    expect(&updated_of(page, SPRING)).to_have_text(pattern("now|second", "i"));
    expect(&updated_of(page, VENDOR)).to_have_text(vendor_before);
}

#[track_caller]
fn created_in_the_tip(page: &Page) {
    let cell = updated_of(page, VENDOR);
    cell.hover();
    expect(&tip(page)).to_have_text(pattern("^Created ", ""));
    expect(&cell).to_have_accessible_description(pattern("^Created ", ""));
    page.mouse_move(0.0, 0.0);
}

#[track_caller]
fn meters_in_the_popover(page: &Page) {
    page.get_by_test_id("manage-priorities-btn").click();
    let colors = color_buttons(page);
    expect(&colors).to_have_count(6);
    for place in 0..6 {
        expect(&colors.nth(place).get_by_test_id("priority-meter")).to_have_count(1);
    }
    page.get_by_role(&Role::named("button", "Rename"))
        .first()
        .click();
    expect(&page.locator(r#"input[type="text"]:focus"#)).to_be_visible();
    expect(&colors.first().get_by_test_id("priority-meter")).to_have_count(1);
    // The first Escape ends the renaming, and the second one closes the list.
    page.press("Escape");
    page.press("Escape");
    expect(&colors).to_have_count(0);
}

#[track_caller]
fn most_levels(page: &Page) {
    page.get_by_test_id("manage-priorities-btn").click();
    let colors = color_buttons(page);
    let add = page.get_by_test_id("add-priority");
    expect(&colors).to_have_count(6);
    expect(&add).to_be_enabled();
    add.click();
    expect(&colors).to_have_count(7);
    expect(&add).to_be_disabled();
    hover_as_it_is(&add);
    expect(&tip(page)).to_have_text("Up to 7 levels");
    page.mouse_move(0.0, 0.0);
    // A tip that is still there takes the Escape for itself.
    expect(&tip(page)).to_have_count(0);
    page.press("Escape");
    expect(&colors).to_have_count(0);
}

/// Moves the pointer to the middle of an element, whether or not that could be used.
#[track_caller]
fn hover_as_it_is(element: &Locator) {
    element.evaluate("(element) => { element.scrollIntoViewIfNeeded(); }");
    let (x, y) = element.bounding_box().middle();
    element.page().mouse_move(x, y);
}

#[track_caller]
fn menu_wraps(page: &Page) {
    let button = menu_button(&rows(page).first());
    button.click();
    let menu = menu(page);
    expect(&menu).to_be_visible();
    // Inside the view the list would cut it off.
    let place = menu.evaluate(
        r#"(element) => ({
          isInView: !!document.querySelector('[data-testid="backlog-view"]')?.contains(element),
          isInBody: element.parentElement === document.body,
        })"#,
    );
    assert_eq!(place, json!({ "isInView": false, "isInBody": true }));

    let edit = page.get_by_test_id("context-edit-item");
    let delete = page.get_by_test_id("context-delete-item");
    expect(&edit).to_be_focused();
    page.press("ArrowUp");
    expect(&delete).to_be_focused();
    page.press("ArrowDown");
    expect(&edit).to_be_focused();
    page.press("End");
    expect(&delete).to_be_focused();
    page.press("Home");
    expect(&edit).to_be_focused();

    // Tab closes the menu and goes on from the button of the row.
    page.press("Tab");
    expect(&menu).to_have_count(0);
    expect(&button).to_have_attribute("aria-expanded", "false");
    let is_in_menu = page.evaluate(r#"() => !!document.activeElement?.closest('[role="menu"]')"#);
    assert_eq!(is_in_menu, false, "the focus is still in a menu");
    let is_lost = page.evaluate("() => document.activeElement === document.body");
    assert_eq!(is_lost, false, "nothing has the focus");
}

/// Two rows are ticked, and the button still acts on its own row alone.
#[track_caller]
fn menu_of_one_row(page: &Page) {
    let (spring, newest) = (row(page, SPRING), row(page, NEWEST));
    checkbox(&spring).click();
    checkbox(&newest).click();
    expect(&checkbox(&spring)).to_be_checked();
    expect(&checkbox(&newest)).to_be_checked();

    menu_button(&newest).click();
    expect(&menu(page)).to_be_visible();
    let delete = page.get_by_test_id("context-delete-item");
    expect(&delete).to_have_text("Delete");
    expect(&menu(page))
        .not()
        .to_contain_text(pattern(r"\d+ items?", ""));
    delete.click();

    let question = page.get_by_text_exactly("This will permanently delete the backlog task.");
    expect(&question).to_be_visible();
    page.get_by_role(&Role::exactly("button", "Delete"))
        .last()
        .click();
    expect(&newest).to_have_count(0);
    expect(&spring).to_have_count(1);
}

#[track_caller]
fn move_to_a_column(page: &Page) {
    let moved = row(page, VENDOR);
    menu_button(&moved).click();
    expect(&menu(page)).to_be_visible();
    page.get_by_test_id("context-move-to-board").first().click();
    // The button goes with its row, so the focus has nowhere to come back to.
    expect(&menu(page)).to_have_count(0);
    expect(&moved).to_have_count(0);
    expect(&row(page, SPRING)).to_have_count(1);
}

/// The smallest window, beside a sidebar of 400 pixels.
#[track_caller]
fn narrow_window(page: &Page) {
    let (width, height) = WINDOW_FLOOR;
    page.set_viewport_size(width, height);
    poll(|| title_header(page).bounding_box().width).until(|width| *width >= 200.0);
    let scrolls = list(page).evaluate("(element) => element.scrollWidth > element.clientWidth");
    assert_eq!(scrolls, true, "the table does not scroll sideways");
}

/// What scrolls the table.
fn list(page: &Page) -> Locator {
    page.get_by_test_id("backlog-view")
        .locator(".overflow-auto")
        .first()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Places {
    menu_top: f64,
    menu_bottom: f64,
    menu_height: f64,
    button_top: f64,
    button_bottom: f64,
    window_height: f64,
}

#[track_caller]
fn menu_opens_above(page: &Page) {
    // More rows than a low window shows, so that the last one lies at its lower edge.
    page.evaluate(
        "async () => {
          for (let number = 1; number <= 8; number += 1) {
            await window.electronAPI.backlog.create({ title: `Filler row ${number}` });
          }
          await window.__zustandStores.backlog.getState().loadBacklog();
        }",
    );
    page.set_viewport_size(1440, 420);
    list(page).evaluate("(element) => { element.scrollTop = element.scrollHeight; }");
    let last = row(page, "Filler row 8");
    expect(&last).to_be_visible();
    menu_button(&last).click();
    expect(&menu(page)).to_be_visible();
    let places: Places = page.read(
        r#"() => {
          const box = (selector) => document.querySelector(selector).getBoundingClientRect();
          const menu = box('[data-testid="backlog-row-menu"]');
          const button = box('[data-testid="backlog-row-menu-btn"][aria-expanded="true"]');
          return {
            menuTop: menu.top, menuBottom: menu.bottom, menuHeight: menu.height,
            buttonTop: button.top, buttonBottom: button.bottom, windowHeight: window.innerHeight,
          };
        }"#,
        Value::Null,
    );
    // Without this the menu would fit below, and the test would show nothing.
    assert!(
        places.window_height - places.button_bottom < places.menu_height,
        "there is room below: {places:?}"
    );
    assert!(places.menu_top >= 0.0, "it is cut off: {places:?}");
    assert!(
        places.menu_bottom <= places.button_top + 1.0,
        "it covers its button: {places:?}"
    );
    page.press("Escape");
}
