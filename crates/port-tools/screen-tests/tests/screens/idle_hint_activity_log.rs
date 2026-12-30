//! An agent can say that it waits for the user. The Activity tab of the terminal panel has a row for that, with a badge and the agent's
//! own words.
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "ActivityLog - IdleHint event rendering > Activity tab button is visible when a running session exists",
        has_a_tab,
    ),
    (
        "ActivityLog - IdleHint event rendering > idle_hint event renders a \"Waiting for input\" badge in the Activity tab",
        has_a_badge,
    ),
    (
        "ActivityLog - IdleHint event rendering > idle_hint event passes its detail text through to the Activity tab row",
        has_the_words,
    ),
    (
        "ActivityLog - IdleHint event rendering > both the badge and the detail appear in the same row",
        has_both_once,
    ),
]);

const WORDS: &str = "Claude is waiting for your input";

/// The app with an agent that has said this one thing.
#[track_caller]
fn open() -> Page {
    OneAgent {
        lane: Some("Planning"),
        activity: Some("idle"),
        after: format!(
            "window.__mockPreConfigure((state) => {{
              state.eventCache['{SESSION}'] = [{{ ts: Date.now(), type: 'idle_hint', detail: '{WORDS}' }}];
            }});"
        ),
        ..OneAgent::default()
    }
    .launch()
}

fn tab(page: &Page) -> Locator {
    page.locator(r#"button:has-text("Activity")"#)
}

/// The badge and the words, with the tab open.
#[track_caller]
fn open_tab(page: &Page) -> (Locator, Locator) {
    tab(page).click();
    let badge = page.get_by_text_exactly("Waiting for input");
    (badge, page.get_by_text_exactly(WORDS))
}

fn has_a_tab() {
    let page = open();
    expect(&tab(&page)).timeout(10_000).to_be_visible();
}

fn has_a_badge() {
    let page = open();
    let (badge, _) = open_tab(&page);
    expect(&badge).to_be_visible();
}

fn has_the_words() {
    let page = open();
    let (_, words) = open_tab(&page);
    expect(&words).to_be_visible();
}

fn has_both_once() {
    let page = open();
    let (badge, words) = open_tab(&page);
    expect(&badge).to_be_visible();
    expect(&words).to_be_visible();
    expect(&badge).to_have_count(1);
    expect(&words).to_have_count(1);
}
