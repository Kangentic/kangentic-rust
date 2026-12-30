//! The Agent tab of the settings says that the chosen agent is not signed in, and has the command to copy. Without it the user picks
//! an agent whose tasks cannot start, and learns it only from a task.
use serde_json::{Value, json};

use crate::app::{WINDOW, create_project, open_app_after, open_settings};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "AgentTab - Kimi auth warning > amber pill and inline hint appear when kimi is selected and authenticated is false",
        kimi_signed_out,
    ),
    (
        "AgentTab - Kimi auth warning > Copy button writes \"kimi login\" to clipboard and shows \"Copied!\" feedback",
        kimi_copies,
    ),
    (
        "AgentTab - Kimi auth warning > \"Copied!\" reverts to \"Copy\" after the 2-second timeout",
        copied_goes_back,
    ),
    (
        "AgentTab - Kimi auth warning > no amber treatment when authenticated is true",
        kimi_signed_in,
    ),
    (
        "AgentTab - Kimi auth warning > no amber treatment when authenticated is undefined (probeAuth not called)",
        kimi_unknown,
    ),
    (
        "AgentTab - OpenCode auth warning > amber pill and inline hint appear when opencode is selected and authenticated is false",
        opencode_signed_out,
    ),
    (
        "AgentTab - OpenCode auth warning > Copy button writes \"opencode auth login\" to clipboard and shows \"Copied!\" feedback",
        opencode_copies,
    ),
    (
        "AgentTab - OpenCode auth warning > no amber treatment when authenticated is true (provider configured)",
        opencode_signed_in,
    ),
]);

struct Agent {
    name: &'static str,
    version: &'static str,
    /// What signs the user in.
    command: &'static str,
}

const KIMI: Agent = Agent {
    name: "kimi",
    version: "1.37.0",
    command: "kimi login",
};
const OPENCODE: Agent = Agent {
    name: "opencode",
    version: "1.14.25",
    command: "opencode auth login",
};

/// The Agent tab of a project that has this agent. `None` is an agent whose sign-in nobody looks at.
#[track_caller]
fn open_tab(agent: &Agent, is_signed_in: Option<bool>) -> Page {
    let name = agent.name;
    let mut entry = json!({
        "found": true, "path": format!("/usr/bin/{name}"), "version": agent.version,
    });
    if let Some(is_signed_in) = is_signed_in {
        entry["authenticated"] = Value::Bool(is_signed_in);
    }
    let agents = json!({ name: entry });
    let how = Open {
        size: Some(WINDOW),
        permissions: &["clipboard-read", "clipboard-write"],
        ..Open::default()
    };
    let script = format!("window.__mockAgentListOverrides = {agents};");
    let page = open_app_after(&how, &[&script], &[]);
    page.wait_for_selector("text=Kangentic", 15_000);

    create_project(&page, &format!("{name}-auth-test"));
    // The core tells nobody of this change, so the page has to read the project again.
    page.evaluate_with(
        "async (agent) => {
          const [project] = await window.electronAPI.projects.list();
          await window.electronAPI.projects.setDefaultAgent(project.id, agent);
          await window.__zustandStores.project.getState().loadCurrent();
        }",
        name,
    );
    open_settings(&page);
    page.get_by_role(&Role::exactly("button", "Agent")).click();
    page
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

fn not_signed_in(page: &Page) -> Locator {
    page.locator("text=Not signed in")
}

fn copy_button(page: &Page, agent: &Agent) -> Locator {
    page.get_by_test_id(&format!("agent-tab-copy-login-{}", agent.name))
}

#[track_caller]
fn warns(agent: &Agent) {
    let page = open_tab(agent, Some(false));
    expect(&not_signed_in(&page)).to_be_visible();
    expect(&page.locator(&format!("text={}", agent.command))).to_be_visible();
    let copy = copy_button(&page, agent);
    expect(&copy).to_be_visible();
    expect(&copy).to_contain_text("Copy");
    close_settings(&page);
}

#[track_caller]
fn copies(agent: &Agent) {
    let page = open_tab(agent, Some(false));
    let copy = copy_button(&page, agent);
    expect(&copy).to_be_visible();
    // Another case can have left the same command in the clipboard.
    page.evaluate("() => navigator.clipboard.writeText('nothing copied yet')");
    copy.click();
    expect(&copy).to_contain_text("Copied!");
    let copied = page.evaluate("() => navigator.clipboard.readText()");
    assert_eq!(copied, agent.command);
    close_settings(&page);
}

#[track_caller]
fn does_not_warn(agent: &Agent, is_signed_in: Option<bool>) {
    let page = open_tab(agent, is_signed_in);
    // Before the tab is drawn there is no warning either.
    page.get_by_test_id(&format!("agent-cli-path-{}", agent.name))
        .wait_visible(5_000);
    expect(&not_signed_in(&page)).not().to_be_visible();
    expect(&copy_button(&page, agent)).not().to_be_visible();
    close_settings(&page);
}

fn kimi_signed_out() {
    warns(&KIMI);
}

fn kimi_copies() {
    copies(&KIMI);
}

/// Both agents share the button, so one of them is enough here.
fn copied_goes_back() {
    let page = open_tab(&KIMI, Some(false));
    let copy = copy_button(&page, &KIMI);
    copy.click();
    expect(&copy).to_contain_text("Copied!");
    // The app takes 2 seconds for it.
    poll(|| copy.text_content().trim().to_owned())
        .timeout(4_000)
        .pauses(&[300])
        .to_be("Copy");
    close_settings(&page);
}

fn kimi_signed_in() {
    does_not_warn(&KIMI, Some(true));
}

fn kimi_unknown() {
    does_not_warn(&KIMI, None);
}

fn opencode_signed_out() {
    warns(&OPENCODE);
}

fn opencode_copies() {
    copies(&OPENCODE);
}

fn opencode_signed_in() {
    does_not_warn(&OPENCODE, Some(true));
}
