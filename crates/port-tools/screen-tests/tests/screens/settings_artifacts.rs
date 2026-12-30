//! The card of the Design agent in the settings: its rows for Agent, Model, Effort and Permission.
//!
//! Without it a Design agent could start with a permission mode that its CLI does not know, which fails its start, or a row could
//! stay for an agent that nobody chose.
use crate::app::open_app;
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::{must, set_timeout};

pub const FILE: File = File::free(&[
    (
        "the Design agent card: Permission follows the chosen agent, resets when the agent changes, and goes with a cleared agent",
        rows_follow_the_agent,
    ),
    (
        "the Design agent card: a stored agent never reads as the task's agent while agents are detected",
        while_agents_are_looked_for,
    ),
]);

const SEED: &str = include_str!("seeds/settings_artifacts.js");

/// Holds the list of installed agents back until the test calls `__finishAgentDetection`.
const HOLD_THE_AGENTS: &str = "
  const listAgents = window.electronAPI.agents.list;
  const detected = new Promise((resolve) => { window.__finishAgentDetection = resolve; });
  window.electronAPI.agents.list = async (...given) => { await detected; return listAgents(...given); };
";

/// Opens the Artifacts tab of the settings, where `seen` is.
#[track_caller]
fn open_tab(scripts: &[&str], seen: &str) -> Page {
    set_timeout(45_000);
    let how = Open {
        size: Some((1700, 950)),
        ..Open::default()
    };
    let page = open_app(&how, scripts);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    until_it_passes(12_000, || {
        if !page.get_by_test_id("settings-panel").is_visible() {
            page.get_by_test_id("settings-button").click();
        }
        let tab = page.get_by_test_id("settings-tab-artifacts");
        must("the tab", tab.try_click(2_000));
        expect(&page.get_by_test_id(seen))
            .timeout(2_000)
            .to_be_visible();
    });
    page
}

fn field(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("design-agent-setting-{name}"))
}

#[track_caller]
fn pick(page: &Page, name: &str, option: &str) {
    field(page, name).click();
    field(page, &format!("{name}-option-{option}")).click();
}

/// What the config has for the Design agent.
#[track_caller]
fn stored(page: &Page, name: &str) -> Option<String> {
    page.read(
        "async (name) => (await window.electronAPI.config.getGlobal()).artifacts?.designAgent?.[name] ?? null",
        name,
    )
}

fn rows_follow_the_agent() {
    let page = open_tab(&[SEED], "settings-card-design-agent");
    let [agent, model, effort, permission] =
        ["agent", "model", "effort", "permission"].map(|name| field(&page, name));
    let clear = page
        .get_by_test_id("settings-card-design-agent")
        .get_by_role(&Role::named("button", "Clear"));

    // A chosen agent has its model, and the permission that is stored.
    expect(&agent).to_have_value("Claude Code");
    expect(&model).to_be_visible();
    expect(&permission).to_have_value("Plan (Read-Only)");
    assert_eq!(stored(&page, "permissionMode").as_deref(), Some("plan"));

    // Without a choice the effort is the agent's own for designs, and it is not stored.
    expect(&effort).to_have_value("");
    expect(&effort).to_have_attribute("placeholder", "high");
    assert_eq!(stored(&page, "effort"), None);
    pick(&page, "effort", "low");
    expect(&effort).to_have_value("low");
    poll(|| stored(&page, "effort")).to_be(Some("low".to_owned()));
    clear.nth(1).click();
    expect(&effort).to_have_value("");
    expect(&effort).to_have_attribute("placeholder", "high");
    poll(|| stored(&page, "effort")).to_be(None);
    // The list stays open after that, over the next row.
    page.press("Escape");
    expect(&field(&page, "effort-menu")).to_be_hidden();

    pick(&page, "permission", "acceptEdits");
    expect(&permission).to_have_value("Accept Edits");
    poll(|| stored(&page, "permissionMode")).to_be(Some("acceptEdits".to_owned()));

    // Another agent does not know that mode, so it goes, and the new agent's own list has the default.
    pick(&page, "agent", "codex");
    expect(&agent).to_have_value("Codex CLI");
    poll(|| stored(&page, "permissionMode")).to_be(None);
    expect(&permission).to_have_value("Full Access");
    expect(&model).to_have_attribute("placeholder", "Agent default");

    // Without an agent the one of the task draws, and there is nothing to choose for it.
    clear.first().click();
    expect(&agent).to_have_value("");
    expect(&permission).to_have_count(0);
    expect(&model).to_have_count(0);
}

/// To look for the installed agents takes seconds after a start. "Task's agent" stands for no choice, so for one that is stored it
/// would name the wrong agent.
fn while_agents_are_looked_for() {
    let page = open_tab(&[SEED, HOLD_THE_AGENTS], "design-agent-setting-agent");
    let agent = field(&page, "agent");
    expect(&agent).to_have_attribute("placeholder", "Checking...");
    page.evaluate("() => window.__finishAgentDetection()");
    expect(&agent).to_have_value("Claude Code");
    expect(&agent).to_have_attribute("placeholder", "Task's agent");
}
