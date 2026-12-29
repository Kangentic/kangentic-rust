//! The switch Stay awake in Settings, Performance. Without this it could show another state than the saved one, or never be saved,
//! and the computer would stay awake after somebody turned it off.
use serde_json::Value;

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings > Performance > Stay awake > shows the card on by default, and the switch saves both ways",
        saves_both_ways,
    ),
    (
        "Settings > Performance > Stay awake > searching for \"sleep\" finds the setting, which is how the closed-lid caveat is reached",
        found_by_sleep,
    ),
]);

#[track_caller]
fn settings_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("settings-stay-awake-{}", run_id()));
    open_settings(&page);
    page
}

#[track_caller]
fn saved(page: &Page) -> Value {
    page.evaluate("async () => (await window.electronAPI.config.getGlobal()).stayAwake")
}

fn saves_both_ways() {
    let page = settings_page();
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Performance"))
        .click();
    let card = page.get_by_test_id("settings-card-stay-awake");
    expect(&card).to_be_visible();
    expect(&card.get_by_role(&Role::exactly("heading", "Stay awake"))).to_be_visible();
    expect(&card).to_contain_text("Keeps your computer awake while any agent is running.");

    let switch = page.get_by_test_id("setting-row-stayAwake");
    expect(&switch).to_have_attribute("aria-checked", "true");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "false");
    poll(|| saved(&page)).timeout(3_000).to_be(false);
    switch.click();
    poll(|| saved(&page)).timeout(3_000).to_be(true);
}

fn found_by_sleep() {
    let page = settings_page();
    page.get_by_test_id("settings-search").fill("sleep");
    expect(&page.get_by_test_id("setting-row-stayAwake")).to_be_visible();
}
