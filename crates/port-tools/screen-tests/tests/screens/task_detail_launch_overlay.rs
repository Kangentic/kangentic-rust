//! The cover "Starting agent..." over a terminal. Without these it flashes over an agent that has worked for minutes, or goes before the agent is
//! on screen, so that the prompt of the shell shows.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::board::wait_for_sessions;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK, update_usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "opening a detail whose agent has already produced output shows no launch overlay",
        no_cover_over_a_working_agent,
    ),
    (
        "the usage seed alone keeps the launch overlay; first output lifts it",
        first_output_lifts_it,
    ),
    (
        "a session that has produced nothing yet still gets its launch overlay",
        cover_over_a_new_agent,
    ),
]);

#[track_caller]
fn open() -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        activity: Some("thinking"),
        size: Some((1600, 1000)),
        ..OneAgent::default()
    }
    .launch();
    wait_for_sessions(&page);
    page
}

#[track_caller]
fn open_task(page: &Page) -> Locator {
    page.locator(&format!(r#"[data-task-id="{TASK}"]"#)).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(10_000);
    dialog
}

/// The core says that the agent has written something.
#[track_caller]
fn tell_first_output(page: &Page) {
    page.evaluate_with("(id) => { window.__mockFireFirstOutput?.(id); }", SESSION);
}

/// Counts from now on how often a cover is put into the page. One that is there for a few milliseconds only is seen by no look at the page.
#[track_caller]
fn count_covers(page: &Page) {
    page.evaluate(
        r#"() => {
          const cover = '[data-testid="launch-overlay"]';
          window.__covers = 0;
          new MutationObserver((records) => {
            for (const node of records.flatMap((record) => [...record.addedNodes])) {
              if (node instanceof Element && (node.matches(cover) || node.querySelector(cover))) window.__covers += 1;
            }
          }).observe(document.body, { subtree: true, childList: true });
        }"#,
    );
}

#[track_caller]
fn covers(page: &Page) -> u64 {
    page.read("() => window.__covers", Value::Null)
}

/// Waits until all that was asked of the page is drawn, and no animation that has an end still runs.
#[track_caller]
fn settle(page: &Page) {
    settle_frames(page, 2);
    let running = || {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect?.getComputedTiming().iterations !== Infinity).length",
        )
    };
    poll(running).to_be(0);
    settle_frames(page, 2);
}

fn no_cover_over_a_working_agent() {
    let page = open();
    tell_first_output(&page);
    let is_known = || {
        page.evaluate_with(
            "(id) => !!window.__zustandStores.session.getState().sessionFirstOutput[id]",
            SESSION,
        )
    };
    poll(is_known).timeout(10_000).to_be(true);

    count_covers(&page);
    open_task(&page);
    let terminal = page.get_by_test_id("terminal-tab-container");
    terminal.first().wait_visible(10_000);
    // With the terminal drawn, all that could still put a cover there is over.
    expect(&terminal.locator(".xterm").first()).to_be_visible();
    expect(&page.get_by_test_id("terminal-replay-veil")).to_have_count(0);
    settle(&page);
    assert_eq!(covers(&page), 0);
}

fn first_output_lifts_it() {
    let page = open();
    let dialog = open_task(&page);
    let cover = dialog.get_by_test_id("launch-overlay");
    expect(&cover.first()).timeout(10_000).to_be_visible();

    // A start tells the model long before the agent is on screen.
    update_usage(
        &page,
        &json!({
            "model": { "id": "claude-haiku", "displayName": "Haiku" },
            "contextWindow": {
                "usedPercentage": 0,
                "usedTokens": 0,
                "cacheTokens": 0,
                "totalInputTokens": 0,
                "totalOutputTokens": 0,
                "contextWindowSize": 200_000,
            },
            "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
        }),
    );
    expect(&dialog.get_by_test_id("usage-bar")).to_contain_text("Haiku");
    expect(&cover.first()).to_be_visible();

    tell_first_output(&page);
    expect(&cover).to_have_count(0);
}

fn cover_over_a_new_agent() {
    let page = open();
    count_covers(&page);
    open_task(&page);
    page.get_by_test_id("launch-overlay")
        .first()
        .wait_visible(10_000);
    let covers = covers(&page);
    assert!(covers > 0, "{covers}");
}
