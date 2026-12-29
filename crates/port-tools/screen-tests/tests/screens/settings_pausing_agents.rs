//! Two cards of Settings, Performance: Pausing agents and the Agent queue. Each has a switch and a number below it, which is there
//! only while the switch is on and is kept while it is off.
//!
//! A click on the line with the number must not flip the switch above it. The number is saved for each step and not for each key,
//! so somebody who clears the field to type 20 never saves 0 or 2.
use serde_json::Value;

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings > Performance > Pausing agents > starts with the idle timer on at 30 minutes",
        starts_on,
    ),
    (
        "Settings > Performance > Pausing agents > turning When idle off and on shows Minutes idle, and the stepper writes the minutes",
        off_and_on,
    ),
    (
        "Settings > Performance > Pausing agents > a click on the Minutes idle line never flips When idle",
        click_on_the_line,
    ),
    (
        "Settings > Performance > Pausing agents > turning When idle off hides the minutes and keeps their value for next time",
        keeps_the_minutes,
    ),
    (
        "Settings > Performance > Pausing agents > Behavior no longer lists an idle timeout or the agent cap",
        not_in_behavior,
    ),
    (
        "Settings > Performance > Agent queue > sits above Pausing agents; the stepper writes the cap, and off hides it and keeps the number",
        agent_queue,
    ),
]);

#[track_caller]
fn open_tab(name: &str) -> Page {
    let page = launch_page();
    create_project(&page, &format!("settings-pausing-agents-{}", run_id()));
    open_settings(&page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", name))
        .click();
    page
}

#[track_caller]
fn open_performance() -> Page {
    let page = open_tab("Performance");
    expect(&page.get_by_test_id("settings-card-pausing-agents")).to_be_visible();
    page
}

/// What is saved for the agents under this name.
#[track_caller]
fn saved(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "async (name) => (await window.electronAPI.config.getGlobal()).agent[name]",
        name,
    )
}

#[track_caller]
fn expect_saved<W: std::fmt::Debug>(page: &Page, name: &str, wanted: W)
where
    Value: PartialEq<W>,
{
    poll(|| saved(page, name)).timeout(3_000).to_be(wanted);
}

fn idle_switch(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-agent.idleTimeoutEnabled")
}

fn minutes_line(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-agent.idleTimeoutMinutes")
}

fn minutes(page: &Page) -> Locator {
    page.get_by_test_id("idle-timeout-minutes-value")
}

fn starts_on() {
    let page = open_performance();
    expect(&idle_switch(&page)).to_have_attribute("aria-checked", "true");
    expect(&minutes_line(&page)).to_be_visible();
    expect(&minutes(&page)).to_have_value("30");
}

fn off_and_on() {
    let page = open_performance();
    idle_switch(&page).click();
    expect_saved(&page, "idleTimeoutEnabled", false);
    idle_switch(&page).click();
    expect_saved(&page, "idleTimeoutEnabled", true);

    expect(&minutes_line(&page)).to_be_visible();
    expect(&minutes_line(&page)).to_contain_text("Minutes idle");
    expect(&minutes(&page)).to_have_value("30");
    page.get_by_test_id("idle-timeout-minutes-increment")
        .click();
    expect_saved(&page, "idleTimeoutMinutes", 31);
    // A typed number counts from Enter on.
    minutes(&page).fill("45");
    minutes(&page).press("Enter");
    expect_saved(&page, "idleTimeoutMinutes", 45);
}

fn click_on_the_line() {
    let page = open_performance();
    expect(&minutes_line(&page)).to_be_visible();
    minutes_line(&page).get_by_text("Minutes idle").click();
    expect(&idle_switch(&page)).to_have_attribute("aria-checked", "true");
    expect(&minutes_line(&page)).to_be_visible();
    assert_eq!(saved(&page, "idleTimeoutEnabled"), true);
}

fn keeps_the_minutes() {
    let page = open_performance();
    page.get_by_test_id("idle-timeout-minutes-increment")
        .click();
    expect_saved(&page, "idleTimeoutMinutes", 31);
    idle_switch(&page).click();
    expect(&minutes_line(&page)).to_have_count(0);
    expect_saved(&page, "idleTimeoutEnabled", false);
    assert_eq!(saved(&page, "idleTimeoutMinutes"), 31);
}

fn not_in_behavior() {
    let page = open_tab("Behavior");
    expect(&page.get_by_test_id("setting-row-autoFocusIdleSession")).to_be_visible();
    expect(&page.get_by_text("Idle timeout")).to_have_count(0);
    expect(&page.get_by_test_id("settings-card-pausing-agents")).to_have_count(0);
    expect(&page.get_by_test_id("setting-row-agent.maxConcurrentSessions")).to_have_count(0);
}

fn agent_queue() {
    let page = open_performance();
    let card = page.get_by_test_id("settings-card-agent-queue");
    let switch = page.get_by_test_id("setting-row-agent.maxConcurrentSessionsEnabled");
    let value = page.get_by_test_id("max-concurrent-sessions-value");

    expect(&card).to_be_visible();
    expect(&switch).to_have_attribute("aria-checked", "true");
    expect(&value).to_have_value("8");
    let pausing = page
        .get_by_test_id("settings-card-pausing-agents")
        .bounding_box();
    assert!(
        card.bounding_box().y < pausing.y,
        "the queue lies below Pausing agents"
    );

    page.get_by_test_id("max-concurrent-sessions-increment")
        .click();
    expect_saved(&page, "maxConcurrentSessions", 9);
    value.fill("20");
    value.press("Enter");
    expect_saved(&page, "maxConcurrentSessions", 20);

    // Off is no limit.
    switch.click();
    expect_saved(&page, "maxConcurrentSessionsEnabled", false);
    expect(&page.get_by_test_id("setting-row-agent.maxConcurrentSessions")).to_have_count(0);
    assert_eq!(saved(&page, "maxConcurrentSessions"), 20);

    switch.click();
    expect_saved(&page, "maxConcurrentSessionsEnabled", true);
    expect(&value).to_have_value("20");
}
