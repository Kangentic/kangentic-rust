//! The card Relay: which relay is used, its address, and the test whether it answers.
use serde_json::{Value, json};

use super::{address, card, close_settings, hosted_tab, saved, set_bridge, tab_with};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

const HOSTED: &str = "wss://relay.kangentic.com";
const LOCAL: &str = "ws://127.0.0.1:8080";

/// One of the choices `local`, `hosted` and `custom`.
fn mode(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("mobile-relay-mode-{name}"))
}

fn hosted_mark(page: &Page) -> Locator {
    page.get_by_test_id("mobile-relay-hosted-mark")
}

fn test_button(page: &Page) -> Locator {
    page.get_by_test_id("mobile-relay-test-connection")
}

fn verdict(page: &Page) -> Locator {
    page.get_by_test_id("mobile-relay-test-result")
}

/// What is wrong with the address.
fn address_error(page: &Page) -> Locator {
    page.get_by_test_id("mobile-relay-url-error")
}

/// Why the relay did not answer.
fn test_error(page: &Page) -> Locator {
    page.get_by_test_id("mobile-relay-test-error")
}

/// What each test of a relay finds from now on.
#[track_caller]
fn relay_answers(page: &Page, answer: Value) {
    page.evaluate_with(
        "(answer) => { window.__mockTestRelay = () => Promise.resolve(answer); }",
        answer,
    );
}

#[track_caller]
fn expect_read_only(field: &Locator) {
    expect(field).to_have_attribute("readonly", "");
}

pub fn hosted() {
    let page = hosted_tab();
    expect(&page.get_by_role(&Role::of("switch"))).to_be_visible();
    expect(&mode(&page, "hosted")).to_have_attribute("aria-checked", "true");
    expect(&mode(&page, "hosted")).to_have_text("Kangentic");
    // Read only and not disabled, so that the address can be selected and copied.
    let field = address(&page);
    expect(&field).to_have_value(HOSTED);
    expect_read_only(&field);
    expect(&field).not().to_be_disabled();
    expect(&hosted_mark(&page)).to_be_visible();
    // The name of a card, and not of a row in it once more.
    expect(&card(&page, "Relay")).to_have_count(1);
    expect(&card(&page, "Phones")).to_be_visible();
    expect(&page.get_by_text("Paired Devices")).to_have_count(0);

    // Of each link its share of the card's width, the gap before its icon, and its left edge. One look, so all is of one layout.
    let [relay, app]: [[f64; 3]; 2] = page.read(
        "(ids) => ids.map((id) => {
          const link = document.querySelector(`[data-testid=\"${id}\"]`);
          const box = link.getBoundingClientRect();
          const gap = link.querySelector('svg').getBoundingClientRect().left - link.querySelector('span').getBoundingClientRect().right;
          return [box.width / link.closest('section').getBoundingClientRect().width, gap, box.left];
        })",
        ["mobile-relay-docs-link", "mobile-get-app-docs-link"],
    );
    assert!(relay[0] < 0.6, "{relay:?}");
    assert!(app[0] < 0.6, "{app:?}");
    assert!((relay[1] - app[1]).abs() < 2.0, "{relay:?} {app:?}");
    assert!((relay[2] - app[2]).abs() < 2.0, "{relay:?} {app:?}");
    close_settings(&page);
}

/// Nobody but a screen reader hears the label, and nobody but who sees has the shield. So both have to say the same in each mode.
pub fn mark_of_the_hosted_relay() {
    let page = hosted_tab();
    let field = address(&page);
    let mark = hosted_mark(&page);
    let choices = page
        .get_by_test_id("mobile-relay-mode")
        .get_by_role(&Role::of("radio"));
    // A build for users has no Local.
    expect(&choices).to_have_texts(&["Local", "Kangentic", "Custom"]);
    expect(&field).to_have_value(HOSTED);
    expect(&mark).to_be_visible();
    expect(&field).to_have_attribute("aria-label", "Relay address, the Kangentic-operated relay");
    expect(&page.get_by_test_id("mobile-relay-official-badge")).to_have_count(0);
    expect(&page.get_by_text_exactly("Official")).to_have_count(0);

    mode(&page, "local").click();
    poll(|| saved(&page, "relayMode")).to_be("local");
    expect(&field).to_have_value(LOCAL);
    expect_read_only(&field);
    expect(&mark).to_have_count(0);
    expect(&field).to_have_attribute("aria-label", "Relay address");

    mode(&page, "custom").click();
    expect(&field).to_be_visible();
    expect(&field).not().to_have_attribute("readonly", "");
    expect(&mark).to_have_count(0);
    expect(&field).to_have_attribute("aria-label", "Relay address");
    close_settings(&page);
}

pub fn own_address() {
    let page = hosted_tab();
    let field = address(&page);
    expect(&field).to_have_value(HOSTED);
    expect_read_only(&field);
    mode(&page, "custom").click();
    expect(&field).not().to_have_attribute("readonly", "");
    poll(|| saved(&page, "relayMode")).to_be("custom");
    // With the address of the hosted relay in it, the choice would look as if it had done nothing.
    expect(&field).to_have_value("");

    field.fill("http://relay.mock.dev");
    field.blur();
    expect(&address_error(&page)).to_be_visible();
    poll(|| saved(&page, "relayUrl")).to_be("");

    // Each save ends the connections of all phones, so a key alone saves nothing.
    field.fill("");
    field.press_sequentially("wss://relay.mock.dev");
    poll(|| saved(&page, "relayUrl")).to_be("");
    field.blur();
    poll(|| saved(&page, "relayUrl")).to_be("wss://relay.mock.dev/");
    close_settings(&page);
}

/// Somebody clicks into the address to copy it, and leaves. That chooses no other relay. A save would have landed at once, so one look
/// after it is enough.
pub fn leaving_the_hosted_address() {
    let page = hosted_tab();
    let field = address(&page);
    expect_read_only(&field);
    field.click();
    field.blur();
    assert_eq!(saved(&page, "relayMode"), "hosted");
    assert_eq!(saved(&page, "relayUrl"), "");

    // Now with an address that was typed before, which the page still has.
    mode(&page, "custom").click();
    poll(|| saved(&page, "relayMode")).to_be("custom");
    field.fill("wss://relay.stale-draft.dev");
    field.blur();
    poll(|| saved(&page, "relayUrl")).to_be("wss://relay.stale-draft.dev/");
    mode(&page, "hosted").click();
    poll(|| saved(&page, "relayMode")).to_be("hosted");
    expect_read_only(&field);
    field.click();
    field.blur();
    assert_eq!(saved(&page, "relayMode"), "hosted");
    close_settings(&page);
}

pub fn test_connection() {
    let page = hosted_tab();
    let button = test_button(&page);
    let result = verdict(&page);
    let field = address(&page);
    // The same icon as on the button of the agents that does the same.
    expect(&button.locator(".lucide-signal")).to_be_visible();
    let before = present(field.try_bounding_box(), "place of the address");

    // The mock's own relay says neither its version nor how long it took.
    button.click();
    expect(&result).to_have_text("Reachable");
    expect(&result).to_have_accessible_description("");
    expect(&test_error(&page)).to_have_count(0);

    relay_answers(
        &page,
        json!({ "reachable": true, "version": "0.4.0", "latencyMs": 42 }),
    );
    button.click();
    expect(&result).to_have_text("Reachable, 42 ms");
    expect(&result).to_have_attribute("data-reachable", "true");
    expect(&result).to_have_accessible_description("Relay v0.4.0");
    // Plain words. Only the icon has the color.
    expect(&result).not().to_have_class(pattern(r"\bbg-", ""));
    expect(&result).not().to_have_class(pattern("rounded", ""));
    expect(&result.locator("svg")).to_have_class(pattern("text-active", ""));

    expect(&result).to_be_visible();
    let of_field = present(field.try_bounding_box(), "place of the address");
    let of_result = present(result.try_bounding_box(), "place of the verdict");
    let of_button = present(button.try_bounding_box(), "place of the button");
    assert!(
        (of_result.middle().1 - of_field.middle().1).abs() <= 1.0,
        "{of_result:?} {of_field:?}"
    );
    // A wider verdict would make its column wider, and the choice beside it narrower.
    assert!(
        of_result.width <= of_button.width,
        "{of_result:?} {of_button:?}"
    );

    relay_answers(
        &page,
        json!({ "reachable": false, "reason": "ECONNREFUSED" }),
    );
    button.click();
    let no_response = page.get_by_text("No response");
    expect(&no_response).to_be_visible();
    expect(&no_response).to_have_accessible_description("ECONNREFUSED");
    expect(&result).not().to_have_class(pattern(r"\bbg-", ""));
    expect(&result.locator("svg")).to_have_class(pattern("text-attention", ""));
    expect(&test_error(&page)).to_have_text("ECONNREFUSED");
    let after = present(field.try_bounding_box(), "place of the address");
    assert!((after.y - before.y).abs() < 1.0, "{after:?} {before:?}");
    close_settings(&page);
}

pub fn places_with_an_own_address() {
    let page = hosted_tab();
    set_bridge(&page, json!({ "relayMode": "custom" }));
    let field = address(&page);
    field.fill("wss://relay.example.com");
    relay_answers(
        &page,
        json!({ "reachable": true, "version": null, "latencyMs": 7 }),
    );
    test_button(&page).click();
    expect(&verdict(&page)).to_be_visible();

    let choice = present(
        page.get_by_test_id("mobile-relay-mode").try_bounding_box(),
        "place of the choice",
    );
    let field = present(field.try_bounding_box(), "place of the address");
    let result = present(verdict(&page).try_bounding_box(), "place of the verdict");
    let button = present(test_button(&page).try_bounding_box(), "place of the button");
    assert!((field.x - choice.x).abs() <= 1.0, "{field:?} {choice:?}");
    assert!(
        (field.width - choice.width).abs() <= 1.0,
        "{field:?} {choice:?}"
    );
    assert!(field.y > choice.bottom() - 1.0, "{field:?} {choice:?}");
    assert!(
        (result.middle().1 - field.middle().1).abs() <= 1.0,
        "{result:?} {field:?}"
    );
    // Under its button. In the other column it would be hundreds of pixels to the left.
    assert!(result.x >= button.x - 1.0, "{result:?} {button:?}");
    assert!(result.x <= button.x + 20.0, "{result:?} {button:?}");
    close_settings(&page);
}

/// Both errors say nearly the same, and the one about the address goes first.
pub fn one_error_line() {
    let page = hosted_tab();
    set_bridge(&page, json!({ "relayMode": "custom" }));
    let reason = "PROBE REASON SHOULD BE SUPPRESSED";
    relay_answers(&page, json!({ "reachable": false, "reason": reason }));
    let field = address(&page);
    field.fill("http://not-a-websocket-url");
    field.blur();
    expect(&address_error(&page)).to_be_visible();
    test_button(&page).click();
    expect(&verdict(&page)).to_have_attribute("data-reachable", "false");
    expect(&address_error(&page)).to_be_visible();
    expect(&test_error(&page)).to_have_count(0);
    expect(&page.get_by_text(reason)).to_have_count(0);

    field.fill("wss://relay.example.com");
    field.blur();
    test_button(&page).click();
    expect(&test_error(&page)).to_have_text(reason);
    expect(&address_error(&page)).to_have_count(0);
    close_settings(&page);
}

pub fn another_mode_clears() {
    let page = hosted_tab();
    relay_answers(
        &page,
        json!({ "reachable": false, "reason": "ECONNREFUSED" }),
    );
    test_button(&page).click();
    let no_response = page.get_by_text("No response");
    expect(&no_response).to_be_visible();
    mode(&page, "custom").click();
    expect(&no_response).to_have_count(0);

    let field = address(&page);
    field.fill("http://not-a-websocket-url");
    field.blur();
    expect(&address_error(&page)).to_be_visible();
    mode(&page, "hosted").click();
    expect(&address_error(&page)).to_have_count(0);
    poll(|| saved(&page, "relayMode")).to_be("hosted");
    close_settings(&page);
}

pub fn another_address_during_a_test() {
    let page = tab_with(json!({ "relayMode": "custom", "relayUrl": "wss://relay-one.mock.dev" }));
    // The relay answers only when the test says so.
    page.evaluate(
        "() => {
          window.__mockTestRelay = () => new Promise((resolve) => { window.__resolveTestRelay = resolve; });
        }",
    );
    let button = test_button(&page);
    button.click();
    expect(&button).to_be_disabled();
    // The field is never empty here, which would disable the button too.
    address(&page).fill("wss://relay-two.mock.dev");
    page.evaluate(
        "() => window.__resolveTestRelay({ reachable: false, reason: 'STALE_PROBE_FOR_RELAY_ONE' })",
    );
    // The button first: once it is back, the answer has been dealt with.
    expect(&button).to_be_enabled();
    expect(&button.locator("svg.animate-spin")).to_have_count(0);
    expect(&page.get_by_text("No response")).to_have_count(0);
    close_settings(&page);
}
