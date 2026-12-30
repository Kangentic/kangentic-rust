//! Signing in to Bitbucket from Import: the steps for the Cloud and for a server of one's own, a refusal in Bitbucket's own words, and
//! the card that waited for the sign-in. Without this the user gets the steps of the other kind, or a card never reads its pull request.
use serde_json::json;

use crate::app::{create_project, launch_page};
use crate::board::{UnrelatedSignIn, seed_unrelated_sign_in};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Connect Bitbucket > Cloud shows the API token steps, a Data Center server switches to access tokens, a refusal shows as sent, and a saved token re-reads a waiting PR",
    connects,
)]);

/// The parts share one page, and each goes on where the one before it ended.
fn connects() {
    let page = launch_page();
    create_project(&page, "bitbucket-connect");
    let waiting = add_waiting_card(&page);
    open_connect_with_a_cloud_link(&page);
    expect_cloud_steps(&page);
    switch_to_a_server(&page);
    send_a_refused_token(&page);
    send_a_good_token(&page, &waiting);
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("bitbucket-connect-dialog")
}

fn email(page: &Page) -> Locator {
    page.get_by_test_id("bitbucket-connect-email-input")
}

fn token(page: &Page) -> Locator {
    page.get_by_test_id("bitbucket-connect-token-input")
}

fn open_tokens(page: &Page) -> Locator {
    page.get_by_test_id("bitbucket-connect-open-tokens-btn")
}

fn connect(page: &Page) -> Locator {
    page.get_by_test_id("bitbucket-connect-connect-btn")
}

/// The steps change once the field has lost the focus.
#[track_caller]
fn enter_server(page: &Page, host: &str) {
    let server = page.get_by_test_id("bitbucket-connect-server-input");
    server.fill(host);
    server.blur();
}

/// Makes a card with a pull request on a host that nobody signed in to, and gives back its id.
#[track_caller]
fn add_waiting_card(page: &Page) -> String {
    let task: String = page.read(
        "async (url) => {
          window.__mockPrSignInsMissing = { [url]: 'Bitbucket' };
          const { swimlanes, tasks } = window.electronAPI;
          const lanes = await swimlanes.list();
          const task = await tasks.create({
            title: 'Waiting on a sign-in', description: '', swimlane_id: lanes[0].id,
          });
          await tasks.update({ id: task.id, pr_url: url, pr_number: 7 });
          await window.__zustandStores.board.getState().loadBoard();
          return task.id;
        }",
        "https://bitbucket.org/acme/web/pull-requests/7",
    );
    let link = page
        .locator(&format!(r#"[data-task-id="{task}"]"#))
        .get_by_test_id("task-card-pr-link");
    expect(&link)
        .to_have_accessible_description(pattern("Connect Bitbucket in Backlog > Import Tasks", ""));
    task
}

#[track_caller]
fn open_connect_with_a_cloud_link(page: &Page) {
    // Without any sign-in Import opens Connect at once, and nobody gets to paste a link.
    seed_unrelated_sign_in(
        page,
        &UnrelatedSignIn {
            preset_name: "__mockBitbucketPreset",
            hosts_key: "servers",
            host: "bitbucket.unrelated.example",
            sign_in: json!({ "account": "ops" }),
        },
    );
    page.evaluate(
        "() => {
          window.__mockBitbucketPreset = {
            ...window.__mockBitbucketPreset,
            rejectToken: 'bad-token',
            rejectMessage: 'Token is invalid or expired',
          };
        }",
    );
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("import-sources-btn").first().click();
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("Bitbucket", "")))
        .click();
    page.get_by_test_id("import-source-url-input")
        .fill("https://bitbucket.org/acme/web");
    page.get_by_test_id("import-source-connect-btn").click();
    expect(&dialog(page)).to_be_visible();
}

#[track_caller]
fn expect_cloud_steps(page: &Page) {
    expect(&page.get_by_test_id("bitbucket-connect-server-input")).to_have_value("bitbucket.org");
    expect(&email(page)).to_be_visible();
    expect(&token(page)).to_be_visible();
    expect(&open_tokens(page)).to_be_visible();
    expect(&page.get_by_text("Create an API token with scopes")).to_be_visible();
}

#[track_caller]
fn switch_to_a_server(page: &Page) {
    enter_server(page, "bitbucket.example.com");
    expect(&page.get_by_text("Create an HTTP access token")).to_be_visible();
    expect(&email(page)).to_have_count(0);
    expect(&open_tokens(page)).to_contain_text("bitbucket.example.com");
}

#[track_caller]
fn send_a_refused_token(page: &Page) {
    token(page).fill("bad-token");
    connect(page).click();
    expect(&page.get_by_test_id("bitbucket-connect-error"))
        .to_have_text("Token is invalid or expired");
    expect(&dialog(page)).to_be_visible();
}

#[track_caller]
fn send_a_good_token(page: &Page, waiting: &str) {
    enter_server(page, "bitbucket.org");
    email(page).fill("dev@example.com");
    token(page).fill("good-token");
    // From here on the core has the sign-in, so it names no host without one.
    page.evaluate(
        "() => {
          window.__mockPrSignInsMissing = {};
          window.__mockResolvePrCalls = [];
        }",
    );
    connect(page).click();
    expect(&dialog(page)).to_have_count(0);
    // The waiting card is asked for again, once, and no other.
    let asked =
        || page.evaluate("() => (window.__mockResolvePrCalls ?? []).map((call) => call.taskId)");
    poll(asked).to_be(json!([waiting]));
}
