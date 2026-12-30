//! Importing from Linear: the two ways to connect it, the list of its teams, its issues in the Import dialog, and the button there
//! that connects a provider again.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Connect Linear > picking Linear with no sign-in opens the two ways in",
        two_ways_in,
    ),
    (
        "Connect Linear > a working API key closes the dialog and lists the teams",
        good_key,
    ),
    (
        "Connect Linear > a key Linear refuses keeps the dialog open with Linear's message",
        refused_key,
    ),
    (
        "Connect Linear > sign-in waits for the browser, and Back cancels it and returns to the choices",
        back_from_the_wait,
    ),
    (
        "Connect Linear > a finished sign-in closes the dialog and lists the teams",
        finished_sign_in,
    ),
    (
        "Connect Linear > a build with no sign-in opens straight on the key steps, with no Back",
        key_only,
    ),
    (
        "Linear sign-in cancel > Escape during the wait sends exactly one cancel",
        escape_cancels_once,
    ),
    (
        "Linear sign-in cancel > a sign-in that already ended sends no cancel on Back or on close",
        ended_cancels_nothing,
    ),
    (
        "Linear team picker > a team already saved says Added and opens its source",
        saved_team,
    ),
    (
        "Linear team picker > a team list that fails on sign-in reopens Connect with Linear's message",
        teams_refused,
    ),
    (
        "Linear team picker > a team list that rejects shows the message inline and does not open Connect",
        teams_unreachable,
    ),
    (
        "Linear issues in the Import dialog > rows show the issue key, and the search finds it",
        issue_key,
    ),
    (
        "Import dialog Connect button > a refused Linear sign-in offers Connect Linear, and a new key clears the banner",
        connect_again,
    ),
    (
        "Import dialog Connect button > Asana gets the same button, and a CLI provider gets none",
        other_providers,
    ),
]);

/// What Linear says to a key or a sign-in it does not take.
const REFUSAL: &str = "Authentication required, not authenticated";
const SAVED_AT: &str = "2026-11-01T00:00:00.000Z";

/// Sets how the mock answers from now on.
#[track_caller]
fn set_mock(page: &Page, name: &str, value: Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

/// How often the page has asked for something that the mock counts.
#[track_caller]
fn times(page: &Page, counter: &str) -> Value {
    page.evaluate_with("(name) => window[name] ?? 0", counter)
}

#[track_caller]
fn cancels(page: &Page) -> Value {
    times(page, "__mockLinearCancelSignInCount")
}

/// Element `linear-setup-<part>` of the dialog that connects Linear.
fn setup(page: &Page, part: &str) -> Locator {
    page.get_by_test_id(&format!("linear-setup-{part}"))
}

fn team(page: &Page, key: &str) -> Locator {
    page.get_by_test_id(&format!("linear-team-{key}"))
}

fn import_dialog(page: &Page) -> Locator {
    page.get_by_test_id("import-dialog")
}

#[track_caller]
fn open_sources(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("import-sources-btn").first().click();
}

/// Chooses Linear as a new source of the import.
#[track_caller]
fn choose_linear(page: &Page) {
    create_project(page, "linear");
    open_sources(page);
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("Linear", "")))
        .click();
}

/// The same in a new page. `answers` is how the mock's Linear answers.
#[track_caller]
fn open_linear(answers: Value) -> Page {
    let page = launch_page();
    set_mock(&page, "__mockLinearPreset", answers);
    choose_linear(&page);
    page
}

/// Opens a saved source by its label.
#[track_caller]
fn open_source(page: &Page, label: &str) {
    open_sources(page);
    page.get_by_text(label).click();
    import_dialog(page).wait_visible(8_000);
}

#[track_caller]
fn save_key(page: &Page, key: &str) {
    setup(page, "api-key-btn").click();
    setup(page, "key-input").fill(key);
    setup(page, "save-btn").click();
}

fn engineering() -> Value {
    json!({
        "id": "linear-src", "source": "linear", "label": "Engineering", "repository": "ENG",
        "url": "https://linear.app/acme/team/ENG/all", "createdAt": SAVED_AT,
    })
}

fn issue(id: &str, key: &str, title: &str, state: &str, order: u32) -> Value {
    json!({
        "externalSource": "linear", "externalUrl": "https://linear.app/acme/issue/ENG-1/title", "externalId": id,
        "displayId": key, "title": title, "state": state, "stateOrder": order, "body": "", "labels": [], "assignee": null,
        "stateCategory": "open", "createdAt": SAVED_AT, "updatedAt": SAVED_AT, "alreadyImported": false,
        "attachmentCount": 0,
    })
}

/// The source of a team with four issues.
#[track_caller]
fn save_source_with_issues(page: &Page) {
    let issues = [
        ("uuid-todo", "ENG-201", "Add CSV export", "Todo", 1),
        ("uuid-review", "ENG-198", "Limit the search", "In Review", 3),
        ("uuid-backlog", "ENG-187", "Migrate the store", "Backlog", 0),
        (
            "uuid-progress",
            "ENG-214",
            "Retry webhook",
            "In Progress",
            2,
        ),
    ]
    .map(|(id, key, title, state, order)| issue(id, key, title, state, order));
    set_mock(page, "__mockImportSourcesPreset", json!([engineering()]));
    set_mock(
        page,
        "__mockImportReconcile",
        json!({ "issues": issues, "added": 4, "updated": 0, "removed": 0 }),
    );
}

fn two_ways_in() {
    set_timeout(30_000);
    let page = open_linear(json!({ "signInAvailable": true }));
    expect(&setup(&page, "dialog")).to_be_visible();
    expect(&setup(&page, "sign-in-btn")).to_be_visible();
    expect(&setup(&page, "api-key-btn")).to_be_visible();
}

fn good_key() {
    set_timeout(30_000);
    let page = open_linear(json!({ "signInAvailable": true }));
    save_key(&page, "lin_api_valid");
    expect(&setup(&page, "dialog")).to_be_hidden();
    expect(&team(&page, "ENG")).to_contain_text("Engineering");
    expect(&team(&page, "DES")).to_contain_text("Design");
    team(&page, "ENG").click();
    expect(&import_dialog(&page)).to_be_visible();
}

fn refused_key() {
    set_timeout(30_000);
    let page = open_linear(json!({ "signInAvailable": true, "invalidKey": "lin_api_revoked" }));
    save_key(&page, "lin_api_revoked");
    expect(&setup(&page, "error")).to_have_text(REFUSAL);
    expect(&setup(&page, "dialog")).to_be_visible();
}

fn back_from_the_wait() {
    set_timeout(30_000);
    let page = open_linear(json!({ "signInAvailable": true }));
    setup(&page, "sign-in-btn").click();
    expect(&setup(&page, "waiting")).to_be_visible();
    setup(&page, "reopen-btn").click();
    poll(|| times(&page, "__mockLinearReopenCount")).to_be(1);

    setup(&page, "back-btn").click();
    expect(&setup(&page, "sign-in-btn")).to_be_visible();
    expect(&setup(&page, "error")).to_have_count(0);
}

fn finished_sign_in() {
    set_timeout(30_000);
    let page = open_linear(json!({ "signInAvailable": true, "signInResult": { "ok": true } }));
    setup(&page, "sign-in-btn").click();
    expect(&setup(&page, "dialog")).to_be_hidden();
    expect(&page.get_by_test_id("linear-team-picker")).to_be_visible();
}

fn key_only() {
    set_timeout(30_000);
    let page = open_linear(json!({ "signInAvailable": false }));
    expect(&setup(&page, "key-input")).to_be_visible();
    expect(&setup(&page, "sign-in-btn")).to_have_count(0);
    expect(&setup(&page, "back-btn")).to_have_count(0);
}

fn escape_cancels_once() {
    let page = open_linear(json!({ "signInAvailable": true }));
    setup(&page, "sign-in-btn").click();
    expect(&setup(&page, "waiting")).to_be_visible();
    page.press("Escape");
    expect(&setup(&page, "dialog")).to_be_hidden();
    poll(|| cancels(&page)).to_be(1);
    settle_frames(&page, 2);
    assert_eq!(cancels(&page), 1);
}

fn ended_cancels_nothing() {
    let declined = "Linear sign-in was declined.";
    let page = open_linear(json!({
        "signInAvailable": true, "signInResult": { "ok": false, "cancelled": false, "error": declined },
    }));
    setup(&page, "sign-in-btn").click();
    expect(&setup(&page, "error")).to_have_text(declined);
    setup(&page, "api-key-btn").click();
    setup(&page, "back-btn").click();
    expect(&setup(&page, "sign-in-btn")).to_be_visible();
    setup(&page, "cancel-btn").click();
    expect(&setup(&page, "dialog")).to_be_hidden();
    settle_frames(&page, 2);
    assert_eq!(times(&page, "__mockLinearSignInCallCount"), 1);
    assert_eq!(cancels(&page), 0);
}

fn saved_team() {
    set_timeout(30_000);
    let page = launch_page();
    set_mock(
        &page,
        "__mockLinearPreset",
        json!({ "state": { "connected": true, "kind": "api_key" } }),
    );
    set_mock(&page, "__mockImportSourcesPreset", json!([engineering()]));
    choose_linear(&page);
    expect(&team(&page, "ENG")).to_contain_text("Added");
    expect(&team(&page, "DES")).not().to_contain_text("Added");
    team(&page, "ENG").click();
    expect(&import_dialog(&page)).to_be_visible();
}

fn teams_refused() {
    set_timeout(30_000);
    let page = open_linear(json!({
        "state": { "connected": true, "kind": "api_key" }, "listTeamsError": REFUSAL,
    }));
    expect(&setup(&page, "dialog")).to_be_visible();
    expect(&setup(&page, "error")).to_have_text(REFUSAL);
}

fn teams_unreachable() {
    set_timeout(30_000);
    let page = open_linear(json!({
        "state": { "connected": true, "kind": "api_key" }, "listTeamsRejects": "fetch failed",
    }));
    expect(&page.get_by_test_id("linear-team-picker-load-error")).to_have_text("fetch failed");
    expect(&page.get_by_test_id("linear-team-picker-loading")).to_have_count(0);
    expect(&setup(&page, "dialog")).to_have_count(0);
}

fn issue_key() {
    set_timeout(30_000);
    let page = launch_page();
    save_source_with_issues(&page);
    create_project(&page, "linear-rows");
    open_source(&page, "Engineering");

    let row = page.get_by_test_id("import-issue-uuid-progress");
    expect(&row).to_contain_text("ENG-214");
    expect(&row).not().to_contain_text("#uuid-progress");

    page.get_by_test_id("import-search").fill("ENG-214");
    expect(&page.locator(r#"[data-testid^="import-issue-"]"#)).to_have_count(1);
}

fn connect_again() {
    set_timeout(30_000);
    let page = launch_page();
    set_mock(
        &page,
        "__mockLinearPreset",
        json!({ "signInAvailable": true }),
    );
    save_source_with_issues(&page);
    set_mock(
        &page,
        "__mockImportCheckCli",
        json!({ "linear": { "available": true, "authenticated": false, "error": REFUSAL } }),
    );
    create_project(&page, "linear-reconnect");
    open_source(&page, "Engineering");

    let banner = page.get_by_test_id("import-cli-error");
    expect(&banner).to_contain_text(REFUSAL);
    page.get_by_test_id("import-connect-provider-btn").click();
    expect(&setup(&page, "dialog")).to_be_visible();
    expect(&setup(&page, "error")).to_have_text(REFUSAL);

    // The next check passes, as with a key that works.
    set_mock(&page, "__mockImportCheckCli", Value::Null);
    save_key(&page, "lin_api_new");
    expect(&setup(&page, "dialog")).to_be_hidden();
    expect(&banner).to_have_count(0);
    expect(&page.get_by_test_id("import-issue-uuid-progress")).to_be_visible();
}

fn other_providers() {
    set_timeout(30_000);
    let page = launch_page();
    set_mock(
        &page,
        "__mockImportSourcesPreset",
        json!([
            {
                "id": "asana-src", "source": "asana", "label": "Launch plan", "repository": "123",
                "url": "https://app.asana.com/0/123/list", "createdAt": SAVED_AT,
            },
            {
                "id": "gh-src", "source": "github_issues", "label": "org/repo", "repository": "org/repo",
                "url": "https://github.com/org/repo", "createdAt": SAVED_AT,
            },
        ]),
    );
    set_mock(
        &page,
        "__mockImportCheckCli",
        json!({ "available": true, "authenticated": false, "error": "Not authenticated" }),
    );
    create_project(&page, "asana-reconnect");

    open_source(&page, "Launch plan");
    let connect = page.get_by_test_id("import-connect-provider-btn");
    expect(&connect).to_have_text("Connect Asana");
    connect.click();
    let asana = page.get_by_test_id("asana-setup-dialog");
    expect(&asana).to_be_visible();
    expect(&page.get_by_test_id("asana-setup-error")).to_have_text("Not authenticated");
    // Escape closes only the dialog on top.
    page.press("Escape");
    expect(&asana).to_be_hidden();
    expect(&import_dialog(&page)).to_be_visible();

    page.press("Escape");
    expect(&import_dialog(&page)).to_be_hidden();
    page.get_by_test_id("import-sources-btn").first().click();
    page.get_by_text_exactly("org/repo").click();
    expect(&page.get_by_test_id("import-cli-error")).to_contain_text("Not authenticated");
    expect(&connect).to_have_count(0);
}
