//! Import from Jira: the ways in that the Connect dialog offers for a site, the wait for a sign-in in the browser, the lines for what can
//! fail, and the dialog with the items of a board, which leads back to Connect when Jira refuses the saved sign-in.
use serde_json::{Value, json};

use super::import_sources::{SAVED_AT, import_dialog, launch_project, put, read, show_sources};
use crate::app::settle_frames;
use crate::board::{UnrelatedSignIn, seed_unrelated_sign_in};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "Jira in Add Source > a Cloud link with no sign-in opens Connect on the API token steps, and connecting adds the source",
        connects_to_cloud,
    ),
    (
        "Jira in Add Source > a Data Center link opens on two choices; password shows its fields, and Back returns",
        two_choices_of_data_center,
    ),
    (
        "Jira in Add Source > a refused token shows its line and keeps the dialog open with what was typed",
        refused_token,
    ),
    (
        "Jira in Add Source > cancelling Connect from a pasted link stays on the link step with the link kept",
        cancel_keeps_the_link,
    ),
    (
        "Jira in Add Source > with no site signed in, picking Jira opens Connect, and cancelling it returns to the providers",
        connects_on_pick,
    ),
    (
        "Jira in Add Source > typed JQL with two connected sites asks for a search link",
        search_without_a_site,
    ),
    (
        "Jira in Add Source > a source Jira refuses shows main's line without the IPC decoration",
        refused_source,
    ),
    (
        "Jira in Add Source > a saved sign-in Jira refuses reopens Connect with the site and email, and the add carries on once it is replaced",
        refused_sign_in,
    ),
    (
        "Sign in with Atlassian > a Cloud link opens on two equal choices, and sign-in waits on the browser",
        waits_for_the_browser,
    ),
    (
        "Sign in with Atlassian > a declined approval goes back to the choices with Atlassian's message",
        declined_approval,
    ),
    (
        "Sign in with Atlassian > a sign-in that hands back closes Connect and adds the source",
        finished_sign_in,
    ),
    (
        "Sign in with Atlassian > Data Center offers no browser sign-in",
        no_sign_in_for_data_center,
    ),
    (
        "Sign in with Atlassian cancels what waits > Back from the waiting screen sends exactly one cancel",
        back_cancels,
    ),
    (
        "Sign in with Atlassian cancels what waits > Cancel during the wait sends exactly one cancel",
        cancel_cancels,
    ),
    (
        "Sign in with Atlassian cancels what waits > Escape during the wait sends exactly one cancel",
        escape_cancels,
    ),
    (
        "Sign in with Atlassian cancels what waits > a sign-in that already ended sends no cancel on Back or on close",
        nothing_to_cancel,
    ),
    (
        "Jira Connect dialog detection branches > editing the Site to a Cloud site keeps the API token steps even when sign-in is offered",
        typed_cloud_site,
    ),
    (
        "Jira Connect dialog detection branches > a remembered browser sign-in falls to the token steps in a build with no sign-in",
        sign_in_not_available,
    ),
    (
        "Jira Connect dialog detection branches > choosing the API token clears a shown sign-in error, and Back does not bring it back",
        token_clears_the_error,
    ),
    (
        "Import dialog with a Jira source > rows show the issue key and the Status filter lists board columns in board order",
        rows_of_a_board,
    ),
    (
        "Import dialog with a Jira source > a refused saved token offers Connect Jira, which reopens with the site and email filled",
        reconnects,
    ),
    (
        "Import dialog with a Jira source > Reconnect on a browser sign-in starts the sign-in again, straight away",
        reconnects_in_the_browser,
    ),
    (
        "Import dialog with a Jira source > Reconnect on an API token reopens its steps, with Back to the choices when sign-in is offered",
        reconnects_with_a_token,
    ),
    (
        "Import dialog with a Jira source > a failed sync shows the sign-in banner, not the error banner, when the sign-in check then fails",
        failed_sync_without_sign_in,
    ),
    (
        "Import dialog with a Jira source > a failed sync with a sign-in that still passes shows the error banner with Retry, not the sign-in banner",
        failed_sync_with_sign_in,
    ),
    (
        "Jira Connect dialog site edits > a late failure for a site since edited away shows no error and keeps the new site's steps",
        late_failure_of_another_site,
    ),
    (
        "Jira Connect dialog site edits > a Data Center password choice survives editing the Site to another Data Center host",
        keeps_the_password_choice,
    ),
    (
        "Jira Connect dialog failure lines > captcha shows its line and keeps the dialog open",
        fails_with_captcha,
    ),
    (
        "Jira Connect dialog failure lines > password-off shows its line and keeps the dialog open",
        fails_with_password_off,
    ),
    (
        "Jira Connect dialog failure lines > invalid shows its line and keeps the dialog open",
        fails_with_invalid,
    ),
    (
        "Jira Connect dialog failure lines > unreachable with detail shows its line and keeps the dialog open",
        fails_with_unreachable_and_why,
    ),
    (
        "Jira Connect dialog failure lines > unreachable without detail shows its line and keeps the dialog open",
        fails_with_unreachable,
    ),
    (
        "Jira Connect dialog failure lines > rejected pat shows its line and keeps the dialog open",
        fails_with_rejected_token,
    ),
    (
        "Jira Connect dialog failure lines > rejected password shows its line and keeps the dialog open",
        fails_with_rejected_password,
    ),
    (
        "Jira Connect dialog reopen and cancel > a reopen for a rejected Data Center token lands on the token steps, not the two choices",
        reconnects_to_data_center,
    ),
    (
        "Jira Connect dialog reopen and cancel > a Connect still in flight when the user cancels does not carry the add on once it lands",
        connects_after_cancel,
    ),
]);

const CLOUD: &str = "acme.atlassian.net";
const CLOUD_BOARD: &str = "https://acme.atlassian.net/jira/software/projects/ENG/boards/12";
const DATA_CENTER: &str = "jira.example.com";
const DATA_CENTER_BOARD: &str = "https://jira.example.com/secure/RapidBoard.jspa?rapidView=12";
const EMAIL: &str = "dev@example.com";
const TOKEN_REJECTED: &str = "Jira rejected the saved token.";
const DECLINED: &str = "The user did not authorize the app.";

/// A part of the Connect dialog, such as `secret-input`.
fn connect(page: &Page, part: &str) -> Locator {
    page.get_by_test_id(&format!("jira-connect-{part}"))
}

fn dialog(page: &Page) -> Locator {
    connect(page, "dialog")
}

fn link(page: &Page) -> Locator {
    page.get_by_test_id("import-source-url-input")
}

/// The line that says why a source could not be added.
fn source_error(page: &Page) -> Locator {
    page.get_by_test_id("import-source-error")
}

/// The line that says that a source has no sign-in, and its button.
fn no_sign_in(page: &Page) -> Locator {
    page.get_by_test_id("import-cli-error")
}

fn reconnect_button(page: &Page) -> Locator {
    page.get_by_test_id("import-connect-provider-btn")
}

/// Sets what the mock's Jira does.
#[track_caller]
fn set_jira(page: &Page, preset: &Value) {
    put(page, &json!({ "__mockJiraPreset": preset }));
}

fn saved_token() -> Value {
    json!({ "method": "api-token", "email": EMAIL, "account": EMAIL })
}

#[track_caller]
fn pick_jira(page: &Page) {
    show_sources(page);
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("Jira", "")))
        .click();
}

/// Goes to the step that asks for a link of Jira.
#[track_caller]
fn open_link_step(page: &Page) {
    // Without any sign-in the dialog would open before this step.
    seed_unrelated_sign_in(
        page,
        &UnrelatedSignIn {
            preset_name: "__mockJiraPreset",
            hosts_key: "sites",
            host: "unrelated.atlassian.net",
            sign_in: json!({
                "method": "api-token",
                "email": "ops@example.com",
                "account": "ops@example.com",
            }),
        },
    );
    pick_jira(page);
    expect(&link(page)).to_be_visible();
}

/// Picks Jira while no site has a sign-in. The dialog opens at once, and its Site is empty.
#[track_caller]
fn open_connect_on_pick(page: &Page) {
    pick_jira(page);
    expect(&dialog(page)).to_be_visible();
}

#[track_caller]
fn paste(page: &Page, text: &str) {
    link(page).fill(text);
    page.get_by_test_id("import-source-connect-btn").click();
}

/// A new project, where this text was pasted as the link of a source. `preset` is what the mock's Jira does.
#[track_caller]
fn launch_with_link(name: &str, preset: &Value, text: &str) -> Page {
    let page = launch_project(name);
    set_jira(&page, preset);
    open_link_step(&page);
    paste(&page, text);
    page
}

#[track_caller]
fn connect_with(page: &Page, secret: &str) {
    connect(page, "secret-input").fill(secret);
    connect(page, "connect-btn").click();
}

/// Has the core refuse to add a source, with the words as they reach the page.
#[track_caller]
fn refuse_the_source(page: &Page, error: &str) {
    let error = format!("Error invoking remote method 'backlog:importSourcesAdd': {error}");
    put(page, &json!({ "__mockImportSourcesAddError": error }));
}

fn connects_to_cloud() {
    let page = launch_with_link("jira-cloud-connect", &json!({}), CLOUD_BOARD);
    expect(&dialog(&page)).to_be_visible();
    expect(&connect(&page, "site-input")).to_have_value(CLOUD);
    // This build has no sign-in in the browser, so there is only one way in and nothing to go back to.
    expect(&connect(&page, "back-btn")).to_have_count(0);
    expect(&connect(&page, "connect-btn")).to_be_disabled();

    connect(&page, "email-input").fill(EMAIL);
    connect_with(&page, "cloud-token");
    expect(&dialog(&page)).to_be_hidden();
    // Once there is a sign-in, the source is added.
    expect(&import_dialog(&page)).to_be_visible();
    assert_matches(
        &read(&page, "__lastJiraConnectInput"),
        &json!({
            "site": CLOUD,
            "method": "api-token",
            "email": EMAIL,
            "secret": "cloud-token",
        }),
    );
}

fn two_choices_of_data_center() {
    let page = launch_with_link("jira-dc-connect", &json!({}), DATA_CENTER_BOARD);
    let token = connect(&page, "choice-pat");
    expect(&token).to_be_visible();
    connect(&page, "choice-password").click();
    expect(&connect(&page, "username-input")).to_be_visible();
    connect(&page, "back-btn").click();
    expect(&token).to_be_visible();

    token.click();
    expect(&connect(&page, "open-profile-btn")).to_contain_text(DATA_CENTER);
}

fn refused_token() {
    let page = launch_with_link(
        "jira-rejected",
        &json!({ "rejectSecret": "bad-token" }),
        "https://acme.atlassian.net/browse/ENG",
    );
    let email = connect(&page, "email-input");
    email.fill(EMAIL);
    connect_with(&page, "bad-token");
    expect(&connect(&page, "error")).to_have_text("Jira rejected this email and token.");
    expect(&email).to_have_value(EMAIL);
}

fn cancel_keeps_the_link() {
    let page = launch_with_link("jira-cancel-connect", &json!({}), CLOUD_BOARD);
    expect(&dialog(&page)).to_be_visible();
    connect(&page, "cancel-btn").click();
    expect(&dialog(&page)).to_be_hidden();
    // The user pasted the link and may want to try it again.
    expect(&link(&page)).to_have_value(CLOUD_BOARD);
    expect(&import_dialog(&page)).to_have_count(0);
}

fn connects_on_pick() {
    let page = launch_project("jira-connect-on-pick");
    open_connect_on_pick(&page);
    expect(&connect(&page, "site-input")).to_have_value("");
    expect(&link(&page)).to_have_count(0);

    connect(&page, "cancel-btn").click();
    expect(&dialog(&page)).to_have_count(0);
    expect(&page.get_by_test_id("import-provider-jira")).to_be_visible();
}

fn search_without_a_site() {
    let page = launch_with_link(
        "jira-two-sites",
        &json!({ "sites": {
            CLOUD: saved_token(),
            DATA_CENTER: { "method": "pat", "account": "dev" },
        } }),
        "project = ENG AND sprint in openSprints()",
    );
    expect(&source_error(&page)).to_have_text("Paste a search link so the site is known.");
    expect(&dialog(&page)).to_have_count(0);
}

/// Pastes the link of a board whose site has a sign-in, and has the core refuse it.
#[track_caller]
fn launch_refused(name: &str, error: &str) -> Page {
    let page = launch_project(name);
    set_jira(&page, &json!({ "sites": { CLOUD: saved_token() } }));
    refuse_the_source(&page, error);
    open_link_step(&page);
    paste(&page, CLOUD_BOARD);
    page
}

fn refused_source() {
    let page = launch_refused(
        "jira-no-board",
        "RefusalError: No board 12 that this account can open.",
    );
    expect(&source_error(&page)).to_have_text("No board 12 that this account can open.");
    // This says nothing against the sign-in, so nobody is asked for another one.
    expect(&dialog(&page)).to_have_count(0);
}

fn refused_sign_in() {
    // The name of the error says that the saved sign-in is what failed.
    let page = launch_refused(
        "jira-refused-sign-in",
        &format!("SignInRefusedError: {TOKEN_REJECTED}"),
    );
    expect(&dialog(&page)).to_be_visible();
    expect(&connect(&page, "error")).to_have_text(TOKEN_REJECTED);
    expect(&connect(&page, "site-input")).to_have_value(CLOUD);
    expect(&connect(&page, "email-input")).to_have_value(EMAIL);

    // With the new token Jira takes the source that it refused.
    put(&page, &json!({ "__mockImportSourcesAddError": null }));
    connect_with(&page, "new-token");
    expect(&dialog(&page)).to_be_hidden();
    expect(&import_dialog(&page)).to_be_visible();
}

/// How often the mock has counted something. It begins to count with the first one.
#[track_caller]
fn count(page: &Page, name: &str) -> u64 {
    page.read("(name) => window[name] ?? 0", name)
}

#[track_caller]
fn sign_ins(page: &Page) -> u64 {
    count(page, "__mockJiraSignInCallCount")
}

#[track_caller]
fn cancels(page: &Page) -> u64 {
    count(page, "__mockJiraCancelSignInCount")
}

/// The sign-in in the browser is offered, and nobody finishes it.
fn sign_in_waits() -> Value {
    json!({ "signInAvailable": true })
}

/// The sign-in in the browser is offered, and the user says no there.
fn sign_in_declined() -> Value {
    json!({
        "signInAvailable": true,
        "signInResult": { "ok": false, "cancelled": false, "error": DECLINED },
    })
}

fn waits_for_the_browser() {
    let page = launch_with_link("jira-sign-in-wait", &sign_in_waits(), CLOUD_BOARD);
    let sign_in = connect(&page, "choice-sign-in");
    let token = connect(&page, "choice-api-token");
    let back = connect(&page, "back-btn");
    expect(&sign_in).to_contain_text("Sign in with Atlassian");
    expect(&token).to_contain_text("Use an API token");
    sign_in.click();

    expect(&connect(&page, "waiting")).to_contain_text("Waiting for Atlassian in your browser");
    poll(|| sign_ins(&page)).to_be(1);
    assert_eq!(
        read(&page, "__lastJiraSignInInput"),
        json!({ "site": "https://acme.atlassian.net" })
    );
    connect(&page, "reopen-btn").click();
    poll(|| count(&page, "__mockJiraReopenCount")).to_be(1);

    // Back ends the wait, and that is no failure to speak of.
    back.click();
    expect(&sign_in).to_be_visible();
    expect(&connect(&page, "error")).to_have_count(0);

    token.click();
    expect(&connect(&page, "email-input")).to_be_visible();
    back.click();
    expect(&sign_in).to_be_visible();
}

fn declined_approval() {
    let page = launch_with_link(
        "jira-sign-in-declined",
        &sign_in_declined(),
        "https://acme.atlassian.net/browse/ENG",
    );
    let sign_in = connect(&page, "choice-sign-in");
    sign_in.click();
    expect(&connect(&page, "error")).to_have_text(DECLINED);
    expect(&sign_in).to_be_visible();
    expect(&connect(&page, "choice-api-token")).to_be_visible();
}

fn finished_sign_in() {
    let page = launch_with_link(
        "jira-sign-in-done",
        &json!({
            "signInAvailable": true,
            "signInResult": { "ok": true, "site": CLOUD, "account": EMAIL },
        }),
        CLOUD_BOARD,
    );
    connect(&page, "choice-sign-in").click();
    expect(&dialog(&page)).to_be_hidden();
    expect(&import_dialog(&page)).to_be_visible();
}

fn no_sign_in_for_data_center() {
    let page = launch_with_link("jira-dc-no-sign-in", &sign_in_waits(), DATA_CENTER_BOARD);
    expect(&connect(&page, "choice-pat")).to_be_visible();
    expect(&connect(&page, "choice-sign-in")).to_have_count(0);
}

/// Pastes the link of a board and chooses the sign-in in the browser.
#[track_caller]
fn launch_sign_in(name: &str, preset: &Value) -> Page {
    let page = launch_with_link(name, preset, CLOUD_BOARD);
    connect(&page, "choice-sign-in").click();
    page
}

/// One cancel was sent, and no second one follows.
#[track_caller]
fn expect_one_cancel(page: &Page) {
    poll(|| cancels(page)).to_be(1);
    settle_frames(page, 2);
    assert_eq!(cancels(page), 1);
}

fn back_cancels() {
    let page = launch_sign_in("jira-cancel-back", &sign_in_waits());
    expect(&connect(&page, "waiting")).to_be_visible();
    connect(&page, "back-btn").click();
    expect(&connect(&page, "choice-sign-in")).to_be_visible();
    expect_one_cancel(&page);
}

fn cancel_cancels() {
    let page = launch_sign_in("jira-cancel-btn", &sign_in_waits());
    expect(&connect(&page, "waiting")).to_be_visible();
    connect(&page, "cancel-btn").click();
    expect(&dialog(&page)).to_be_hidden();
    expect_one_cancel(&page);
}

fn escape_cancels() {
    let page = launch_sign_in("jira-cancel-escape", &sign_in_waits());
    expect(&connect(&page, "waiting")).to_be_visible();
    page.press("Escape");
    expect(&dialog(&page)).to_be_hidden();
    expect_one_cancel(&page);
}

fn nothing_to_cancel() {
    let page = launch_sign_in("jira-cancel-resolved", &sign_in_declined());
    expect(&connect(&page, "error")).to_have_text(DECLINED);
    connect(&page, "choice-api-token").click();
    connect(&page, "back-btn").click();
    expect(&connect(&page, "choice-sign-in")).to_be_visible();
    connect(&page, "cancel-btn").click();
    expect(&dialog(&page)).to_be_hidden();
    settle_frames(&page, 2);
    assert_eq!(sign_ins(&page), 1);
    assert_eq!(cancels(&page), 0);
}

/// Writes down each site that the dialog asks about, to tell when it has asked.
#[track_caller]
fn record_detections(page: &Page) {
    page.evaluate(
        "() => {
          window.__detectCalls = [];
          window.__mockJiraDetectSiteHook = (site) => { window.__detectCalls.push(site); };
        }",
    );
}

/// Types another site into the dialog and leaves the field, which makes the dialog ask what kind of site it is.
#[track_caller]
fn type_site(page: &Page, site: &str) {
    let field = connect(page, "site-input");
    field.fill(site);
    field.blur();
}

/// The same, and waits until the dialog has asked and drawn the answer. `record_detections` comes first.
#[track_caller]
fn type_site_and_wait(page: &Page, site: &str) {
    type_site(page, site);
    poll(|| page.read::<Vec<String>>("() => window.__detectCalls", ()))
        .until(|asked| asked.iter().any(|asked| asked == site));
    settle_frames(page, 2);
}

fn typed_cloud_site() {
    let page = launch_project("jira-edit-site-cloud");
    set_jira(&page, &sign_in_waits());
    record_detections(&page);
    open_connect_on_pick(&page);
    expect(&connect(&page, "site-input")).to_be_visible();
    type_site_and_wait(&page, CLOUD);

    expect(&connect(&page, "email-input")).to_be_visible();
    expect(&connect(&page, "choice-sign-in")).to_have_count(0);
    assert_eq!(sign_ins(&page), 0);
}

fn token_clears_the_error() {
    let page = launch_sign_in("jira-token-clears-error", &sign_in_declined());
    let error = connect(&page, "error");
    expect(&error).to_have_text(DECLINED);
    connect(&page, "choice-api-token").click();
    expect(&connect(&page, "email-input")).to_be_visible();
    expect(&error).to_have_count(0);

    connect(&page, "back-btn").click();
    expect(&connect(&page, "choice-sign-in")).to_be_visible();
    expect(&error).to_have_count(0);
}

/// An item of a board of Jira. `place` is where its state stands on the board.
fn item(id: &str, key: &str, title: &str, state: &str, place: u32) -> Value {
    json!({
        "externalId": id,
        "externalSource": "jira",
        "externalUrl": format!("https://acme.atlassian.net/browse/{key}"),
        "title": title,
        "body": "",
        "labels": [],
        "assignee": null,
        "state": state,
        "stateOrder": place,
        "stateCategory": "open",
        "workItemType": "Story",
        "displayId": key,
        "priority": "High",
        "createdAt": SAVED_AT,
        "updatedAt": SAVED_AT,
        "alreadyImported": false,
        "attachmentCount": 0,
    })
}

/// A new project with a saved board of three items, whose site has the sign-in of a token.
#[track_caller]
fn launch_with_board(name: &str) -> Page {
    let page = launch_project(name);
    let found = json!({ "issues": [
        item("10003", "ENG-150", "Reviewed thing", "In Review", 2),
        item("10001", "ENG-142", "Todo thing", "To Do", 0),
        item("10002", "ENG-145", "Doing thing", "In Progress", 1),
    ] });
    put(
        &page,
        &json!({
            "__mockImportSourcesPreset": [{
                "id": "jira-src",
                "source": "jira",
                "label": "ENG board",
                "repository": "https://acme.atlassian.net::board::12",
                "url": CLOUD_BOARD,
                "createdAt": SAVED_AT,
            }],
            "__mockImportCached": found,
            "__mockImportReconcile": found,
            "__mockJiraPreset": { "sites": { CLOUD: saved_token() } },
        }),
    );
    page
}

/// Opens the items of the saved board.
#[track_caller]
fn open_board(page: &Page) {
    show_sources(page);
    page.get_by_text("ENG board").click();
    expect(&import_dialog(page)).to_be_visible();
}

/// Has Jira refuse the token that is saved for this site.
#[track_caller]
fn refuse_saved_token(page: &Page, site: &str) {
    page.evaluate_with(
        "([site, error]) => {
          window.__mockImportCheckCli = (source, repository) => (
            source === 'jira' && repository.startsWith(`https://${site}::`)
              ? { available: true, authenticated: false, error }
              : null
          );
        }",
        json!([site, TOKEN_REJECTED]),
    );
}

fn sign_in_not_available() {
    let page = launch_with_board("jira-oauth-unavailable");
    set_jira(
        &page,
        &json!({
            "signInAvailable": false,
            "sites": { CLOUD: { "method": "oauth", "account": EMAIL } },
        }),
    );
    refuse_saved_token(&page, CLOUD);
    open_board(&page);
    reconnect_button(&page).click();

    expect(&connect(&page, "email-input")).to_be_visible();
    expect(&connect(&page, "waiting")).to_have_count(0);
    assert_eq!(sign_ins(&page), 0);
}

fn rows_of_a_board() {
    let page = launch_with_board("jira-import-rows");
    open_board(&page);
    let row = page.get_by_test_id("import-issue-10001");
    expect(&row).to_contain_text("ENG-142");
    let status = page.get_by_role(&Role::named("button", "Status"));
    status.click();
    expect(&page.locator(r#"[data-testid^="filter-option-status-"]"#)).to_have_texts(&[
        "To Do",
        "In Progress",
        "In Review",
    ]);
    // Its own button closes the menu. Escape would close the dialog.
    status.click();
    expect(&page.get_by_test_id("filter-menu-status")).to_be_hidden();

    row.click();
    page.get_by_test_id("import-execute-btn").click();
    assert_matches(
        &read(&page, "__lastImportExecuteInput")["issues"][0],
        &json!({ "externalId": "10001", "priority": "High", "itemType": "Story" }),
    );
}

fn reconnects() {
    let page = launch_with_board("jira-reconnect");
    refuse_saved_token(&page, CLOUD);
    open_board(&page);
    expect(&no_sign_in(&page)).to_contain_text(TOKEN_REJECTED);
    reconnect_button(&page).click();
    expect(&dialog(&page)).to_be_visible();
    expect(&connect(&page, "site-input")).to_have_value(CLOUD);
    expect(&connect(&page, "email-input")).to_have_value(EMAIL);
    expect(&connect(&page, "secret-input")).to_have_value("");
    // The dialog says why it opened, until the user tries something.
    expect(&connect(&page, "error")).to_have_text(TOKEN_REJECTED);

    put(&page, &json!({ "__mockImportCheckCli": null }));
    connect_with(&page, "new-token");
    expect(&dialog(&page)).to_be_hidden();
    expect(&no_sign_in(&page)).to_have_count(0);
    expect(&page.get_by_test_id("import-issue-10001")).to_be_visible();
}

fn reconnects_in_the_browser() {
    let page = launch_with_board("jira-reconnect-oauth");
    set_jira(
        &page,
        &json!({
            "signInAvailable": true,
            "sites": { CLOUD: { "method": "oauth", "account": EMAIL } },
        }),
    );
    refuse_saved_token(&page, CLOUD);
    open_board(&page);
    reconnect_button(&page).click();
    expect(&connect(&page, "waiting")).to_be_visible();
    poll(|| sign_ins(&page)).to_be(1);
    expect(&connect(&page, "email-input")).to_have_count(0);

    // From there Back leads to both ways in.
    connect(&page, "back-btn").click();
    expect(&connect(&page, "choice-api-token")).to_be_visible();
}

fn reconnects_with_a_token() {
    let page = launch_with_board("jira-reconnect-token");
    set_jira(
        &page,
        &json!({ "signInAvailable": true, "sites": { CLOUD: saved_token() } }),
    );
    refuse_saved_token(&page, CLOUD);
    open_board(&page);
    reconnect_button(&page).click();
    expect(&connect(&page, "email-input")).to_have_value(EMAIL);
    assert_eq!(sign_ins(&page), 0);
    connect(&page, "back-btn").click();
    expect(&connect(&page, "choice-sign-in")).to_be_visible();
}

fn retry(page: &Page) -> Locator {
    page.get_by_role(&Role::named("button", "Retry"))
}

fn failed_sync_without_sign_in() {
    let page = launch_with_board("jira-sync-auth");
    // The sign-in is good until Jira was asked for the items. That fails, and the next look at the sign-in finds it gone.
    page.evaluate(
        "() => {
          window.__mockImportReconcileFailUntilCleared = true;
          window.__mockImportCheckCli = (source) => (
            source === 'jira' && (window.__mockImportReconcileCallCount ?? 0) > 0
              ? { available: true, authenticated: false }
              : null
          );
        }",
    );
    open_board(&page);
    expect(&reconnect_button(&page)).to_be_visible();
    expect(&retry(&page)).to_have_count(0);
}

fn failed_sync_with_sign_in() {
    let page = launch_with_board("jira-sync-error");
    put(
        &page,
        &json!({ "__mockImportReconcileFailUntilCleared": true }),
    );
    open_board(&page);
    expect(&retry(&page)).to_be_visible();
    expect(&no_sign_in(&page)).to_have_count(0);
}

fn late_failure_of_another_site() {
    let page = launch_project("jira-stale-detect");
    // The question about site A stays open until the test lets it fail. Site B answers at once.
    page.evaluate(
        "() => {
          window.__mockJiraDetectSiteHook = (site) => (
            site === 'a.example.com'
              ? new Promise((_, reject) => {
                window.__rejectSiteA = () => reject(new Error('unreachable'));
              })
              : undefined
          );
        }",
    );
    open_connect_on_pick(&page);
    expect(&connect(&page, "site-input")).to_be_visible();
    type_site(&page, "a.example.com");
    type_site(&page, "b.example.com");
    // B is a Data Center, so the steps for a token of the Cloud make way for those of a profile.
    let profile = connect(&page, "open-profile-btn");
    expect(&profile).to_contain_text("b.example.com");

    page.evaluate("() => { window.__rejectSiteA(); }");
    settle_frames(&page, 2);
    expect(&connect(&page, "error")).to_have_count(0);
    expect(&profile).to_contain_text("b.example.com");
}

fn keeps_the_password_choice() {
    let page = launch_project("jira-dc-password-kept");
    record_detections(&page);
    open_link_step(&page);
    paste(&page, DATA_CENTER_BOARD);
    connect(&page, "choice-password").click();
    let user_name = connect(&page, "username-input");
    expect(&user_name).to_be_visible();

    type_site_and_wait(&page, "jira.other.example.com");
    expect(&user_name).to_be_visible();
    expect(&connect(&page, "open-profile-btn")).to_have_count(0);
}

/// Connects to a Data Center with a token (`pat`) or a `password`. Jira answers with `result`, and the dialog has to say `line`.
#[track_caller]
fn fails_to_connect(method: &str, result: Value, line: &str) {
    let page = launch_with_link(
        "jira-failure-line",
        &json!({ "connectResult": result }),
        DATA_CENTER_BOARD,
    );
    connect(&page, &format!("choice-{method}")).click();
    if method == "password" {
        connect(&page, "username-input").fill("dev");
    }
    connect_with(&page, "some-secret");
    expect(&connect(&page, "error")).to_have_text(line);
    expect(&dialog(&page)).to_be_visible();
}

fn fails_with_captcha() {
    fails_to_connect(
        "password",
        json!({ "ok": false, "code": "captcha" }),
        "Jira wants a CAPTCHA before password sign-in.",
    );
}

fn fails_with_password_off() {
    fails_to_connect(
        "password",
        json!({ "ok": false, "code": "password-off" }),
        "This site turned off password sign-in.",
    );
}

fn fails_with_invalid() {
    fails_to_connect(
        "pat",
        json!({ "ok": false, "code": "invalid" }),
        "Check the site address.",
    );
}

fn fails_with_unreachable_and_why() {
    fails_to_connect(
        "pat",
        json!({ "ok": false, "code": "unreachable", "site": DATA_CENTER, "detail": "timed out" }),
        "Couldn't reach jira.example.com: timed out.",
    );
}

fn fails_with_unreachable() {
    fails_to_connect(
        "pat",
        json!({ "ok": false, "code": "unreachable", "site": DATA_CENTER }),
        "Couldn't reach jira.example.com.",
    );
}

fn fails_with_rejected_token() {
    fails_to_connect(
        "pat",
        json!({ "ok": false, "code": "rejected" }),
        "Jira rejected this token.",
    );
}

fn fails_with_rejected_password() {
    fails_to_connect(
        "password",
        json!({ "ok": false, "code": "rejected" }),
        "Jira rejected this username and password.",
    );
}

fn reconnects_to_data_center() {
    let page = launch_project("jira-reopen-pat");
    put(
        &page,
        &json!({
            "__mockImportSourcesPreset": [{
                "id": "jira-dc-src",
                "source": "jira",
                "label": "ENG board",
                "repository": "https://jira.example.com::board::12",
                "url": DATA_CENTER_BOARD,
                "createdAt": SAVED_AT,
            }],
            "__mockImportCached": { "issues": [] },
            "__mockImportReconcile": { "issues": [] },
            "__mockJiraPreset": {
                "sites": { DATA_CENTER: { "method": "pat", "account": "dev" } },
            },
        }),
    );
    refuse_saved_token(&page, DATA_CENTER);
    open_board(&page);
    reconnect_button(&page).click();
    expect(&dialog(&page)).to_be_visible();
    expect(&connect(&page, "open-profile-btn")).to_contain_text(DATA_CENTER);
    expect(&connect(&page, "choice-pat")).to_have_count(0);
    expect(&connect(&page, "choice-password")).to_have_count(0);
}

fn connects_after_cancel() {
    let page = launch_project("jira-cancel-in-flight");
    // Each try to connect waits until the test lets it go on, and then it works.
    page.evaluate(
        "() => {
          window.__releaseConnects = [];
          window.__mockJiraConnectHook = () => (
            new Promise((resolve) => { window.__releaseConnects.push(resolve); })
          );
        }",
    );
    open_link_step(&page);
    paste(&page, CLOUD_BOARD);
    let fill_and_connect = || {
        connect(&page, "email-input").fill(EMAIL);
        connect_with(&page, "cloud-token");
    };
    let held = || -> u64 { page.read("() => window.__releaseConnects.length", ()) };
    fill_and_connect();
    poll(held).to_be(1);

    connect(&page, "cancel-btn").click();
    expect(&dialog(&page)).to_be_hidden();
    // After Cancel nothing waits for a sign-in, so the late one alone would do nothing anyway. A second try with the same link waits
    // again, and the first one must not be taken for it.
    page.get_by_test_id("import-source-connect-btn").click();
    expect(&dialog(&page)).to_be_visible();
    fill_and_connect();
    poll(held).to_be(2);

    page.evaluate("() => { window.__releaseConnects[0](); }");
    settle_frames(&page, 2);
    expect(&import_dialog(&page)).to_have_count(0);
    expect(&dialog(&page)).to_be_visible();
    assert_eq!(read(&page, "__lastImportSourcesAddInput"), Value::Null);
}
