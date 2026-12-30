//! The row in the settings that says whether an agent can reach the app's MCP server, and the notice when one could not.
//!
//! The row checks each time it comes into view. Only the button may start a WSL system that is stopped, so what the page asks says
//! which of the two it was.
use serde_json::{Value, json};

use crate::app::{open_app, settle_frames};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "reads Connected on arrival, from a check that does not start a stopped distro",
        connected_on_arrival,
    ),
    (
        "shows Failed with the error the check hit, as selectable text",
        failed_with_its_error,
    ),
    (
        "Test connection asks explicitly, and only the button changes while it runs",
        test_connection,
    ),
    (
        "a search that filters the row out starts no check, and refining it to show the row runs one",
        search_without_the_row,
    ),
    (
        "clearing a search that filtered the row out shows it and runs the arrival check",
        search_cleared,
    ),
    (
        "a failed check at a session start raises one persistent toast whose Open settings lands on the row",
        notice_of_a_failed_check,
    ),
]);

#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let page = open_app(&how, &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

#[track_caller]
fn open_settings(page: &Page) {
    page.get_by_test_id("settings-button").click();
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
}

#[track_caller]
fn open_mcp_server_tab(page: &Page) {
    open_settings(page);
    page.get_by_test_id("settings-tab-mcpServer").click();
}

fn row(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-mcpServer.connection")
}

fn status(page: &Page) -> Locator {
    page.get_by_test_id("mcp-connection-status")
}

/// The checks so far, the oldest first.
#[track_caller]
fn checks(page: &Page) -> Vec<Value> {
    page.read("() => window.__mockMcpConnectionCalls", Value::Null)
}

fn passive() -> Value {
    json!({ "explicit": false })
}

/// Searches for words of the MCP server's switch alone, so its card shows and the row in it does not.
#[track_caller]
fn search_beside_the_row(page: &Page) {
    // All at once. A part of the words could match the row and start a check.
    page.get_by_test_id("settings-search").fill("create task");
}

/// The card is there with what is in it, or the row would be missing for another reason.
#[track_caller]
fn expect_card_without_row(page: &Page) {
    expect(&page.get_by_test_id("settings-card-mcpServer.enabled")).to_be_visible();
    expect(&page.get_by_test_id("mcp-tool-group-tasks")).to_be_visible();
    expect(&row(page)).to_have_count(0);
    // A check that the row was about to start is asked for by then.
    settle_frames(page, 2);
}

fn connected_on_arrival() {
    let page = launch();
    open_mcp_server_tab(&page);
    expect(&row(&page)).to_contain_text("MCP connection");
    expect(&status(&page)).to_have_text("Connected");
    expect(&page.get_by_test_id("mcp-connection-error")).to_have_count(0);
    let checks = checks(&page);
    assert!(!checks.is_empty());
    assert!(checks.iter().all(|check| *check == passive()), "{checks:?}");
}

fn failed_with_its_error() {
    let page = launch();
    let reason = "From Ubuntu: fetch failed: connect ECONNREFUSED 127.0.0.1:4100";
    page.evaluate_with(
        "(error) => { window.__mockMcpConnection = { connected: false, error }; }",
        reason,
    );
    open_mcp_server_tab(&page);
    expect(&status(&page)).to_have_text("Failed");
    let error = page.get_by_test_id("mcp-connection-error");
    expect(&error).to_have_text(reason);
    assert_ne!(
        error.evaluate("(element) => getComputedStyle(element).userSelect"),
        "none"
    );
}

fn test_connection() {
    let page = launch();
    open_mcp_server_tab(&page);
    expect(&status(&page)).to_have_text("Connected");

    page.evaluate(
        "() => {
          window.__mockMcpConnection = () => new Promise((resolve) => {
            const refused = { connected: false, error: 'HTTP 401 from http://127.0.0.1:4100/mcp/project-1' };
            window.__releaseMcpCheck = () => resolve(refused);
          });
        }",
    );
    let button = page.get_by_test_id("mcp-connection-test");
    button.click();
    expect(&button).to_be_disabled();
    expect(&status(&page)).to_have_text("Connected");
    page.evaluate("() => { window.__releaseMcpCheck?.(); }");
    expect(&status(&page)).to_have_text("Failed");
    expect(&button).to_be_enabled();
    let mut checks = checks(&page);
    assert_eq!(checks.pop(), Some(json!({ "explicit": true })));
    assert!(checks.iter().all(|check| *check == passive()), "{checks:?}");
}

fn search_without_the_row() {
    let page = launch();
    open_settings(&page);
    // The settings opened on another tab, so nothing was checked yet.
    expect(&row(&page)).to_have_count(0);
    assert!(checks(&page).is_empty());

    search_beside_the_row(&page);
    expect_card_without_row(&page);
    assert!(checks(&page).is_empty());

    page.get_by_test_id("settings-search")
        .fill("mcp connection");
    expect(&row(&page)).to_be_visible();
    expect(&status(&page)).to_have_text("Connected");
    assert_eq!(checks(&page), [passive()]);

    // To hide it again starts nothing.
    search_beside_the_row(&page);
    expect(&row(&page)).to_have_count(0);
    settle_frames(&page, 2);
    assert_eq!(checks(&page), [passive()]);
}

fn search_cleared() {
    let page = launch();
    open_settings(&page);
    search_beside_the_row(&page);
    expect_card_without_row(&page);
    assert!(checks(&page).is_empty());

    // No other tab matched, so without the search this one stays.
    page.get_by_test_id("settings-search").fill("");
    expect(&row(&page)).to_be_visible();
    expect(&status(&page)).to_have_text("Connected");
    let checks = checks(&page);
    assert!(!checks.is_empty());
    assert!(checks.iter().all(|check| *check == passive()), "{checks:?}");
}

fn notice_of_a_failed_check() {
    let page = launch();
    let reason = "From Ubuntu: wsl.exe gave no answer in 30 s.";
    page.evaluate_with(
        "(error) => { window.__mockFireMcpConnectionFailed(error); }",
        reason,
    );
    let toast = page.get_by_test_id("toast");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't reach the MCP server");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(reason);
    // It goes only when somebody closes it, and so it has no line that runs out.
    expect(&toast.get_by_test_id("toast-countdown"))
        .that_stays()
        .to_have_count(0);

    toast.get_by_test_id("toast-action").click();
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
    expect(&row(&page)).to_be_visible();
}
