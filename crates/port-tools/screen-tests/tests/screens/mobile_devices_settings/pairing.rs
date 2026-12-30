//! Pairing a phone: the code that it scans, the digits that both sides show, and each way in which it ends.
use serde_json::json;

use super::phones::{phone, revoke_device};
use super::{close_settings, hosted_tab, open_tab, page_with, start_button};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

fn code(page: &Page) -> Locator {
    page.get_by_alt_text("Pairing QR code")
}

fn waiting(page: &Page) -> Locator {
    page.get_by_test_id("mobile-pair-waiting")
}

#[track_caller]
fn start(page: &Page) {
    start_button(page).click();
    expect(&code(page)).to_be_visible();
}

#[track_caller]
fn cancel(page: &Page) {
    page.get_by_role(&Role::named("button", "Cancel")).click();
}

/// A phone has scanned the code. Both sides show these digits.
#[track_caller]
fn show_digits(page: &Page, digits: &str) {
    page.evaluate_with(
        "(digits) => window.__mockFireMobilePairingSas({ digits, phoneStaticPublicKeyHex: 'deadbeef' })",
        digits,
    );
}

#[track_caller]
fn expect_digits(page: &Page, digits: &str) {
    expect(&page.get_by_test_id("mobile-pair-sas-digits")).to_have_text(digits);
}

/// Somebody confirms the digits on the phone.
#[track_caller]
fn confirm_on_the_phone(page: &Page, name: &str) {
    page.evaluate_with("(name) => window.__mockCompleteMobilePairing(name)", name);
}

/// The core ends the pairing by itself. `kind` is `cancelled` or `failed`.
#[track_caller]
fn end_by_the_core(page: &Page, kind: &str, reason: &str) {
    page.evaluate_with(
        "(ended) => window.__mockFireMobilePairingEnded(ended)",
        json!({ "kind": kind, "reason": reason }),
    );
}

/// Pairs a phone with this name, from the button to its row in the list.
#[track_caller]
pub fn pair_device(page: &Page, name: &str) {
    start(page);
    show_digits(page, "135790");
    expect_digits(page, "135790");
    confirm_on_the_phone(page, name);
    expect(&phone(page, name)).to_be_visible();
}

pub fn code_and_link() {
    let page = hosted_tab();
    start(&page);
    // A picture that is there, and no broken one.
    poll(|| {
        code(&page)
            .get_attribute("src")
            .is_some_and(|source| source.starts_with("data:image"))
    })
    .to_be(true);

    // Not every system lets a test read the real clipboard.
    page.evaluate(
        "() => {
          window.__copiedPairingLinks = [];
          navigator.clipboard.writeText = (text) => {
            window.__copiedPairingLinks.push(text);
            return Promise.resolve();
          };
        }",
    );
    let copy = page.get_by_role(&Role::named("button", "Copy pairing link"));
    copy.click();
    expect(&page.get_by_role(&Role::named("button", "Copied"))).to_be_visible();
    let copied = page.evaluate("() => window.__copiedPairingLinks");
    assert_eq!(copied, json!(["kangentic-pair://mock"]));
    // It can be copied again.
    expect(&copy).timeout(5_000).to_be_visible();
    close_settings(&page);
}

pub fn cancel_at_the_code() {
    let page = hosted_tab();
    start(&page);
    cancel(&page);
    expect(&code(&page)).to_have_count(0);
    expect(&start_button(&page)).to_be_visible();
    close_settings(&page);
}

/// The computer asks nothing once the phone has said yes.
pub fn confirmed_by_the_phone() {
    let page = hosted_tab();
    let name = "SAS Confirm Device";
    start(&page);
    show_digits(&page, "123456");
    expect(&waiting(&page)).to_be_visible();
    expect_digits(&page, "123456");
    expect(&waiting(&page))
        .not()
        .to_contain_text(pattern(r"[\u{1F300}-\u{1FAFF}]", "u"));

    confirm_on_the_phone(&page, name);
    expect(&page.get_by_text("Paired: SAS Confirm Device")).to_be_visible();
    expect(&phone(&page, name)).to_be_visible();
    expect(&code(&page)).to_have_count(0);
    revoke_device(&page, name);
    close_settings(&page);
}

pub fn cancel_at_the_digits() {
    let page = hosted_tab();
    start_button(&page).click();
    show_digits(&page, "654321");
    expect(&waiting(&page)).to_be_visible();
    cancel(&page);
    expect(&waiting(&page)).to_have_count(0);
    expect(&code(&page)).to_have_count(0);
    expect(&start_button(&page)).to_be_visible();
    close_settings(&page);
}

pub fn ended_by_the_core() {
    let page = hosted_tab();
    start(&page);
    let cancelled = "CANCELLED_REASON_TEXT_SHOULD_NOT_SHOW";
    end_by_the_core(&page, "cancelled", cancelled);
    expect(&code(&page)).to_have_count(0);
    expect(&start_button(&page)).to_be_visible();
    expect(&page.get_by_text(cancelled)).to_have_count(0);

    start(&page);
    let failed = "MOCK_PAIRING_FAILURE_REASON";
    end_by_the_core(&page, "failed", failed);
    expect(&code(&page)).to_have_count(0);
    expect(&start_button(&page)).to_be_visible();
    let error = page.get_by_text(failed);
    expect(&error).to_be_visible();
    expect(&error).to_have_class(pattern("text-danger", ""));

    // The reason is kept outside of the tab, so nothing but closing the tab takes it away.
    close_settings(&page);
    open_tab(&page);
    expect(&start_button(&page)).to_be_visible();
    expect(&error).to_have_count(0);
    close_settings(&page);
}

/// Without the call the core still waits for a phone, and refuses the next pairing.
pub fn closed_in_the_middle() {
    let page = page_with(json!({}));
    let calls = || page.read::<u32>("() => window.__mockCancelPairingCallCount || 0", ());
    page.evaluate("() => { window.__mockCancelPairingCallCount = 0; }");
    open_tab(&page);
    start(&page);
    // The page of 0.74.0 may have called it once as the tab opened, so only more calls than before count.
    let before = calls();
    close_settings(&page);
    let after = calls();
    assert!(after > before, "{after} calls, and {before} before");

    open_tab(&page);
    expect(&start_button(&page)).to_be_visible();
    start(&page);
    close_settings(&page);
}
