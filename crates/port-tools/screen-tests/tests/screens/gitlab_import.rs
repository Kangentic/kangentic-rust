//! Import from GitLab: the ways in that the Connect dialog offers for a server, what it says when GitLab refuses or the saved sign-in
//! can only read, how a saved source is named, and the rows of its items.
use serde_json::{Value, json};

use super::import_sources::{SAVED_AT, import_dialog, launch_project, put, read, show_sources};
use crate::board::{UnrelatedSignIn, seed_unrelated_sign_in};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "GitLab in Add Source > a gitlab.com link in a build with no sign-in opens straight on the token steps, and connecting adds the source",
        connects_with_a_token,
    ),
    (
        "GitLab in Add Source > gitlab.com with the browser sign-in offers two choices; the waiting state goes Back to them",
        two_choices,
    ),
    (
        "GitLab in Add Source > a self-managed link opens on the token steps with the server filled in, even when sign-in exists on gitlab.com",
        own_server,
    ),
    (
        "GitLab in Add Source > a refused token shows GitLab's own text and keeps the dialog open",
        refused_token,
    ),
    (
        "GitLab in Add Source > a link whose server is not GitLab is refused in the popover, with no Connect dialog",
        another_host,
    ),
    (
        "Saved GitLab sources and the Import dialog > a group source on a self-managed server says so, and its rows use GitLab's group-relative ids in board order",
        source_of_a_group,
    ),
    (
        "Saved GitLab sources and the Import dialog > a gitlab.com project source has no \"on <host>\" part, and a source with no scope or host keeps its plain type label",
        names_of_sources,
    ),
    (
        "Saved GitLab sources and the Import dialog > an expired token offers Connect GitLab, which reopens on the server's token steps with GitLab's text",
        expired_token,
    ),
    (
        "GitLab sign-in that can create merge requests > the access tokens page opens with the api scope ticked",
        scope_of_the_token,
    ),
    (
        "GitLab sign-in that can create merge requests > Reconnect GitLab sits between Edit source and Remove, opens Connect on the server, and returns to the list",
        reconnects_from_the_menu,
    ),
    (
        "GitLab sign-in that can create merge requests > Reconnect GitLab on a read-only sign-in says why, and closing it returns to the list",
        reconnects_read_only,
    ),
    (
        "GitLab sign-in that can create merge requests > adding a source on a server whose sign-in is read-only offers Connect with the reason, and closing it still adds",
        adds_with_read_only,
    ),
    (
        "GitLab sign-in that can create merge requests > replacing the token inside the read-only notice closes Connect and carries the add on with the pasted link",
        replaces_read_only,
    ),
    (
        "GitLab sign-in that can create merge requests > on gitlab.com with browser sign-in, a read-only sign-in shows the notice above the choices",
        read_only_with_choices,
    ),
]);

const READ_ONLY: &str = "This sign-in can only read. Connect again to create merge requests.";
const SERVER: &str = "git.example.com";
const PROJECT_LINK: &str = "https://git.example.com/platform/api";

/// Sets what the mock's GitLab does.
#[track_caller]
fn set_gitlab(page: &Page, preset: &Value) {
    put(page, &json!({ "__mockGitLabPreset": preset }));
}

/// The step that asks for a link of GitLab. `preset` is what the mock's GitLab does, or null.
#[track_caller]
fn open_link_step(name: &str, preset: &Value) -> Page {
    let page = launch_project(name);
    set_gitlab(&page, preset);
    // Without any sign-in the dialog would open before this step.
    seed_unrelated_sign_in(
        &page,
        &UnrelatedSignIn {
            preset_name: "__mockGitLabPreset",
            hosts_key: "servers",
            host: "git.unrelated.example",
            sign_in: json!({ "account": "ops" }),
        },
    );
    show_sources(&page);
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("GitLab", "")))
        .click();
    expect(&page.get_by_test_id("import-source-url-input")).to_be_visible();
    page
}

#[track_caller]
fn paste(page: &Page, link: &str) {
    page.get_by_test_id("import-source-url-input").fill(link);
    page.get_by_test_id("import-source-connect-btn").click();
}

/// A part of the Connect dialog, such as `token-input`.
fn connect(page: &Page, part: &str) -> Locator {
    page.get_by_test_id(&format!("gitlab-connect-{part}"))
}

#[track_caller]
fn connect_with(page: &Page, token: &str) {
    connect(page, "token-input").fill(token);
    connect(page, "connect-btn").click();
}

fn connects_with_a_token() {
    let page = open_link_step("gitlab-com-token", &Value::Null);
    paste(&page, "https://gitlab.com/acme/web/-/issues");
    expect(&connect(&page, "dialog")).to_be_visible();
    expect(&connect(&page, "open-tokens-btn")).to_contain_text("gitlab.com");
    // The server is known, and there is only one way in, so nothing to go back to.
    expect(&connect(&page, "server-input")).to_have_count(0);
    expect(&connect(&page, "back-btn")).to_have_count(0);

    connect_with(&page, "glpat-good");
    expect(&connect(&page, "dialog")).to_be_hidden();
    expect(&import_dialog(&page)).to_be_visible();
    assert_eq!(
        read(&page, "__lastGitLabConnectInput"),
        json!({ "site": "gitlab.com", "token": "glpat-good" })
    );
}

fn two_choices() {
    let page = open_link_step("gitlab-com-choices", &json!({ "signInAvailable": true }));
    paste(&page, "https://gitlab.com/acme/web");
    connect(&page, "choice-sign-in").click();
    expect(&connect(&page, "waiting")).to_contain_text("Waiting for GitLab in your browser");
    connect(&page, "back-btn").click();
    expect(&connect(&page, "choice-token")).to_be_visible();

    connect(&page, "choice-token").click();
    expect(&connect(&page, "token-input")).to_be_visible();
    expect(&connect(&page, "back-btn")).to_be_visible();
}

fn own_server() {
    let page = open_link_step("gitlab-self-managed", &json!({ "signInAvailable": true }));
    paste(&page, PROJECT_LINK);
    expect(&connect(&page, "server-input")).to_have_value(SERVER);
    expect(&connect(&page, "choice-sign-in")).to_have_count(0);
    expect(&connect(&page, "open-tokens-btn")).to_contain_text(SERVER);
}

fn refused_token() {
    let page = open_link_step(
        "gitlab-rejected",
        &json!({ "rejectToken": "glpat-bad", "rejectMessage": "401 Unauthorized" }),
    );
    paste(&page, "https://gitlab.com/acme/web");
    connect_with(&page, "glpat-bad");
    expect(&connect(&page, "error")).to_have_text("401 Unauthorized");
    expect(&connect(&page, "dialog")).to_be_visible();
}

fn another_host() {
    let page = open_link_step("gitlab-not-gitlab", &json!({ "notGitLab": ["github.com"] }));
    paste(&page, "https://github.com/acme/web");
    expect(&page.get_by_test_id("import-source-error"))
        .to_have_text("github.com is not a GitLab instance.");
    expect(&connect(&page, "dialog")).to_have_count(0);
}

/// An item of a board of GitLab. `place` is where its state stands on the board.
fn item(id: u32, shown_id: &str, title: &str, state: &str, place: u32) -> Value {
    json!({
        "externalId": format!("gitlab.com:{id}"),
        "externalSource": "gitlab",
        "externalUrl": format!("https://gitlab.com/acme/web/-/work_items/{id}"),
        "title": title,
        "body": "",
        "labels": ["backend"],
        "assignee": "dana",
        "state": state,
        "stateOrder": place,
        "stateCategory": if state == "Closed" { "closed" } else { "open" },
        "workItemType": "Issue",
        "displayId": shown_id,
        "createdAt": SAVED_AT,
        "updatedAt": SAVED_AT,
        "alreadyImported": false,
        "attachmentCount": 0,
    })
}

fn source_of_a_group() {
    let page = launch_project("gitlab-group-source");
    let found = json!({ "issues": [
        item(3, "api#88", "Closed thing", "Closed", 2),
        item(1, "web#214", "Doing thing", "workflow::doing", 1),
        item(2, "web#231", "Open thing", "Open", 0),
    ] });
    put(
        &page,
        &json!({
            "__mockImportSourcesPreset": [{
                "id": "gitlab-src",
                "source": "gitlab",
                "label": "acme",
                "repository": "https://git.example.com|acme",
                "url": "https://git.example.com/groups/acme/-/issues",
                "createdAt": SAVED_AT,
                "scopeKind": "group",
                "host": SERVER,
            }],
            "__mockImportCached": found,
            "__mockImportReconcile": found,
            "__mockGitLabPreset": { "servers": { SERVER: { "account": "dana" } } },
        }),
    );
    show_sources(&page);
    expect(&saved_source(&page)).to_contain_text("GitLab Group on git.example.com");
    page.get_by_text_exactly("acme").click();
    expect(&import_dialog(&page)).to_be_visible();

    expect(&page.get_by_test_id("import-issue-gitlab.com:1")).to_contain_text("web#214");
    page.get_by_role(&Role::exactly("button", "All")).click();
    page.get_by_role(&Role::named("button", "Status")).click();
    expect(&page.locator(r#"[data-testid^="filter-option-status-"]"#)).to_have_texts(&[
        "Open",
        "workflow::doing",
        "Closed",
    ]);
}

fn names_of_sources() {
    let page = launch_project("gitlab-subtitles");
    put(
        &page,
        &json!({ "__mockImportSourcesPreset": [
            {
                "id": "gl-project",
                "source": "gitlab",
                "label": "acme/web",
                "repository": "https://gitlab.com|acme/web",
                "url": "https://gitlab.com/acme/web",
                "createdAt": SAVED_AT,
                "scopeKind": "project",
            },
            {
                "id": "gh-plain",
                "source": "github_issues",
                "label": "acme/site",
                "repository": "acme/site",
                "url": "https://github.com/acme/site",
                "createdAt": SAVED_AT,
            },
            {
                "id": "jira-plain",
                "source": "jira",
                "label": "PLAT",
                "repository": "PLAT",
                "url": "https://example.atlassian.net/jira/software/projects/PLAT",
                "createdAt": SAVED_AT,
            },
        ] }),
    );
    show_sources(&page);
    for (id, name) in [
        ("gl-project", "GitLab Project"),
        ("gh-plain", "GitHub Issues"),
        ("jira-plain", "Jira Issues"),
    ] {
        let row = page.get_by_test_id(&format!("import-source-{id}"));
        expect(&row.locator("span.text-fg-faint")).to_have_text(name);
    }
}

/// The row of the one saved source.
fn saved_source(page: &Page) -> Locator {
    page.get_by_test_id("import-source-gitlab-src")
}

/// The list of saved sources, with a project of a server of one's own in it. `sign_in` is the one that the server has.
#[track_caller]
fn open_saved_project(name: &str, sign_in: &Value, prepare: impl FnOnce(&Page)) -> Page {
    let page = launch_project(name);
    put(
        &page,
        &json!({
            "__mockImportSourcesPreset": [{
                "id": "gitlab-src",
                "source": "gitlab",
                "label": "platform/api",
                "repository": "https://git.example.com|platform/api",
                "url": PROJECT_LINK,
                "createdAt": SAVED_AT,
                "scopeKind": "project",
                "host": SERVER,
            }],
            "__mockGitLabPreset": { "servers": { SERVER: sign_in } },
        }),
    );
    prepare(&page);
    show_sources(&page);
    page
}

fn expired_token() {
    let expired = "Token is expired. You can either do re-authorization or token refresh.";
    let sign_in = json!({ "account": "dana" });
    let page = open_saved_project("gitlab-reconnect", &sign_in, |page| {
        page.evaluate_with(
            "(error) => {
              window.__mockImportCached = { issues: [] };
              window.__mockImportReconcile = { issues: [] };
              window.__mockImportCheckCli = (source) => (
                source === 'gitlab' ? { available: true, authenticated: false, error } : null
              );
            }",
            expired,
        );
    });
    page.get_by_text_exactly("platform/api").click();
    expect(&page.get_by_test_id("import-cli-error")).to_contain_text(expired);
    page.get_by_test_id("import-connect-provider-btn").click();

    expect(&connect(&page, "dialog")).to_be_visible();
    expect(&connect(&page, "server-input")).to_have_value(SERVER);
    expect(&connect(&page, "error")).to_have_text(expired);
}

/// A token without that permission could read and create nothing.
fn scope_of_the_token() {
    let page = open_link_step("gitlab-api-scope", &Value::Null);
    paste(&page, PROJECT_LINK);
    connect(&page, "open-tokens-btn").click();
    poll(|| page.evaluate("() => window.__openedExternalUrls ?? []")).to_be(json!([
        "https://git.example.com/-/user_settings/personal_access_tokens?name=Kangentic&scopes=api"
    ]));
}

/// Opens the menu of the saved source.
#[track_caller]
fn open_source_menu(page: &Page) {
    page.get_by_test_id("import-source-menu-btn-gitlab-src")
        .click();
}

#[track_caller]
fn reconnect(page: &Page) {
    page.get_by_test_id("reconnect-source-gitlab-src").click();
}

fn reconnects_from_the_menu() {
    let sign_in = json!({ "account": "dana" });
    let page = open_saved_project("gitlab-reconnect-menu", &sign_in, |_| {});
    open_source_menu(&page);
    let items = page.get_by_test_id("import-source-menu").locator("button");
    expect(&items).to_have_texts(&["Edit source", "Reconnect GitLab", "Remove"]);
    reconnect(&page);

    expect(&connect(&page, "dialog")).to_be_visible();
    expect(&connect(&page, "server-input")).to_have_value(SERVER);
    // This sign-in can write, so there is nothing to say about it.
    expect(&connect(&page, "notice")).to_have_count(0);
    connect_with(&page, "glpat-new");
    expect(&connect(&page, "dialog")).to_be_hidden();
    expect(&saved_source(&page)).to_be_visible();
    expect(&import_dialog(&page)).to_have_count(0);
}

fn read_only() -> Value {
    json!({ "account": "dana", "readOnly": true })
}

fn reconnects_read_only() {
    let page = open_saved_project("gitlab-reconnect-read-only", &read_only(), |_| {});
    open_source_menu(&page);
    reconnect(&page);
    expect(&connect(&page, "notice")).to_have_text(READ_ONLY);
    page.press("Escape");
    expect(&connect(&page, "dialog")).to_be_hidden();
    expect(&saved_source(&page)).to_be_visible();
}

/// Pastes the link of a project whose server has a sign-in that can only read.
#[track_caller]
fn paste_with_read_only(name: &str) -> Page {
    let page = open_link_step(name, &Value::Null);
    set_gitlab(&page, &json!({ "servers": { SERVER: read_only() } }));
    paste(&page, PROJECT_LINK);
    page
}

fn adds_with_read_only() {
    let page = paste_with_read_only("gitlab-add-read-only");
    expect(&connect(&page, "notice")).to_have_text(READ_ONLY);
    page.press("Escape");
    expect(&connect(&page, "dialog")).to_be_hidden();
    // To read is enough for an import.
    expect(&import_dialog(&page)).to_be_visible();
}

fn replaces_read_only() {
    let page = paste_with_read_only("gitlab-add-read-only-replace");
    expect(&connect(&page, "notice")).to_have_text(READ_ONLY);
    connect_with(&page, "glpat-writable");
    expect(&connect(&page, "dialog")).to_be_hidden();
    // The new sign-in can write, so no second notice comes.
    expect(&import_dialog(&page)).to_be_visible();
    expect(&connect(&page, "notice")).to_have_count(0);
    assert_eq!(
        read(&page, "__lastGitLabConnectInput"),
        json!({ "site": SERVER, "token": "glpat-writable" })
    );
}

fn read_only_with_choices() {
    let page = open_link_step("gitlab-com-read-only", &Value::Null);
    set_gitlab(
        &page,
        &json!({ "signInAvailable": true, "servers": { "gitlab.com": read_only() } }),
    );
    paste(&page, "https://gitlab.com/acme/web");
    expect(&connect(&page, "notice")).to_have_text(READ_ONLY);
    expect(&connect(&page, "choice-sign-in")).to_be_visible();
    expect(&connect(&page, "choice-token")).to_be_visible();
}
