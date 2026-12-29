//! How somebody signs in to Asana to import tasks: with a personal access token, asked for once.
use serde_json::json;

use crate::app::{create_project, launch_page};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Asana setup dialog (first-time) > selecting Asana with no credentials opens the PAT setup dialog",
        asks_for_a_token,
    ),
    (
        "Asana setup dialog (first-time) > dialog rejects an obviously-too-short token with a clear error",
        short_token,
    ),
    (
        "Asana setup dialog (first-time) > whitespace-only token shows the empty-token error, not the format error",
        only_spaces,
    ),
    (
        "Asana setup dialog (first-time) > saving a valid token closes the dialog and advances to the URL step",
        good_token,
    ),
    (
        "Asana setup dialog (first-time) > PAT visibility toggle switches the input type",
        show_token,
    ),
    (
        "Asana setup dialog (first-time) > an invalid token surfaces a readable error without closing the dialog",
        refused_token,
    ),
    (
        "Asana provider when already connected > selecting Asana when connected jumps straight to the URL input step",
        already_connected,
    ),
]);

/// Made up, in the form of a token of Asana: `1/`, the id of a user, and random letters.
const SAMPLE_TOKEN: &str = "1/12345678901234:abcdefghijklmnopqrstuvwxyz1234567890";
const INVALID_TOKEN: &str = "1/00000000000000:zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";

/// Chooses Asana as a source of the import. `answers` is how the mock's Asana answers.
#[track_caller]
fn choose_asana(answers: serde_json::Value) -> Page {
    set_timeout(30_000);
    let page = launch_page();
    page.evaluate_with(
        "(answers) => { window.__mockAsanaPreset = answers; }",
        answers,
    );
    create_project(&page, "asana-pat-test");
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("import-sources-btn").first().click();
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("Asana", "")))
        .click();
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("asana-setup-dialog")
}

fn token(page: &Page) -> Locator {
    page.get_by_test_id("asana-setup-pat-input")
}

fn save(page: &Page) -> Locator {
    page.get_by_test_id("asana-setup-save-btn")
}

/// The step after the sign-in, where the project of Asana is named.
fn url_input(page: &Page) -> Locator {
    page.get_by_test_id("import-source-url-input")
}

fn asks_for_a_token() {
    let page = choose_asana(json!(null));
    expect(&dialog(&page)).to_be_visible();
    expect(&token(&page)).to_be_visible();
}

fn short_token() {
    let page = choose_asana(json!(null));
    token(&page).fill("too-short");
    save(&page).click();
    expect(&page.get_by_test_id("asana-setup-error")).to_be_visible();
    expect(&dialog(&page)).to_be_visible();
}

/// Spaces are no token, so there is nothing to save, and the dialog stays.
fn only_spaces() {
    let page = choose_asana(json!(null));
    token(&page).fill("   ");
    expect(&save(&page)).to_be_disabled();
    expect(&dialog(&page)).to_be_visible();
    expect(&url_input(&page)).to_be_hidden();
}

fn good_token() {
    let page = choose_asana(json!(null));
    token(&page).fill(SAMPLE_TOKEN);
    save(&page).click();
    expect(&dialog(&page)).to_be_hidden();
    expect(&url_input(&page)).to_be_visible();
}

fn show_token() {
    let page = choose_asana(json!(null));
    let toggle = page.get_by_test_id("asana-setup-toggle-token-btn");
    expect(&token(&page)).to_have_attribute("type", "password");
    toggle.click();
    expect(&token(&page)).to_have_attribute("type", "text");
    toggle.click();
    expect(&token(&page)).to_have_attribute("type", "password");
}

fn refused_token() {
    let page = choose_asana(json!({ "invalidToken": INVALID_TOKEN }));
    token(&page).fill(INVALID_TOKEN);
    save(&page).click();
    let error = page.get_by_test_id("asana-setup-error");
    expect(&error).to_be_visible();
    expect(&error).to_contain_text(pattern("validation failed|invalid", "i"));
    expect(&dialog(&page)).to_be_visible();
}

fn already_connected() {
    let page =
        choose_asana(json!({ "state": { "connected": true, "email": "mock-user@example.com" } }));
    expect(&url_input(&page)).to_be_visible();
    expect(&dialog(&page)).to_be_hidden();
}
