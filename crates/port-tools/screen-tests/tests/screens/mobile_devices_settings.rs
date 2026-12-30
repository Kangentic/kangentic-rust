//! The Mobile Devices tab of the settings: the switch of the bridge to the phones, the relay between them, pairing a phone, and the
//! phones that are paired.
//!
//! Without it an address could be sent to a relay that the user did not choose, a pairing could stay open after its window has closed,
//! or a phone could have more rights than its tile says. What is asked of the core has tests in the crate of the tab.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

mod pairing;
mod phones;
mod relay;

pub const FILE: File = File::free(&[
    (
        "Mobile Devices settings tab > tab appears below the separator and is visible with no project open",
        without_a_project,
    ),
    (
        "Mobile Devices settings tab > the relay controls are hidden, not greyed out, when mobileBridge.enabled === false",
        bridge_off,
    ),
    (
        "Mobile Devices settings tab > hosted mode renders the enable toggle, relay mode choice, resolved URL, and card headers, and both docs links are the same label-sized pill",
        relay::hosted,
    ),
    (
        "Mobile Devices settings tab > the address field is the whole provenance claim: the shield marks only the hosted relay, and no badge returns",
        relay::mark_of_the_hosted_relay,
    ),
    (
        "Mobile Devices settings tab > toggling enable persists mobileBridge.enabled to global config",
        bridge_switch,
    ),
    (
        "Mobile Devices settings tab > selecting Custom makes the address field editable and empty, an invalid address shows an error and is not saved, and a valid one is saved normalized once, on blur",
        relay::own_address,
    ),
    (
        "Mobile Devices settings tab > blurring the read-only relay address in hosted mode does not persist relayMode: custom, nor does it after a custom address was drafted",
        relay::leaving_the_hosted_address,
    ),
    (
        "Mobile Devices settings tab > Test connection shows the bare verdict, the version and latency a relay reports, and why there was no response, and none of it moves the address field",
        relay::test_connection,
    ),
    (
        "Mobile Devices settings tab > in custom mode the address field sits under the picker at its width, level with the verdict, which stays in the button column",
        relay::places_with_an_own_address,
    ),
    (
        "Mobile Devices settings tab > the relay row prints ONE error line: a draft validation error suppresses the probe reason",
        relay::one_error_line,
    ),
    (
        "Mobile Devices settings tab > switching the relay mode clears a stale test result, and a stale draft error, rather than showing them next to the new mode",
        relay::another_mode_clears,
    ),
    (
        "Mobile Devices settings tab > retargeting mid-probe discards the stale reply AND resets the spinner (does not strand the button disabled)",
        relay::another_address_during_a_test,
    ),
    (
        "Mobile Devices settings tab > clicking \"Pair a device\" starts pairing and renders a QR code, and \"Copy pairing link\" writes the pairing URI to the clipboard and shows Copied feedback",
        pairing::code_and_link,
    ),
    (
        "Mobile Devices settings tab > cancelling an in-progress pairing clears the QR and returns to the start button",
        pairing::cancel_at_the_code,
    ),
    (
        "Mobile Devices settings tab > the waiting panel shows the SAS digits with no emoji, and the phone confirm frame auto-enrolls the device with no second tap",
        pairing::confirmed_by_the_phone,
    ),
    (
        "Mobile Devices settings tab > cancelling from the waiting panel cancels pairing without adding a device",
        pairing::cancel_at_the_digits,
    ),
    (
        "Mobile Devices settings tab > a pairing-ended push clears the ceremony: a \"cancelled\" one shows no error, and a \"failed\" one shows its reason until the tab is closed",
        pairing::ended_by_the_core,
    ),
    (
        "Mobile Devices settings tab > closing Settings mid-ceremony cancels the pairing, and \"Pair a device\" shows a fresh QR after reopening",
        pairing::closed_in_the_middle,
    ),
    (
        "Mobile Devices settings tab > each paired device shows its key fingerprint, its connection state in its own words and color, and the Dev badge only when the dev rig added it",
        phones::list,
    ),
    (
        "Mobile Devices settings tab > a device that connects after the list was rendered updates its own badge, even while another device stays connected",
        phones::connects_later,
    ),
    (
        "Mobile Devices settings tab > Edit phone: Save renames with one call and leaves the permissions alone, a whitespace-only name renames nothing, and Enter saves",
        phones::renames,
    ),
    (
        "Mobile Devices settings tab > Escape closes Edit phone, discards the draft, and leaves Settings open",
        phones::escape,
    ),
    (
        "Mobile Devices settings tab > on the tile the lit segment makes no setDeviceCapabilities call, and View only and Full control apply at once",
        phones::levels_on_the_tile,
    ),
    (
        "Mobile Devices settings tab > a rejected tile permission change toasts and leaves the level where it was",
        phones::refused_level,
    ),
    (
        "Mobile Devices settings tab > a rejected Edit phone save toasts, keeps the dialog open and re-enables Save",
        phones::refused_save,
    ),
    (
        "Mobile Devices settings tab > Custom opens Edit phone with Custom lit and Cancel changes nothing, a section switch sets its rows, an exact preset lights that preset, and a mix saves as Custom",
        phones::custom,
    ),
    (
        "Mobile Devices settings tab > at the 964x600 window floor, Edit phone scrolls its switches and keeps Save on screen",
        phones::smallest_window,
    ),
    (
        "Mobile Devices settings tab > revoke: Cancel keeps the device, Revoke removes it via revokeDevice() and the confirm text includes the fingerprint",
        phones::revoke,
    ),
    (
        "Mobile Devices settings tab > a search matching only one section id in a two-id header still reveals that section's body (regression)",
        search,
    ),
]);

/// The app with a project and with the bridge on, over the hosted relay. `bridge` is what is set otherwise.
#[track_caller]
fn page_with(bridge: Value) -> Page {
    let page = launch_page();
    create_project(&page, &format!("Mobile Devices Test {}", run_id()));
    set_bridge(
        &page,
        json!({ "enabled": true, "relayMode": "hosted", "relayUrl": "" }),
    );
    set_bridge(&page, bridge);
    page
}

/// The same with its tab open.
#[track_caller]
fn tab_with(bridge: Value) -> Page {
    let page = page_with(bridge);
    open_tab(&page);
    page
}

#[track_caller]
fn hosted_tab() -> Page {
    tab_with(json!({}))
}

/// Sets it through the store, so that a tab that is open follows.
#[track_caller]
fn set_bridge(page: &Page, bridge: Value) {
    page.evaluate_with(
        "(mobileBridge) => window.__zustandStores.config.getState().updateConfig({ mobileBridge })",
        bridge,
    );
}

/// What is saved of the bridge.
#[track_caller]
fn saved(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "async (name) => (await window.electronAPI.config.getGlobal()).mobileBridge?.[name] ?? null",
        name,
    )
}

fn bridge_toggle(page: &Page) -> Locator {
    page.get_by_role(&Role::named("switch", "Mobile bridge"))
}

fn tab_button(page: &Page) -> Locator {
    page.get_by_role(&Role::exactly("button", "Mobile Devices"))
}

#[track_caller]
fn open_tab(page: &Page) {
    open_settings(page);
    tab_button(page).click();
    // It is there whether the bridge is on or off.
    expect(&bridge_toggle(page)).to_be_visible();
}

/// Closes the settings by an Escape that the page itself sends, so it does not matter what has the focus.
#[track_caller]
fn close_settings(page: &Page) {
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

fn address(page: &Page) -> Locator {
    page.get_by_test_id("mobile-relay-url-input")
}

fn card(page: &Page, name: &str) -> Locator {
    page.get_by_role(&Role::exactly("heading", name))
}

fn start_button(page: &Page) -> Locator {
    page.get_by_role(&Role::named("button", "Pair a device"))
}

fn without_a_project() {
    let page = launch_page();
    open_settings(&page);
    expect(&tab_button(&page)).to_be_visible();
    tab_button(&page).click();
    expect(&bridge_toggle(&page)).to_be_visible();
}

/// Clicks a link to the docs, and looks at what the browser of the system would open.
#[track_caller]
fn expect_opens(page: &Page, link: &Locator, url: &str) {
    page.evaluate("() => { window.__openedExternalUrls = []; }");
    link.click();
    poll(|| page.evaluate("() => window.__openedExternalUrls")).to_be(json!([url]));
}

/// Both links to the docs stay. Whoever has no app yet, or has not decided about the relay, has not switched the bridge on.
fn bridge_off() {
    let page = tab_with(json!({ "enabled": false }));
    expect(&page.get_by_test_id("mobile-relay-card")).to_have_count(0);
    expect(&page.get_by_test_id("mobile-phones-card")).to_have_count(0);
    let docs = page.get_by_test_id("mobile-bridge-docs");
    expect(&docs).to_be_visible();
    let of_relay = docs.get_by_test_id("mobile-relay-docs-link");
    expect(&of_relay).to_be_visible();
    let of_app = docs.get_by_test_id("mobile-get-app-docs-link");
    expect(&of_app).to_be_visible();
    // Two links, and not the steps with pictures that stood here once.
    expect(&docs.locator("img")).to_have_count(0);
    expect(&docs.get_by_role(&Role::of("button"))).to_have_count(2);
    expect(&docs.get_by_test_id("mobile-get-app-step-group")).to_have_count(0);
    expect(&docs.get_by_test_id("mobile-get-app-step-optin")).to_have_count(0);
    expect_opens(&page, &of_app, "https://kangentic.com/mobile/");
    expect_opens(&page, &of_relay, "https://kangentic.com/relay/");
    close_settings(&page);

    set_bridge(&page, json!({ "relayMode": "custom" }));
    open_tab(&page);
    expect(&docs).to_be_visible();
    expect(&address(&page)).to_have_count(0);
    expect(&page.get_by_test_id("mobile-relay-mode")).to_have_count(0);
    expect(&page.get_by_test_id("mobile-pair-start")).to_have_count(0);
    close_settings(&page);
}

fn bridge_switch() {
    let page = hosted_tab();
    let toggle = page.get_by_role(&Role::of("switch"));
    expect(&toggle).to_have_attribute("aria-checked", "true");
    for is_on in [false, true] {
        toggle.click();
        expect(&toggle).to_have_attribute("aria-checked", is_on.to_string());
        poll(|| saved(&page, "enabled")).to_be(is_on);
    }
    close_settings(&page);
}

/// Each card has several names in the search. A match of one has to show the card with all that is in it, and a card without a match
/// goes with all that is in it. The words here belong to one name each.
fn search() {
    let page = tab_with(json!({ "relayMode": "custom" }));
    let words = page.get_by_test_id("settings-search");
    // Of the address, and not of the choice above it.
    words.fill("websocket");
    expect(&card(&page, "Relay")).to_be_visible();
    expect(&address(&page)).to_be_visible();
    words.fill("");
    expect(&card(&page, "Phones")).to_be_visible();
    close_settings(&page);

    // Of the relay's choice, and of nothing in the other card.
    set_bridge(&page, json!({ "relayMode": "hosted" }));
    open_tab(&page);
    words.fill("official");
    expect(&card(&page, "Phones")).to_have_count(0);
    for gone in ["mobile-pair-start", "mobile-get-app"] {
        expect(&page.get_by_test_id(gone)).not().to_be_visible();
    }
    expect(&card(&page, "Relay")).to_be_visible();
    words.fill("");
    expect(&card(&page, "Phones")).to_be_visible();
    close_settings(&page);

    // The other way round.
    open_tab(&page);
    words.fill("get the app");
    expect(&card(&page, "Relay")).to_have_count(0);
    for gone in ["mobile-relay-mode", "mobile-relay-docs-link"] {
        expect(&page.get_by_test_id(gone)).not().to_be_visible();
    }
    expect(&card(&page, "Phones")).to_be_visible();
    words.fill("");
    expect(&card(&page, "Relay")).to_be_visible();
    close_settings(&page);
}
