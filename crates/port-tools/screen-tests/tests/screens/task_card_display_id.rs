//! The number of a task on its card, such as #42. A user has to turn it on, for the cards of the board and of the Done list at once.
use serde_json::{Value, json};

use crate::app::fill;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "showTaskNumbers: card ticket-number badge > is hidden by default (opt-in), and renders #N matching display_id once enabled",
        board_card,
    ),
    (
        "showTaskNumbers: card ticket-number badge > compact (archived) card badge is hidden by default and shown once enabled",
        compact_card,
    ),
]);

const DONE_TASK: &str = "task-display-id-compact";

/// A task in To Do with the number 42, and one in the Done list with 99.
#[track_caller]
fn open_board() -> Page {
    OneAgent {
        task: json!({ "display_id": 42, "title": "Card Display ID Task", "agent": Value::Null }),
        without_session: true,
        after: fill(
            include_str!("seeds/task_card_display_id.js"),
            &[("DONE_TASK", DONE_TASK)],
        ),
        ..OneAgent::default()
    }
    .launch()
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

fn badge(card: &Locator) -> Locator {
    card.get_by_test_id("task-card-display-id")
}

/// Writes the setting the way its switch does.
#[track_caller]
fn show_numbers(page: &Page, is_shown: bool) {
    page.evaluate_with(
        "(value) => window.__zustandStores.config.getState().updateConfig({ showTaskNumbers: value })",
        is_shown,
    );
}

#[track_caller]
fn expect_badge_while_enabled(card: &Locator, number: &str) {
    expect(&badge(card)).to_have_count(0);
    show_numbers(card.page(), true);
    expect(&badge(card)).to_be_visible();
    expect(&badge(card)).to_have_text(number);
    show_numbers(card.page(), false);
    expect(&badge(card)).to_have_count(0);
}

fn board_card() {
    let page = open_board();
    let card = card(&page, TASK);
    expect(&card).to_be_visible();
    expect_badge_while_enabled(&card, "#42");
}

fn compact_card() {
    let page = open_board();
    expect(&page.locator(r#"[data-swimlane-name="Done"]"#))
        .timeout(10_000)
        .to_be_visible();
    let card = card(&page, DONE_TASK);
    // Only the short form of a card has this title.
    expect(&card.get_by_test_id("compact-title")).to_be_visible();
    expect_badge_while_enabled(&card, "#99");
}
