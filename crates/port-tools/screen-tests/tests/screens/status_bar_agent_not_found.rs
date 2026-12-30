//! What the bar at the foot of the window says of the app's version, and of an agent whose program is not on the computer.
//!
//! The warning is about the agent of the open project. That another agent is missing is nothing to warn of.
use serde_json::{Value, json};

use crate::app::{WINDOW, open_app, open_app_after};
use crate::expect::{expect, poll};
use crate::locator::{Find, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the status bar shows the version once it arrives, and nothing in its place before",
        version_that_comes_late,
    ),
    (
        "StatusBar agent-not-found warning > does not warn when the project default agent is found, even though Claude itself is not",
        other_agent_missing,
    ),
    (
        "StatusBar agent-not-found warning > clears the warning when main says the agent list changed and the agent is now found",
        agent_installed_later,
    ),
]);

fn window() -> Open {
    Open {
        size: Some(WINDOW),
        ..Open::default()
    }
}

fn found(program: &str, version: &str) -> Value {
    json!({ "found": true, "path": program, "version": version })
}

fn missing() -> Value {
    json!({ "found": false, "path": null, "version": null })
}

/// The app with a project whose agent is Codex. The app asks for the agents as it starts, so the mock has them before that.
#[track_caller]
fn launch_with_codex_project(agents: &Value) -> Page {
    let page = open_app_after(
        &window(),
        &[&format!("window.__mockAgentListOverrides = {agents};")],
        &[include_str!("seeds/status_bar_agent_not_found.js")],
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page.get_by_test_id("task-count").wait_visible(15_000);
    page
}

fn version_that_comes_late() {
    // Holds the answer from the first question on.
    let hold = "(() => {
      const answer = window.electronAPI.app.getVersion;
      const gate = new Promise((resolve) => { window.__releaseVersion = resolve; });
      window.electronAPI.app.getVersion = async () => {
        window.__versionAsked = true;
        await gate;
        return answer();
      };
    })();";
    let page = open_app(&window(), &[hold]);

    let status_bar = page.get_by_test_id("app-status-bar");
    let version = page.get_by_test_id("status-bar-version-pill");
    expect(&status_bar).timeout(15_000).to_be_visible();
    poll(|| page.evaluate("() => window.__versionAsked === true")).to_be(true);
    expect(&version).to_have_count(0);
    expect(&status_bar)
        .not()
        .to_contain_text(pattern(r"undefined|null|v\d", ""));

    page.evaluate("() => { window.__releaseVersion(); }");
    expect(&version).to_have_text("v0.1.0");
}

fn other_agent_missing() {
    let page = launch_with_codex_project(&json!({
        "claude": missing(),
        "codex": found("/usr/bin/codex", "1.0.0"),
    }));
    // Without the list there is no warning either, so it has to be here first.
    let agents = || -> u64 {
        page.read(
            "() => window.__zustandStores?.config?.getState().agentList.length ?? 0",
            Value::Null,
        )
    };
    poll(agents)
        .timeout(10_000)
        .pauses(&[200, 200, 200, 500])
        .until(|count| *count > 0);
    expect(&page.get_by_test_id("agent-not-found")).to_be_hidden();
}

fn agent_installed_later() {
    let claude = found("/usr/bin/claude", "2.1.72");
    let page = launch_with_codex_project(&json!({ "claude": claude, "codex": missing() }));
    let warning = page.get_by_test_id("agent-not-found");
    expect(&warning).to_be_visible();
    expect(&warning).to_have_text("Codex CLI not found");

    // The mock looks at them each time the app asks for the list.
    page.evaluate_with(
        "(agents) => {
          window.__mockAgentListOverrides = agents;
          window.__mockAgentListChanged();
        }",
        json!({ "claude": claude, "codex": found("/usr/bin/codex", "1.0.0") }),
    );
    expect(&warning).to_be_hidden();
}
