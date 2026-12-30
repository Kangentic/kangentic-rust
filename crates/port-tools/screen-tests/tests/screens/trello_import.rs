//! Cards of a Trello board come into the backlog. Without these a user could be stuck on the way to Trello, not learn why it refused a
//! key, choose the wrong board, or not find a card by the number that Trello shows.
//!
//! There are two ways in. One signs in through the browser with Kangentic's key, and the other takes a key of the user's own.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Connect Trello > a build with no Kangentic key opens straight on the own-key steps, with no Back",
        only_an_own_key,
    ),
    (
        "Connect Trello > with a Kangentic key, sign-in waits on the browser with nothing to paste",
        waits_for_the_browser,
    ),
    (
        "Connect Trello > a sign-in Trello hands back closes the dialog on the board picker, whose Back row returns to the providers",
        signed_in,
    ),
    (
        "Connect Trello > a declined sign-in goes back to the two ways in with the reason",
        declined,
    ),
    (
        "Connect Trello > a key Trello refuses shows Trello's text under the key, and the dialog stays open",
        refused_key,
    ),
    (
        "Connect Trello > Back from the waiting screen stops the sign-in and returns to the two ways in",
        back_from_the_wait,
    ),
    (
        "Connect Trello > Back from the own-key steps returns to the two ways in when sign-in is offered",
        back_from_the_own_key,
    ),
    (
        "Connect Trello > a list refusal opens the two ways in with Trello's text above them",
        refused_list_above_both_ways,
    ),
    (
        "Connect Trello > a Connect that rejects shows the message under the token",
        connect_that_fails,
    ),
    (
        "Connect Trello > an approval page that fails to open shows the message under the API key",
        approval_page_that_fails,
    ),
    (
        "Connect Trello > an auth status that rejects falls back to the own-key steps",
        status_that_fails,
    ),
    (
        "Connect Trello > a key or token with a space is refused under its own field",
        key_with_a_space,
    ),
    (
        "Trello sign-in cancel > Back from the waiting screen sends exactly one cancel",
        back_cancels_once,
    ),
    (
        "Trello sign-in cancel > Cancel during the wait sends exactly one cancel",
        cancel_cancels_once,
    ),
    (
        "Trello sign-in cancel > Escape during the wait sends exactly one cancel",
        escape_cancels_once,
    ),
    (
        "Trello sign-in cancel > a sign-in that already ended sends no cancel on Back or on close",
        nothing_left_to_cancel,
    ),
    (
        "Trello board picker > boards sit under their Workspace, and a board already saved says Added and opens it",
        boards_by_workspace,
    ),
    (
        "Trello board picker > a board that is not saved yet is added by its own URL",
        new_board,
    ),
    (
        "Trello board picker > a board with no Workspace sits under Other boards",
        board_without_a_workspace,
    ),
    (
        "Trello board picker > a board list Trello refuses reopens Connect with Trello's text",
        refused_list,
    ),
    (
        "Trello board picker > a board list that rejects shows the message inline and does not open Connect",
        list_that_fails,
    ),
    (
        "Trello cards in the Import dialog > rows show the card number, and the search finds it",
        number_of_a_card,
    ),
    (
        "Trello cards in the Import dialog > the Status menu lists the board's lists in board order",
        lists_in_their_order,
    ),
    (
        "Trello cards in the Import dialog > a refused token offers Connect Trello, and a new token clears the banner",
        new_token,
    ),
]);

const DECLINED: &str = "Trello sign-in was declined.";

/// Sets what the mock reads when it answers for Trello or for an import.
#[track_caller]
fn preset(page: &Page, name: &str, value: &Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

#[track_caller]
fn open_sources(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("import-sources-btn").first().click();
}

#[track_caller]
fn open_trello(page: &Page) {
    open_sources(page);
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("Trello", "")))
        .click();
}

/// The app after a click on Trello in the list of what one can import from. The mock answers for Trello as `trello` says.
#[track_caller]
fn open(project: &str, trello: &Value) -> Page {
    set_timeout(30_000);
    let page = launch_page();
    preset(&page, "__mockTrelloPreset", trello);
    create_project(&page, project);
    open_trello(&page);
    page
}

/// The same for a user who has connected with a key of their own.
#[track_caller]
fn open_connected(project: &str, mut trello: Value) -> Page {
    trello["state"] = json!({ "connected": true, "kind": "own-key" });
    open(project, &trello)
}

/// A part of the dialog Connect Trello.
fn part(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("trello-setup-{name}"))
}

#[track_caller]
fn connect_with(page: &Page, key: &str, token: &str) {
    part(page, "key-input").fill(key);
    part(page, "token-input").fill(token);
    part(page, "save-btn").click();
}

/// How often the page has asked the core for something.
#[track_caller]
fn calls(page: &Page, counter: &str) -> Value {
    page.evaluate_with("(counter) => window[counter] ?? 0", counter)
}

fn only_an_own_key() {
    let page = open("trello-own-key-only", &json!({ "signInAvailable": false }));
    expect(&part(&page, "dialog")).to_be_visible();
    expect(&part(&page, "key-input")).to_be_visible();
    expect(&part(&page, "sign-in-btn")).to_have_count(0);
    expect(&part(&page, "back-btn")).to_have_count(0);
    // There is no key to approve yet.
    expect(&part(&page, "open-approval-btn")).to_be_disabled();
}

fn waits_for_the_browser() {
    let page = open("trello-sign-in", &json!({ "signInAvailable": true }));
    let sign_in = part(&page, "sign-in-btn");
    expect(&sign_in).to_be_visible();
    expect(&part(&page, "own-key-btn")).to_be_visible();

    sign_in.click();
    expect(&part(&page, "waiting")).to_contain_text("Waiting for Trello in your browser");
    expect(&part(&page, "token-input")).to_have_count(0);
    poll(|| calls(&page, "__mockTrelloSignInCallCount")).to_be(1);

    part(&page, "reopen-btn").click();
    poll(|| calls(&page, "__mockTrelloReopenCount")).to_be(1);
}

fn signed_in() {
    let page = open(
        "trello-sign-in-done",
        &json!({ "signInAvailable": true, "signInResult": { "ok": true } }),
    );
    part(&page, "sign-in-btn").click();
    expect(&part(&page, "dialog")).to_be_hidden();
    let picker = page.get_by_test_id("trello-board-picker");
    expect(&picker).to_be_visible();
    expect(&picker.get_by_test_id("import-submenu-header")).to_have_text("Trello");

    picker.get_by_test_id("import-submenu-back-btn").click();
    expect(&picker).to_have_count(0);
    expect(&page.get_by_test_id("import-provider-trello")).to_be_visible();
    expect(&part(&page, "dialog")).to_have_count(0);
}

/// The answer of a user who said no in the browser.
fn declined_answer() -> Value {
    json!({
        "signInAvailable": true,
        "signInResult": { "ok": false, "cancelled": false, "error": DECLINED },
    })
}

fn declined() {
    let page = open("trello-sign-in-declined", &declined_answer());
    part(&page, "sign-in-btn").click();
    expect(&part(&page, "error")).to_have_text(DECLINED);
    expect(&part(&page, "sign-in-btn")).to_be_visible();
    expect(&part(&page, "own-key-btn")).to_be_visible();
}

fn refused_key() {
    let page = open(
        "trello-bad-key",
        &json!({ "signInAvailable": false, "invalidKey": "made-up-key" }),
    );
    connect_with(&page, "made-up-key", "ATTAtoken");
    expect(&part(&page, "key-error")).to_have_text("invalid key");
    expect(&part(&page, "token-error")).to_have_count(0);
    expect(&part(&page, "dialog")).to_be_visible();
}

fn back_from_the_wait() {
    let page = open("trello-back", &json!({ "signInAvailable": true }));
    part(&page, "sign-in-btn").click();
    expect(&part(&page, "waiting")).to_be_visible();
    part(&page, "back-btn").click();
    expect(&part(&page, "own-key-btn")).to_be_visible();
    // The user stopped it, so there is nothing to tell.
    expect(&part(&page, "error")).to_have_count(0);
}

fn back_from_the_own_key() {
    let page = open("trello-own-key-back", &json!({ "signInAvailable": true }));
    part(&page, "own-key-btn").click();
    expect(&part(&page, "key-input")).to_be_visible();
    part(&page, "back-btn").click();
    expect(&part(&page, "sign-in-btn")).to_be_visible();
    expect(&part(&page, "key-input")).to_have_count(0);
}

fn refused_list_above_both_ways() {
    let page = open_connected(
        "trello-initial-error",
        json!({ "signInAvailable": true, "listBoardsError": "invalid token" }),
    );
    expect(&part(&page, "error")).to_have_text("invalid token");
    expect(&part(&page, "sign-in-btn")).to_be_visible();
}

fn connect_that_fails() {
    let page = open(
        "trello-connect-rejects",
        &json!({ "signInAvailable": false, "connectRejects": "Keychain unavailable" }),
    );
    connect_with(&page, "key-1", "ATTAtoken");
    expect(&part(&page, "token-error")).to_have_text("Keychain unavailable");
    expect(&part(&page, "dialog")).to_be_visible();
}

fn approval_page_that_fails() {
    let page = open(
        "trello-approval-rejects",
        &json!({ "signInAvailable": false, "openApprovalRejects": "No browser" }),
    );
    part(&page, "key-input").fill("key-1");
    part(&page, "open-approval-btn").click();
    expect(&part(&page, "key-error")).to_have_text("No browser");
    expect(&part(&page, "token-error")).to_have_count(0);
}

fn status_that_fails() {
    let page = open(
        "trello-status-rejects",
        &json!({ "signInAvailable": true, "authStatusRejects": "status failed" }),
    );
    expect(&part(&page, "key-input")).to_be_visible();
    expect(&part(&page, "sign-in-btn")).to_have_count(0);
}

fn key_with_a_space() {
    let page = open("trello-spaces", &json!({ "signInAvailable": false }));
    connect_with(&page, "key with space", "ATTAtoken");
    expect(&part(&page, "key-error"))
        .to_have_text("A key or token has no spaces. Copy it again from Trello.");
    expect(&part(&page, "dialog")).to_be_visible();
}

/// The dialog while it waits for the browser.
#[track_caller]
fn open_waiting(project: &str) -> Page {
    let page = open(project, &json!({ "signInAvailable": true }));
    part(&page, "sign-in-btn").click();
    expect(&part(&page, "waiting")).to_be_visible();
    page
}

#[track_caller]
fn expect_one_cancel(page: &Page) {
    let cancels = || calls(page, "__mockTrelloCancelSignInCount");
    poll(cancels).to_be(1);
    // A second one would come as the page draws what follows.
    settle_frames(page, 2);
    assert_eq!(cancels(), 1);
}

fn back_cancels_once() {
    let page = open_waiting("trello-cancel-back");
    part(&page, "back-btn").click();
    expect(&part(&page, "own-key-btn")).to_be_visible();
    expect_one_cancel(&page);
}

fn cancel_cancels_once() {
    let page = open_waiting("trello-cancel-btn");
    part(&page, "cancel-btn").click();
    expect(&part(&page, "dialog")).to_be_hidden();
    expect_one_cancel(&page);
}

fn escape_cancels_once() {
    let page = open_waiting("trello-cancel-escape");
    page.press("Escape");
    expect(&part(&page, "dialog")).to_be_hidden();
    expect_one_cancel(&page);
}

fn nothing_left_to_cancel() {
    let page = open("trello-cancel-resolved", &declined_answer());
    part(&page, "sign-in-btn").click();
    expect(&part(&page, "error")).to_have_text(DECLINED);
    part(&page, "own-key-btn").click();
    part(&page, "back-btn").click();
    expect(&part(&page, "sign-in-btn")).to_be_visible();
    part(&page, "cancel-btn").click();
    expect(&part(&page, "dialog")).to_be_hidden();
    settle_frames(&page, 2);
    assert_eq!(calls(&page, "__mockTrelloSignInCallCount"), 1);
    assert_eq!(calls(&page, "__mockTrelloCancelSignInCount"), 0);
}

fn boards_by_workspace() {
    set_timeout(30_000);
    let page = launch_page();
    preset(
        &page,
        "__mockTrelloPreset",
        &json!({ "state": { "connected": true, "kind": "own-key" } }),
    );
    preset(
        &page,
        "__mockImportSourcesPreset",
        &json!([source(
            "trello-bugs",
            "Bugs",
            "DeF456zw",
            "https://trello.com/b/DeF456zw/bugs",
        )]),
    );
    create_project(&page, "trello-picker");
    open_trello(&page);

    let groups = page.get_by_test_id("trello-workspace-group");
    expect(&groups).to_have_count(2);
    expect(&groups.nth(0)).to_contain_text("Acme Product");
    expect(&groups.nth(0).locator(r#"[data-testid^="trello-board-"]"#)).to_have_count(2);
    expect(&groups.nth(1)).to_contain_text("Marketing");

    let saved = page.get_by_test_id("trello-board-DeF456zw");
    expect(&saved).to_contain_text("Added");
    expect(&page.get_by_test_id("trello-board-AbC123xy"))
        .not()
        .to_contain_text("Added");
    saved.click();
    expect(&page.get_by_test_id("import-dialog")).to_be_visible();
}

fn new_board() {
    let page = open_connected("trello-picker-pick", json!({}));
    page.get_by_test_id("trello-board-GhI789uv").click();
    poll(|| page.evaluate("() => window.__lastImportSourcesAddInput ?? null")).to_be(json!({
        "source": "trello",
        "url": "https://trello.com/b/GhI789uv/launch-checklist",
    }));
}

fn board_without_a_workspace() {
    let page = open_connected(
        "trello-picker-other",
        json!({
            "boards": [
                {
                    "id": "board-a",
                    "shortLink": "AbC123xy",
                    "name": "Sprint board",
                    "url": "https://trello.com/b/AbC123xy/sprint-board",
                    "workspaceName": "Acme Product",
                },
                {
                    "id": "board-solo",
                    "shortLink": "ZzZ000aa",
                    "name": "Personal",
                    "url": "https://trello.com/b/ZzZ000aa/personal",
                    "workspaceName": null,
                },
            ],
        }),
    );
    let groups = page.get_by_test_id("trello-workspace-group");
    expect(&groups).to_have_count(2);
    let others = groups.having_text("Other boards");
    expect(&others.get_by_test_id("trello-board-ZzZ000aa")).to_be_visible();
}

fn refused_list() {
    let page = open_connected(
        "trello-picker-refused",
        json!({ "listBoardsError": "invalid token" }),
    );
    expect(&part(&page, "dialog")).to_be_visible();
    expect(&part(&page, "token-error")).to_have_text("invalid token");
}

fn list_that_fails() {
    let page = open_connected(
        "trello-picker-rejects",
        json!({ "listBoardsRejects": "fetch failed" }),
    );
    expect(&page.get_by_test_id("trello-board-picker-load-error")).to_have_text("fetch failed");
    expect(&part(&page, "dialog")).to_have_count(0);
}

/// A board that the project already imports from.
fn source(id: &str, label: &str, board: &str, url: &str) -> Value {
    json!({
        "id": id,
        "source": "trello",
        "label": label,
        "repository": board,
        "url": url,
        "createdAt": "2026-11-01T00:00:00.000Z",
    })
}

/// A card of the board. Its list has a place on the board, and the id ends in `number`.
fn card(number: u32, shown: &str, title: &str, list: &str, place: u32, labels: &[&str]) -> Value {
    json!({
        "externalSource": "trello",
        "externalId": format!("6731f2a00000000000000{number}"),
        "externalUrl": "https://trello.com/c/Xk92LmQa",
        "displayId": shown,
        "title": title,
        "body": "",
        "labels": labels,
        "assignee": null,
        "state": list,
        "stateOrder": place,
        "stateCategory": "open",
        "createdAt": "2026-11-01T00:00:00.000Z",
        "updatedAt": "2026-11-01T00:00:00.000Z",
        "alreadyImported": false,
        "attachmentCount": 0,
    })
}

/// The app in a project that imports from a board with four cards, one in each list.
#[track_caller]
fn launch_with_cards(project: &str) -> Page {
    let page = launch_page();
    preset(
        &page,
        "__mockImportSourcesPreset",
        &json!([source(
            "trello-src",
            "Sprint board",
            "AbC123xy",
            "https://trello.com/b/AbC123xy/sprint-board",
        )]),
    );
    let cards = json!([
        card(
            101,
            "#138",
            "Invite emails land in spam",
            "To Do",
            1,
            &["bug", "green"]
        ),
        card(
            102,
            "#142",
            "Export the weekly report as CSV",
            "Doing",
            2,
            &[]
        ),
        card(
            103,
            "#121",
            "Dark mode for the billing page",
            "Backlog",
            0,
            &[]
        ),
        card(104, "#140", "Shipped the onboarding email", "Done", 3, &[]),
    ]);
    preset(
        &page,
        "__mockImportReconcile",
        &json!({ "issues": cards, "added": 4, "updated": 0, "removed": 0 }),
    );
    create_project(&page, project);
    page
}

/// Opens the dialog with the cards of the board.
#[track_caller]
fn open_cards(page: &Page) {
    open_sources(page);
    page.get_by_text("Sprint board").click();
    page.get_by_test_id("import-dialog").wait_visible(8_000);
}

fn number_of_a_card() {
    set_timeout(30_000);
    let page = launch_with_cards("trello-rows");
    open_cards(&page);
    let row = page.get_by_test_id("import-issue-6731f2a00000000000000101");
    expect(&row).to_contain_text("#138");
    expect(&row)
        .not()
        .to_contain_text("6731f2a00000000000000101");

    page.get_by_test_id("import-search").fill("#142");
    expect(&page.locator(r#"[data-testid^="import-issue-"]"#)).to_have_count(1);
}

fn lists_in_their_order() {
    set_timeout(30_000);
    let page = launch_with_cards("trello-status-order");
    open_cards(&page);
    page.get_by_role(&Role::named("button", pattern("^Status", "")))
        .click();
    expect(&page.locator(r#"[data-testid^="filter-option-status-"]"#))
        .to_have_texts(&["Backlog", "To Do", "Doing", "Done"]);
}

fn new_token() {
    set_timeout(30_000);
    let page = launch_with_cards("trello-reconnect");
    preset(
        &page,
        "__mockTrelloPreset",
        &json!({ "signInAvailable": false }),
    );
    let refusal = json!({ "available": true, "authenticated": false, "error": "invalid token" });
    preset(&page, "__mockImportCheckCli", &json!({ "trello": refusal }));
    open_cards(&page);

    let banner = page.get_by_test_id("import-cli-error");
    let connect = page.get_by_test_id("import-connect-provider-btn");
    expect(&banner).to_contain_text("invalid token");
    expect(&connect).to_have_text("Connect Trello");
    connect.click();
    expect(&part(&page, "dialog")).to_be_visible();
    expect(&part(&page, "token-error")).to_have_text("invalid token");

    // With a token that works the next check passes.
    preset(&page, "__mockImportCheckCli", &Value::Null);
    connect_with(&page, "key-1", "ATTAnewtoken");
    expect(&part(&page, "dialog")).to_be_hidden();
    expect(&banner).to_have_count(0);
    expect(&page.get_by_test_id("import-issue-6731f2a00000000000000102")).to_be_visible();
}
