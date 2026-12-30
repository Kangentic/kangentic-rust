//! The Notifications tab, as far as only a browser shows it: the menu of sounds goes past the edge of the settings and takes Escape
//! before they do, and each state of a row can be seen. What is saved and what is silent has tests of its own.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_app, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page, page_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the sound menu opens past the clip, closes on Escape and on a click outside, and the switches sit under their headings",
        menu_and_headings,
    ),
    (
        "long translated event names leave each sound control inside the card at the smallest window",
        long_names,
    ),
    (
        "a refused file shows why under the row, keeps the earlier choice, and clears on the next pick",
        refused_file,
    ),
    (
        "a cancelled file pick leaves the choice and the saved config as they were",
        cancelled_pick,
    ),
    (
        "a pick that rejects shows its reason in the row and raises no unhandled rejection",
        failed_pick,
    ),
    (
        "with a custom file chosen, opening the menu focuses the Custom row and the arrows move focus",
        custom_file,
    ),
    (
        "a built-in pick previews once, and Play plays its own sound without choosing it",
        previews,
    ),
    (
        "Mute and App icon badge flip their own settings and leave the event switches alone",
        mute_and_badge,
    ),
    (
        "with Toast and Desktop both off, Sound is disabled and keeps its choice",
        both_channels_off,
    ),
]);

#[track_caller]
fn open_tab() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Notifications {}", run_id()));
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-tab-notifications").click();
    expect(&page.get_by_test_id("setting-row-notifications.onAgentIdle")).to_be_visible();
    page
}

/// The button that shows the sound of the row and opens the menu.
fn trigger(page: &Page) -> Locator {
    page.get_by_test_id("notify-sound-onAgentIdle")
}

fn menu(page: &Page) -> Locator {
    page.get_by_test_id("notify-sound-menu-onAgentIdle")
}

fn option(page: &Page, sound: &str) -> Locator {
    page.get_by_test_id(&format!("notify-sound-option-{sound}"))
}

fn refusal(page: &Page) -> Locator {
    page.get_by_test_id("notify-sound-refusal-onAgentIdle")
}

#[track_caller]
fn choose(page: &Page, sound: &str) {
    trigger(page).click();
    option(page, sound).click();
}

#[track_caller]
fn saved(page: &Page) -> Value {
    page.evaluate("async () => (await window.electronAPI.config.getGlobal()).notifications")
}

/// Sets how the mock answers when somebody chooses a file of their own.
#[track_caller]
fn set_mock(page: &Page, name: &str, value: Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

fn menu_and_headings() {
    let page = open_tab();
    for (heading, switch) in [
        ("Toast", "notify-channel-onAgentIdle-toast"),
        ("Desktop", "notify-channel-onAgentIdle-desktop"),
    ] {
        let (heading, _) = page
            .get_by_text_exactly(heading)
            .first()
            .bounding_box()
            .middle();
        let (switch, _) = page.get_by_test_id(switch).bounding_box().middle();
        assert!(
            (heading - switch).abs() < 4.0,
            "the switch is at {switch}, its heading at {heading}"
        );
    }

    trigger(&page).click();
    expect(&menu(&page)).to_be_visible();
    // A box says nothing about what cuts it off. That it lies outside of the row does.
    let is_outside = menu(&page).evaluate(
        r#"(element) => element.closest('[data-testid="setting-row-notifications.onAgentIdle"]') === null"#,
    );
    assert_eq!(
        is_outside, true,
        "the menu lies in its row, which cuts it off"
    );
    for sound in ["off", "chime", "rise", "fall", "tick", "system", "custom"] {
        expect(&option(&page, sound)).to_be_visible();
    }
    // The system chooses its own sound, so there is nothing to play.
    expect(&page.get_by_test_id("notify-sound-play-chime")).to_be_visible();
    expect(&page.get_by_test_id("notify-sound-play-system")).to_have_count(0);

    // Escape closes the menu and not the settings.
    expect(&menu(&page)).to_be_visible();
    page.press("Escape");
    expect(&menu(&page)).to_be_hidden();
    expect(&trigger(&page)).to_be_visible();

    // A click on Play is a click inside.
    trigger(&page).click();
    page.get_by_test_id("notify-sound-play-chime").click();
    expect(&menu(&page)).to_be_visible();
    page.mouse_click(5.0, 5.0);
    expect(&menu(&page)).to_be_hidden();
}

/// The language is set as the page loads.
fn long_names() {
    let how = Open {
        size: Some((964, 600)),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/notifications_tab.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-tab-notifications").click();
    let row = page.get_by_test_id("setting-row-notifications.onAgentIdle");
    expect(&row).to_be_visible();
    expect(&row).to_contain_text(pattern("[\u{430}-\u{44f}]", ""));
    let sounds = page.locator(r#"button[data-testid^="notify-sound-on"]"#);
    expect(&sounds).to_have_count(6);
    let past = sounds.evaluate_all(
        r#"(controls) => controls.map((control) => {
          const row = control.closest('[data-testid^="setting-row-notifications."]');
          if (!row) throw new Error('a sound control outside of its row');
          return control.getBoundingClientRect().right - row.getBoundingClientRect().right;
        })"#,
    );
    let past: Vec<f64> = serde_json::from_value(past).expect("a number for each");
    for pixels in past {
        assert!(pixels < 1.0, "a control is {pixels} pixels past its row");
    }
}

fn refused_file() {
    let page = open_tab();
    // Off is the default, so a choice that was lost would look like it.
    choose(&page, "chime");
    expect(&menu(&page)).to_be_hidden();
    poll(|| saved(&page)["sounds"]["onAgentIdle"].clone()).to_be("chime");
    expect(&trigger(&page)).to_contain_text("Chime");

    let reason = "gong.wav is 8.2 MB, over the 2 MB limit";
    set_mock(
        &page,
        "__mockCustomSoundPick",
        json!({ "status": "refused", "reason": reason }),
    );
    choose(&page, "custom");
    expect(&refusal(&page)).to_have_text(reason);
    expect(&trigger(&page)).to_contain_text("Chime");
    let seen = saved(&page);
    assert_eq!(seen["sounds"]["onAgentIdle"], "chime");
    assert_eq!(seen["customSounds"], json!({}));

    choose(&page, "rise");
    expect(&refusal(&page)).to_have_count(0);
}

/// The mock answers as a closed dialog does when no other answer is set.
fn cancelled_pick() {
    let page = open_tab();
    choose(&page, "chime");
    expect(&trigger(&page)).to_contain_text("Chime");
    let before = saved(&page);

    choose(&page, "custom");
    expect(&menu(&page)).to_be_hidden();
    expect(&trigger(&page)).to_contain_text("Chime");
    expect(&refusal(&page)).to_have_count(0);
    assert_eq!(saved(&page), before);
}

fn failed_pick() {
    let page = open_tab();
    let errors_before = page_errors();
    let reason = "The file dialog could not open";
    set_mock(&page, "__mockCustomSoundPickRejects", json!(reason));
    choose(&page, "custom");
    expect(&refusal(&page)).to_have_text(reason);
    assert_eq!(page_errors(), errors_before);
    expect(&trigger(&page)).to_contain_text("Off");
}

fn custom_file() {
    let page = open_tab();
    let name = "my-gong-sound.wav";
    set_mock(
        &page,
        "__mockCustomSoundPick",
        json!({ "status": "picked", "fileName": name }),
    );
    choose(&page, "custom");
    expect(&trigger(&page)).to_contain_text(name);
    poll(|| saved(&page)["customSounds"]["onAgentIdle"].clone()).to_be(name);

    trigger(&page).click();
    let custom = option(&page, "custom");
    expect(&custom).to_have_attribute("aria-checked", "true");
    expect(&custom).to_be_focused();
    page.press("ArrowUp");
    expect(&option(&page, "system")).to_be_focused();
    page.press("ArrowDown");
    expect(&custom).to_be_focused();
}

fn previews() {
    let page = open_tab();
    page.evaluate(
        "() => {
          const created = [];
          window.__audioCreated = created;
          window.Audio = class {
            constructor(source) { created.push(String(source)); }
            play() { return Promise.resolve(); }
            pause() {}
            addEventListener() {}
            removeEventListener() {}
          };
        }",
    );
    // A built page has a hash behind the name of the sound: `chime-Dk3z.wav`.
    let started = || {
        page.evaluate(
            r"() => window.__audioCreated.map((source) => /([a-z]+)(?:-[\w-]+)?\.wav/.exec(source)?.[1] ?? source)",
        )
    };
    choose(&page, "chime");
    poll(started).to_be(json!(["chime"]));

    trigger(&page).click();
    page.get_by_test_id("notify-sound-play-rise").click();
    poll(started).to_be(json!(["chime", "rise"]));
    expect(&trigger(&page)).to_contain_text("Chime");
}

fn mute_and_badge() {
    let page = open_tab();
    let before = saved(&page);
    assert_eq!(before["muted"], false);
    assert_eq!(before["appBadge"], true);

    page.get_by_test_id("setting-row-notifications.muted")
        .click();
    poll(|| saved(&page)["muted"].clone()).to_be(true);
    assert_eq!(saved(&page)["appBadge"], true);

    page.get_by_test_id("setting-row-notifications.appBadge")
        .click();
    poll(|| saved(&page)["appBadge"].clone()).to_be(false);
    let after = saved(&page);
    assert_eq!(after["muted"], true);
    for kept in ["toasts", "desktop", "sounds"] {
        assert_eq!(after[kept], before[kept], "{kept} changed");
    }
}

fn both_channels_off() {
    let page = open_tab();
    choose(&page, "rise");
    expect(&trigger(&page)).to_contain_text("Rise");
    page.get_by_test_id("notify-channel-onAgentIdle-toast")
        .click();
    page.get_by_test_id("notify-channel-onAgentIdle-desktop")
        .click();
    expect(&trigger(&page)).to_be_disabled();
    expect(&trigger(&page)).to_contain_text("Rise");
}
