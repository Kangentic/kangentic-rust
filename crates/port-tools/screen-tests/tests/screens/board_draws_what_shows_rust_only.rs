//! A board draws and moves what somebody can see. Another project's board, and one that comes back from the Backlog, shows the cards
//! that fit first and gets the others after it, and a mark that is scrolled out of its column stands still. 0.74.0 draws all cards at
//! once and moves every mark. Without these, a card could stay missing on a large board, or a mark could stand still in view.
use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "another project shows its first cards at once and has all of them in their order soon after",
        another_project,
    ),
    (
        "a board that comes back from the Backlog shows its first cards at once and then the others",
        back_from_the_backlog,
    ),
    (
        "going away while the cards still come and back again leaves each board whole",
        away_and_back,
    ),
    (
        "a wheel in a column brings all cards at once, also in the first picture of the board",
        wheel_at_once,
    ),
    (
        "Shift+Tab into a column that still fills goes to its last card",
        tab_to_the_last,
    ),
    (
        "a card says nothing of its project any more once another one opens",
        card_of_the_project_before,
    ),
    (
        "a change on a large board that is whole takes no card away",
        change_on_a_whole_board,
    ),
    (
        "a working mark stands still while it is scrolled out of its column and turns in step again in view",
        mark_out_of_view,
    ),
    (
        "the page has the style sheet of the app once",
        one_style_sheet,
    ),
]);

/// Of the large project. A board with fewer than 200 is drawn whole.
const CARDS: usize = 300;
/// A card of the small project with the thick border of a task that is open in a window of its own.
const FRAMED: &str = r#"[data-task-id="small-task-1"][class*="border-[2px]"]"#;

#[track_caller]
fn open() -> Page {
    set_timeout(60_000);
    let how = Open {
        size: Some((1600, 900)),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/board_draws_what_shows.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect(&cards(&page)).to_have_count(2);
    page
}

#[track_caller]
fn change(page: &Page, project: &str) {
    page.locator(&format!(r#"[role="button"]:has-text("{project}")"#))
        .click();
}

fn cards(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Executing"] [data-task-id]"#)
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!("[data-task-id=\"{task}\"]"))
}

/// The cards of the column from top to bottom are these tasks.
#[track_caller]
fn expect_order(page: &Page, project: &str, count: usize) {
    let tasks: Vec<_> = (0..count)
        .map(|index| format!("{project}-task-{index}"))
        .collect();
    let order = || cards(page).evaluate_all("(cards) => cards.map((card) => card.dataset.taskId)");
    poll(order).to_be(serde_json::json!(tasks));
}

/// Notes in each picture how many cards of the large project are there, from the first one that has some. `act` runs in that one.
#[track_caller]
fn watch(page: &Page, act: &str) {
    page.evaluate(&format!(
        r#"() => {{
          const act = {act};
          window.counts = [];
          const look = () => {{
            const count = document.querySelectorAll('[data-task-id^="large-task-"]').length;
            if (count > 0) window.counts.push(count);
            if (window.counts.length === 1) act();
            requestAnimationFrame(look);
          }};
          requestAnimationFrame(look);
        }}"#
    ));
}

fn counts(page: &Page) -> Vec<usize> {
    page.read("() => window.counts", ())
}

/// All cards are there in their order. The first picture had only a part of them, and the next one had them all.
#[track_caller]
fn expect_filled(page: &Page) {
    expect(&cards(page)).to_have_count(CARDS);
    expect_order(page, "large", CARDS);
    let mut counts = counts(page);
    assert!(counts[0] > 5 && counts[0] < CARDS, "{counts:?}");
    counts.dedup();
    assert_eq!(counts.len(), 2, "the others came at once: {counts:?}");
}

fn another_project() {
    let page = open();
    watch(&page, "() => {}");
    change(&page, "Large one");
    expect_filled(&page);
}

fn back_from_the_backlog() {
    let page = open();
    change(&page, "Large one");
    expect(&cards(&page)).to_have_count(CARDS);
    page.get_by_test_id("view-toggle-backlog").click();
    expect(&cards(&page)).to_have_count(0);
    watch(&page, "() => {}");
    page.get_by_test_id("view-toggle-board").click();
    expect_filled(&page);
}

fn away_and_back() {
    let page = open();
    for (project, first) in [
        ("Large one", "large-task-0"),
        ("Small one", "small-task-0"),
        ("Large one", "large-task-0"),
        ("Small one", "small-task-0"),
    ] {
        change(&page, project);
        expect(&cards(&page).first()).to_have_attribute("data-task-id", first);
    }
    expect_order(&page, "small", 2);
    change(&page, "Large one");
    expect(&cards(&page)).to_have_count(CARDS);
    expect_order(&page, "large", CARDS);
}

fn wheel_at_once() {
    let page = open();
    watch(
        &page,
        r#"() => document.querySelector('[data-task-id="large-task-0"]')
             .dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: 100 }))"#,
    );
    change(&page, "Large one");
    let counts = poll(|| counts(&page)).until(|counts| counts.len() > 3);
    assert!(counts[0] < CARDS, "{counts:?}");
    assert_eq!(counts[3], CARDS, "{counts:?}");
}

fn tab_to_the_last() {
    let page = open();
    // A press elsewhere in each picture keeps the others away.
    watch(
        &page,
        "() => {
          const press = () => {
            document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
            requestAnimationFrame(press);
          };
          press();
        }",
    );
    change(&page, "Large one");
    let held = poll(|| counts(&page)).until(|counts| counts.len() > 20);
    assert!(held[20] < CARDS, "{held:?}");
    cards(&page).last().evaluate(
        "(last) => {
          const all = [...document.querySelectorAll('a[href], button, input, select, textarea, [tabindex]')];
          const isNext = (one) => one.tabIndex >= 0 && !one.disabled && one.getClientRects().length > 0 && !last.contains(one)
            && (last.compareDocumentPosition(one) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
          all.find(isNext).focus();
        }",
    );
    page.press("Shift+Tab");
    let focused =
        || page.evaluate("() => document.activeElement.closest('[data-task-id]')?.dataset.taskId");
    poll(focused).to_be("large-task-299");
    expect(&cards(&page)).to_have_count(CARDS);
}

fn card_of_the_project_before() {
    let page = open();
    page.evaluate("() => window.__mockFirePopOutChanged(['task-detail:small:small-task-1'])");
    let frame = page.locator(FRAMED);
    expect(&frame).to_have_count(1);
    // The other board never comes, so the old cards stay.
    page.evaluate("() => { window.electronAPI.tasks.list = () => new Promise(() => {}); }");
    change(&page, "Large one");
    expect(&frame).to_have_count(0);
    expect_order(&page, "small", 2);
}

/// Only another board, or one that comes back, is filled in pieces again. Else each change would take away the cards below
/// the screen, and the column its place with them.
fn change_on_a_whole_board() {
    let page = open();
    change(&page, "Large one");
    expect(&cards(&page)).to_have_count(CARDS);
    watch(&page, "() => {}");
    page.evaluate(
        "async () => {
          await window.electronAPI.tasks.update({ id: 'large-task-299', title: 'renamed' });
          window.__mockFireTaskUpdatedByAgent('large-task-299', 'renamed', 'large');
        }",
    );
    expect(&card(&page, "large-task-299")).to_contain_text("renamed");
    let seen = counts(&page).len();
    let counts = poll(|| counts(&page)).until(|counts| counts.len() > seen + 3);
    assert!(counts.iter().all(|count| *count == CARDS), "{counts:?}");
}

fn mark_out_of_view() {
    let page = open();
    change(&page, "Large one");
    expect(&cards(&page)).to_have_count(CARDS);
    let mark = card(&page, "large-task-0").locator(r#"svg[data-mark="agent-working"]"#);
    // The start of each motion on the page's own time. In step is 0.
    let motions = || {
        mark.locator(".kng-spin")
            .evaluate("(shape) => shape.getAnimations().map(({ startTime }) => startTime)")
    };
    poll(motions).to_be(serde_json::json!([0]));

    let show = |card: Locator| card.evaluate("(card) => card.scrollIntoView({ block: 'nearest' })");
    show(cards(&page).last());
    expect(&mark).to_have_attribute("data-out-of-view", "");
    poll(motions).to_be(serde_json::json!([]));

    show(cards(&page).first());
    expect(&mark)
        .not()
        .to_have_some_attribute("data-out-of-view");
    poll(motions).to_be(serde_json::json!([0]));
}

/// The browser compares each element with the rules of every sheet. The same sheet twice made the styles of a large board take half as
/// long again.
fn one_style_sheet() {
    let page = open();
    let sheets = || {
        page.evaluate(
            r#"() => [...document.styleSheets].map((sheet) => new URL(sheet.href ?? 'about:inline').pathname)
                 .filter((path) => path.includes('/built')).length"#,
        )
    };
    poll(sheets).to_be(serde_json::json!(1));
}
