//! The chip on a card. A link opens in the default browser, whatever the setting for links says, and a canvas opens the Artifacts view.
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    FIGMA, MIRO, NARROW_WINDOW, WIKI, chip, dialog, expect_opened, link_card, link_cards,
    open_board, open_board_in, opened, track_opened,
};
use crate::app::settle_frames;
use crate::artifacts::card;
use crate::counted::present;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::steps::set_timeout;

/// Twice as long as the pointer rests on something before its tip opens, which is `TOOLTIP_DWELL_MS`.
const TIP_DWELL: u32 = 800;

#[derive(Deserialize)]
struct Place {
    left: f64,
    right: f64,
    width: f64,
    height: f64,
}

/// Where the row of links on a card is, and what is in it.
#[derive(Deserialize)]
struct Links {
    card: Place,
    row: Place,
    gap: f64,
    chip: Place,
    pr: Option<Place>,
}

impl Links {
    /// Reads all of them at one moment.
    #[track_caller]
    fn read(page: &Page, task: &str) -> Self {
        page.read(
            r#"(task) => {
              const card = document.querySelector(`[data-task-id="${task}"]`);
              const find = (id) => card.querySelector(`[data-testid="${id}"]`);
              const place = (element) => element?.getBoundingClientRect().toJSON() ?? null;
              const row = find('task-card-links');
              return {
                card: place(card), row: place(row), gap: parseFloat(getComputedStyle(row).columnGap) || 0,
                chip: place(find('task-card-artifacts')), pr: place(find('task-card-pr-link')),
              };
            }"#,
            task,
        )
    }

    fn pr(&self) -> &Place {
        self.pr
            .as_ref()
            .expect("the card has its pull request beside the chip")
    }
}

fn menu_of_chip(page: &Page) -> Locator {
    page.get_by_test_id("task-card-artifacts-menu")
}

fn menu_rows(page: &Page) -> Locator {
    menu_of_chip(page).get_by_test_id("task-card-artifacts-menu-row")
}

fn tip(page: &Page) -> Locator {
    page.locator(r#"[role="tooltip"]"#)
}

/// Waits until a tip of what the pointer rests on would be there. The page rings this timer after that of the tip, which it set earlier.
#[track_caller]
fn outlast_dwell(page: &Page) {
    page.evaluate_with(
        "(time) => new Promise((resolve) => { setTimeout(resolve, time); })",
        TIP_DWELL,
    );
    settle_frames(page, 2);
}

/// A card with the three links and a pull request.
fn task_with_pr() -> Value {
    json!({ "id": "task-pr", "title": "Pill and chip", "artifacts": [FIGMA, MIRO, WIKI], "pr": 1071 })
}

pub fn one_link() {
    set_timeout(30_000);
    let page = open_board(&json!({ "tasks": [
        { "id": "task-one", "title": "One link", "artifacts": [FIGMA] },
        { "id": "task-none", "title": "No links" },
    ] }));
    track_opened(&page);
    let one = chip(&page, "task-one");
    expect(&one).to_be_visible();
    let links = Links::read(&page, "task-one");
    assert!(
        links.chip.width / links.row.width > 0.98,
        "the chip leaves a part of the row empty"
    );

    expect(&card(&page, "task-none")).to_be_visible();
    expect(&chip(&page, "task-none")).to_have_count(0);

    expect(&one).to_contain_text("My File");
    expect(&one).not().to_have_some_attribute("data-count-step");
    expect(&one.locator("[data-stacked-pill]")).to_have_count(0);
    expect(&one).to_have_accessible_description("");
    one.click();
    expect_opened(&page, &[FIGMA]);
    expect(&dialog(&page)).to_have_count(0);
}

pub fn three_links() {
    set_timeout(45_000);
    let page = open_board(&json!({ "tasks": [
        { "id": "task-many", "title": "Many links", "artifacts": [FIGMA, MIRO, WIKI] },
    ] }));
    let many = chip(&page, "task-many");
    expect(&many).to_be_visible();
    let links = Links::read(&page, "task-many");
    assert!(
        links.chip.width / links.row.width > 0.98,
        "the pill leaves a part of the row empty"
    );
    expect(&many).to_have_text("My File");
    expect(&many.locator("[data-stacked-pill]")).to_have_count(1);
    expect(&many).to_have_attribute("data-artifact-count", "3");
    expect(&many).not().to_contain_text("3");
    expect(&many).to_have_accessible_description("3 artifacts");

    // Its menu, where a link opens in the default browser.
    track_opened(&page);
    let menu = menu_of_chip(&page);
    let rows = menu_rows(&page);
    many.click();
    expect(&menu).to_be_visible();
    expect(&dialog(&page)).to_have_count(0);
    expect(&many).to_have_attribute("aria-expanded", "true");
    expect(&rows).to_have_count(3);
    let wiki = rows.having_text("wiki.example.com");
    expect(&wiki).to_have_accessible_description("");
    wiki.click();
    expect_opened(&page, &[WIKI]);
    expect(&menu).to_have_count(0);
    expect(&dialog(&page)).to_have_count(0);

    // Its last row opens the view.
    many.click();
    page.get_by_test_id("task-card-artifacts-menu-edit").click();
    expect(&dialog(&page)).to_be_visible();
    expect(&page.get_by_test_id("artifacts-view")).to_be_visible();
    expect(&link_cards(&page)).to_have_count(3);
    track_opened(&page);
    expect(&link_card(&page, WIKI)).to_contain_text("wiki.example.com");
    expect(&link_card(&page, FIGMA)).to_contain_text("My File");

    let back = page.get_by_test_id("artifacts-view-back");
    link_cards(&page).nth(1).click_holding("ControlOrMeta");
    expect_opened(&page, &[MIRO]);
    expect(&back).to_have_count(0);

    // A plain click opens the link here, as a copy. The copy is no second card, and the next click opens the same one.
    let miro = link_card(&page, MIRO);
    let canvases = page.get_by_test_id("artifacts-view-card");
    miro.click();
    expect(&back).to_be_visible();
    assert_eq!(opened(&page), [MIRO]);
    back.click();
    expect(&link_cards(&page)).to_have_count(3);
    expect(&canvases).to_have_count(0);
    let id = miro.get_attribute("data-artifact-id");
    let copy = present(id.filter(|id| !id.is_empty()), "copy of the link");
    miro.click();
    expect(&back).to_be_visible();
    back.click();
    expect(&canvases).to_have_count(0);
    expect(&miro).to_have_attribute("data-artifact-id", copy);
}

pub fn menu() {
    set_timeout(45_000);
    let long_name = "Release notes for the checkout redesign and every pricing tier it touches";
    let page = open_board(&json!({ "tasks": [{
        "id": "task-mixed", "title": "Mixed artifacts", "lane": "Planning", "running": true,
        "artifacts": [{ "url": FIGMA, "added_at": "2026-11-01T10:00:00.000Z" }],
        "local": [
            { "id": "art-pricing", "name": "Pricing page", "versions": 3, "at": "2026-12-03T10:00:00.000Z" },
            {
                "id": "art-notes", "name": long_name, "versions": 1, "at": "2026-12-04T10:00:00.000Z",
                "published": {
                    "url": "https://claude.ai/artifact/AbCdEf123456", "version": 1, "publishedAt": "2026-12-04T11:00:00.000Z",
                },
            },
        ],
    }] }));
    let menu = menu_of_chip(&page);
    let rows = menu_rows(&page);
    let (notes, pricing, link) = (rows.nth(0), rows.nth(1), rows.nth(2));
    chip(&page, "task-mixed").click();
    expect(&rows).to_have_count(3);
    expect(&notes).to_have_attribute("data-artifact-id", "art-notes");
    expect(&pricing).to_have_attribute("data-artifact-id", "art-pricing");
    expect(&link).to_have_attribute("data-artifact-url", FIGMA);
    expect(&pricing.get_by_test_id("artifact-menu-version")).to_have_text("v3");
    expect(&link.get_by_test_id("artifact-menu-version")).to_have_count(0);
    // A canvas has the mark of Kangentic, which is none of the icons.
    expect(&pricing.locator("svg:not(.lucide)")).to_have_count(1);
    expect(&pricing.locator("svg.lucide")).to_have_count(0);

    // The one on the web is marked, also when its name is cut.
    let share = notes.get_by_test_id("artifact-menu-published");
    expect(&share).to_be_visible();
    assert!(share.bounding_box().right() <= notes.bounding_box().right());
    expect(&pricing.get_by_test_id("artifact-menu-published")).to_have_count(0);
    expect(&link.get_by_test_id("artifact-menu-published")).to_have_count(0);

    let width = menu.bounding_box().width;
    assert!(width > 299.0, "the menu is {width} wide");
    assert!(width < 401.0, "the menu is {width} wide");
    // A name that was cut has a tip, and one that fits has none.
    notes.get_by_test_id("artifact-menu-name").hover();
    expect(&tip(&page)).to_have_text(long_name);
    pricing.get_by_test_id("artifact-menu-name").hover();
    expect(&tip(&page)).to_have_count(0);
    outlast_dwell(&page);
    expect(&tip(&page)).to_have_count(0);

    pricing.click();
    expect(&menu).to_have_count(0);
    expect(&dialog(&page)).to_be_visible();
    expect(&page.get_by_test_id("artifacts-view")).to_be_visible();
    expect(&page.get_by_test_id("artifact-version-chip")).to_have_text("v3");
}

/// The link and its copy here are one artifact. A click once opened the copy, and nobody could get to the page itself.
pub fn link_with_copy() {
    set_timeout(30_000);
    let page = open_board(&json!({ "tasks": [{
        "id": "task-copy", "title": "Copied link", "artifacts": [FIGMA],
        "local": [{ "id": "art-copy", "name": "My File copy", "versions": 1, "at": "2026-12-04T10:00:00.000Z", "url": FIGMA }],
    }] }));
    track_opened(&page);
    let one = chip(&page, "task-copy");
    expect(&one).to_be_visible();
    expect(&one)
        .not()
        .to_have_attribute("data-artifact-count", "2");
    expect(&one).to_have_accessible_description("");
    one.click();
    expect_opened(&page, &[FIGMA]);
    expect(&dialog(&page)).to_have_count(0);
}

pub fn canvas_alone() {
    set_timeout(30_000);
    let page = open_board(&json!({ "tasks": [{
        "id": "task-local", "title": "Local only",
        "local": [{ "id": "art-local", "name": "Checkout options", "versions": 2, "at": "2026-12-04T10:00:00.000Z" }],
    }] }));
    track_opened(&page);
    let one = chip(&page, "task-local");
    expect(&one).to_be_visible();
    expect(&one).to_have_accessible_description("Show artifacts");
    one.click();
    expect(&dialog(&page)).to_be_visible();
    expect(&page.get_by_test_id("artifacts-view")).to_be_visible();
    expect(&page.get_by_test_id("artifact-version-chip")).to_have_text("v2");
    assert_eq!(opened(&page), [""; 0]);
}

/// Both tasks run, so each has a Kangentic browser that a link could have opened in.
pub fn links_in_kangentic() {
    set_timeout(45_000);
    let page = open_board(&json!({
        "config": { "linkClickTarget": "kangentic" },
        "tasks": [
            { "id": "task-running-one", "title": "One running link", "lane": "Planning", "running": true, "artifacts": [FIGMA] },
            {
                "id": "task-running-mixed", "title": "Link and canvas", "lane": "Planning", "running": true,
                "artifacts": [{ "url": MIRO, "added_at": "2026-11-01T10:00:00.000Z" }],
                "local": [
                    { "id": "art-canvas", "name": "Checkout options", "versions": 2, "at": "2026-12-04T10:00:00.000Z" },
                    { "id": "art-miro-copy", "name": "Miro copy", "versions": 1, "at": "2026-12-02T10:00:00.000Z", "url": MIRO },
                ],
            },
        ],
    }));
    track_opened(&page);
    chip(&page, "task-running-one").click();
    expect_opened(&page, &[FIGMA]);
    expect(&dialog(&page)).to_have_count(0);

    // The link and its copy are one row.
    let menu = menu_of_chip(&page);
    let mixed = chip(&page, "task-running-mixed");
    mixed.click();
    expect(&menu_rows(&page)).to_have_count(2);
    let link = menu.locator(&format!(r#"[data-artifact-url="{MIRO}"]"#));
    link.hover();
    outlast_dwell(&page);
    expect(&tip(&page)).to_have_count(0);
    expect(&link).to_have_accessible_description("");
    link.click();
    expect_opened(&page, &[FIGMA, MIRO]);
    expect(&menu).to_have_count(0);
    expect(&dialog(&page)).to_have_count(0);

    mixed.click();
    menu.locator(r#"[data-artifact-id="art-canvas"]"#).click();
    expect(&dialog(&page)).to_be_visible();
    expect(&page.get_by_test_id("artifacts-view")).to_be_visible();
    expect(&page.get_by_test_id("artifact-version-chip")).to_have_text("v2");
    assert_eq!(opened(&page), [FIGMA, MIRO]);
}

/// The pill is one line with the first name, and the pull request beside it keeps its whole number.
#[track_caller]
fn beside_pr(column_width: &str) {
    set_timeout(30_000);
    let page = open_board(&json!({
        "config": { "columnWidth": column_width },
        "tasks": [task_with_pr()],
    }));
    let many = chip(&page, "task-pr");
    expect(&many).to_be_visible();
    expect(&many).to_have_text("My File");
    expect(&many)
        .not()
        .to_have_some_attribute("data-count-step");
    expect(&many).to_have_accessible_description("3 artifacts");
    expect(&many.locator("[data-stacked-pill]")).to_have_count(1);

    let links = Links::read(&page, "task-pr");
    let (pill, pr) = (&links.chip, links.pr());
    assert!((pill.height - pr.height).abs() < 3.0);
    assert!(pill.height > 20.0, "the pill is {} high", pill.height);
    assert!(pill.height < 25.0, "the pill is {} high", pill.height);
    assert!(pill.right <= links.card.right, "it goes past the card");
    assert!((pr.right - links.row.right).abs() < 2.5);
    let number = card(&page, "task-pr").get_by_test_id("task-card-pr-link");
    let is_cut = number.evaluate("(element) => element.scrollWidth > element.clientWidth + 1");
    assert_eq!(is_cut, false);
    assert_eq!(number.inner_text().trim(), "#1071");
    // The gap of the row is all that is between the two, and both have the same width.
    assert!((pr.left - pill.right - 6.0).abs() < 2.5);
    assert!((pill.width - pr.width).abs() < 2.0);

    many.hover();
    expect(&tip(&page)).to_contain_text("3 artifacts");
}

pub fn beside_pr_narrow() {
    beside_pr("narrow");
}

pub fn beside_pr_default() {
    beside_pr("default");
}

pub fn cut_name() {
    set_timeout(30_000);
    let added = "2026-11-29T17:08:20.000Z";
    let name = "A design file name so long that it can never fit in the card link row ".repeat(4);
    let page = open_board(&json!({
        "config": { "columnWidth": "narrow" },
        "tasks": [{
            "id": "task-long", "title": "Long name",
            "artifacts": [
                { "url": FIGMA, "name": name, "added_at": added },
                { "url": MIRO, "name": "Second", "added_at": added },
            ],
        }],
    }));
    let many = chip(&page, "task-long");
    expect(&many.locator("[data-stacked-pill]")).to_have_count(1);
    let measured = many.evaluate(
        "(pill) => {
          const name = pill.querySelector('span.truncate');
          const box = pill.getBoundingClientRect();
          const chevron = pill.querySelector('[data-stacked-pill]').getBoundingClientRect();
          return [
            name.scrollWidth > name.clientWidth + 1, chevron.width, chevron.left - box.left, box.right - chevron.right,
          ];
        }",
    );
    let (is_cut, chevron, left, right): (bool, f64, f64, f64) =
        serde_json::from_value(measured).expect("whether the name is cut, and three lengths");
    assert!(is_cut, "the name is not cut");
    assert!(chevron > 0.0, "the chevron has no width");
    assert!(left >= -0.5, "the chevron begins {left} into the pill");
    assert!(right >= -0.5, "the chevron ends {right} before the pill");
}

/// Ten columns in a window this narrow cannot share it, so each has the least width there is.
pub fn beside_pr_at_floor() {
    let page = open_board_in(
        NARROW_WINDOW,
        &json!({ "config": { "columnWidth": "fill" }, "tasks": [task_with_pr()] }),
    );
    let many = chip(&page, "task-pr");
    expect(&many).to_be_visible();
    expect(&many)
        .not()
        .to_have_some_attribute("data-count-step");
    expect(&many).not().to_contain_text("3");
    expect(&many).to_have_accessible_description("3 artifacts");
    let links = Links::read(&page, "task-pr");
    assert!((links.chip.height - links.pr().height).abs() < 3.0);
}

pub fn halves() {
    let page = open_board(&json!({
        "config": { "columnWidth": "default" },
        "tasks": [{ "id": "task-halves", "title": "Halves", "artifacts": [FIGMA], "pr": 718 }],
    }));
    expect(&chip(&page, "task-halves")).to_be_visible();
    let links = Links::read(&page, "task-halves");
    let (chip, pr) = (links.chip.width, links.pr().width);
    assert!((chip - pr).abs() < 2.0, "{chip} and {pr}");
    assert!(((pr + links.gap + chip) / links.row.width - 1.0).abs() < 0.02);
}

pub fn compact() {
    let page = open_board(&json!({
        "config": { "cardDensity": "compact" },
        "tasks": [{ "id": "task-compact", "title": "Compact card", "artifacts": [FIGMA, MIRO] }],
    }));
    expect(&card(&page, "task-compact")).to_be_visible();
    expect(&chip(&page, "task-compact")).to_have_count(0);
}
