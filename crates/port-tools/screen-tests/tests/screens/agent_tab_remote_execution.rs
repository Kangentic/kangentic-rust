//! Without these a user cannot set up an agent that runs on a server: the fields do not come with Remote, they show for an agent that
//! cannot do it, or Test connection does not say whether and why it failed.
use crate::app::{create_project, launch_page, open_settings};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "AgentTab - Remote Execution fields > shows an Execution mode picker for OpenCode, defaulted to Local, with no separate tab",
        begins_local,
    ),
    (
        "AgentTab - Remote Execution fields > switching to Remote reveals server URL, auth, and working directory fields",
        remote_fields,
    ),
    (
        "AgentTab - Remote Execution fields > typing a server URL and clicking Test connection shows a reachable result",
        reachable,
    ),
    (
        "AgentTab - Remote Execution fields > Test connection surfaces an unreachable reason when the probe fails",
        unreachable,
    ),
    (
        "AgentTab - Remote Execution fields > reachable and unreachable verdicts use the active/attention tokens, not hardcoded green/amber",
        verdict_colors,
    ),
    (
        "AgentTab - Remote Execution fields > a credentials failure surfaces a specific reason on hover, distinct from a generic unreachable",
        wrong_password,
    ),
    (
        "AgentTab - Remote Execution fields > required field is unmarked; optional fields carry an \"Optional\" pill",
        optional_fields,
    ),
    (
        "AgentTab - Remote Execution fields > reverting to Local hides the remote fields again",
        back_to_local,
    ),
    (
        "AgentTab - Remote Execution fields > remote mode shows the adapter-declared caveat text; local mode shows none",
        caveat,
    ),
    (
        "AgentTab - Remote Execution fields > a non-capable agent (Claude) shows no execution rows at all",
        claude_has_none,
    ),
]);

/// What the mock says about OpenCode on a server. The text of the real agent is longer.
const CAVEAT: &str =
    "The server is the authority for providers, models, and MCP tools in remote mode.";

/// A project with this agent, and its Agent settings on a page that is open.
#[track_caller]
fn open_agent_tab(page: &Page, agent: &str) {
    create_project(page, &format!("{agent}-execution-test"));
    // The tab shows only the agent that the project store has. So this fails here when the store did not follow, and not later at a
    // field that never comes.
    page.evaluate_with(
        "async (agent) => {
          const projects = await window.electronAPI.projects.list();
          if (projects.length === 0) throw new Error(`there is no project to give ${agent}`);
          await window.electronAPI.projects.setDefaultAgent(projects[0].id, agent);
          const store = window.__zustandStores?.project;
          if (!store) throw new Error('the page has no project store');
          await store.getState().loadCurrent();
          const seen = store.getState().currentProject?.default_agent;
          if (seen !== agent) throw new Error(`the project has the agent ${seen} and not ${agent}`);
        }",
        agent,
    );
    open_settings(page);
    page.get_by_role(&Role::exactly("button", "Agent")).click();
}

#[track_caller]
fn open_opencode() -> Page {
    let page = launch_page();
    open_agent_tab(&page, "opencode");
    page
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

/// Chooses `local` or `remote` for OpenCode.
#[track_caller]
fn select_mode(page: &Page, mode: &str) {
    expect(&page.get_by_test_id("execution-mode-opencode")).to_be_visible();
    let option = page.get_by_test_id(&format!("execution-mode-opencode-{mode}"));
    option.click();
    expect(&option).to_have_attribute("aria-checked", "true");
}

fn server_url(page: &Page) -> Locator {
    page.get_by_test_id("execution-server-url-opencode")
}

fn test_connection(page: &Page) -> Locator {
    page.get_by_test_id("execution-test-connection-opencode")
}

fn server_url_row(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-agent.executionServerUrl")
}

/// Types an address and asks whether the server is there.
#[track_caller]
fn try_server(page: &Page) {
    select_mode(page, "remote");
    server_url(page).fill("http://10.0.0.5:4096");
    test_connection(page).click();
}

/// Lets each test of a connection fail for this reason. Without it the mock says that the server is there.
#[track_caller]
fn fail_connection(page: &Page, reason: &str) {
    page.evaluate_with(
        "(reason) => {
          window.__mockProbeExecutionServer = () => Promise.resolve({ reachable: false, reason });
        }",
        reason,
    );
}

fn begins_local() {
    let page = open_opencode();
    expect(&page.get_by_role(&Role::exactly("button", "Execution"))).to_have_count(0);
    expect(&page.get_by_test_id("execution-mode-opencode")).to_be_visible();
    expect(&page.get_by_test_id("execution-mode-opencode-local"))
        .to_have_attribute("aria-checked", "true");
    expect(&server_url(&page)).to_have_count(0);
    close_settings(&page);
}

fn remote_fields() {
    let page = open_opencode();
    select_mode(&page, "remote");
    expect(&server_url(&page)).to_be_visible();
    expect(&page.get_by_test_id("execution-server-username-opencode")).to_be_visible();
    expect(&page.get_by_test_id("execution-server-password-opencode")).to_be_visible();
    expect(&page.get_by_test_id("execution-working-directory-opencode")).to_be_visible();
    expect(&server_url(&page)).to_have_attribute("placeholder", "http://10.0.0.5:4096");
    // The same icon as on the button that tests the relay of the phone.
    expect(&test_connection(&page).locator(".lucide-signal")).to_be_visible();
    close_settings(&page);
}

fn reachable() {
    let page = open_opencode();
    try_server(&page);
    expect(&page.locator("text=v1.14.25")).to_be_visible();
    close_settings(&page);
}

fn unreachable() {
    let page = launch_page();
    fail_connection(&page, "ECONNREFUSED");
    open_agent_tab(&page, "opencode");
    try_server(&page);
    expect(&page.locator("text=Unreachable")).to_be_visible();
    close_settings(&page);
}

/// The words alone would look right in any color, so this looks at the class.
fn verdict_colors() {
    let page = open_opencode();
    try_server(&page);
    let good = server_url_row(&page).locator("span.text-active");
    expect(&good).to_be_visible();
    expect(&good).to_have_text("v1.14.25");
    expect(&good)
        .not()
        .to_have_class(pattern("text-green-400", ""));

    fail_connection(&page, "ECONNREFUSED");
    test_connection(&page).click();
    let bad = server_url_row(&page).locator("span.text-attention");
    expect(&bad).to_be_visible();
    expect(&bad).to_have_text("Unreachable");
    expect(&bad)
        .not()
        .to_have_class(pattern("text-amber-400", ""));
    close_settings(&page);
}

fn wrong_password() {
    let reason = "Authentication failed - check the username and password";
    let page = launch_page();
    fail_connection(&page, reason);
    open_agent_tab(&page, "opencode");
    try_server(&page);
    let verdict = page.locator("text=Unreachable");
    expect(&verdict).to_be_visible();
    expect(&verdict).to_have_accessible_description(reason);
    close_settings(&page);
}

fn optional_fields() {
    let page = open_opencode();
    select_mode(&page, "remote");
    let url = server_url_row(&page);
    expect(&url.get_by_text("Server URL")).to_be_visible();
    expect(&url.get_by_text("Optional")).to_have_count(0);

    let sign_in = page.get_by_test_id("setting-row-agent.executionServerAuth");
    expect(&sign_in.get_by_text("Authentication")).to_be_visible();
    expect(&sign_in.get_by_text("Optional")).to_be_visible();

    let folder = page.get_by_test_id("setting-row-agent.executionWorkingDirectory");
    expect(&folder.get_by_text("Server Working Directory")).to_be_visible();
    expect(&folder.get_by_text("Optional")).to_be_visible();
    close_settings(&page);
}

fn back_to_local() {
    let page = open_opencode();
    select_mode(&page, "remote");
    expect(&server_url(&page)).to_be_visible();
    select_mode(&page, "local");
    expect(&server_url(&page)).to_have_count(0);
    close_settings(&page);
}

fn caveat() {
    let page = open_opencode();
    expect(&page.get_by_text(CAVEAT)).to_have_count(0);
    select_mode(&page, "remote");
    expect(&page.get_by_text(CAVEAT)).to_be_visible();
    close_settings(&page);
}

fn claude_has_none() {
    let page = launch_page();
    open_agent_tab(&page, "claude");
    expect(&page.get_by_test_id("execution-mode-claude")).to_have_count(0);
    expect(&page.get_by_test_id("execution-mode-opencode")).to_have_count(0);
    expect(&page.locator("text=No remote execution support")).to_have_count(0);
    close_settings(&page);
}
