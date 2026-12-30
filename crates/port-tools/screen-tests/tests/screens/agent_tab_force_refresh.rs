//! When the Agent tab looks for the agents anew. Without the button's own look a user who has just installed an agent keeps reading
//! that it is missing, and a path typed for one project must not change all others.
use serde_json::Value;

use crate::app::{create_project, launch_page, open_settings};
use crate::expect::poll;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "AgentTab - re-detect button wires forceRefresh=true > re-detect button calls agents.list(forceRefresh=true)",
        button_looks_anew,
    ),
    (
        "AgentTab - re-detect button wires forceRefresh=true > normal Settings open does NOT call agents.list with forceRefresh=true",
        opening_does_not,
    ),
    (
        "AgentTab - re-detect button wires forceRefresh=true > the CLI path field saves to this project, never to the global config, and refreshes the list",
        path_of_a_project,
    ),
]);

/// A page with a project, which has the agents that it asks for as it starts.
#[track_caller]
fn open(project: &str) -> Page {
    let page = launch_page();
    create_project(&page, project);
    poll(|| -> usize {
        page.read(
            "() => window.__zustandStores?.config?.getState().agentList.length ?? 0",
            (),
        )
    })
    .timeout(10_000)
    .pauses(&[200, 200, 200, 500])
    .until(|count| *count > 0);
    page
}

/// Notes from now on each question for the agents.
#[track_caller]
fn note_questions(page: &Page) {
    page.evaluate(
        "() => {
          const { agents } = window.electronAPI;
          const original = agents.list.bind(agents);
          window.__looksAnew = [];
          agents.list = async (...asked) => {
            window.__looksAnew.push(asked[0] === true);
            return original(...asked);
          };
        }",
    );
}

/// For each question since then, whether it asked to look anew.
#[track_caller]
fn questions(page: &Page) -> Vec<bool> {
    page.read("() => window.__looksAnew", ())
}

#[track_caller]
fn open_agent_tab(page: &Page) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", "Agent")).click();
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

fn button_looks_anew() {
    let page = open("agent-tab-force-refresh-true");
    note_questions(&page);
    open_agent_tab(&page);
    // Every agent has a button of this name.
    let button = page
        .get_by_role(&Role::exactly("button", "Re-detect agent"))
        .first();
    button.wait_visible(3_000);
    button.click();
    poll(|| questions(&page).contains(&true))
        .timeout(3_000)
        .pauses(&[300])
        .to_be(true);
    close_settings(&page);
}

fn opening_does_not() {
    let page = open("agent-tab-normal-open-no-force");
    // The settings ask only when the page has no list.
    page.evaluate("() => { window.__zustandStores.config.setState({ agentList: [] }); }");
    note_questions(&page);
    open_settings(&page);
    poll(|| questions(&page).len())
        .timeout(5_000)
        .pauses(&[200, 200, 500])
        .until(|count| *count >= 1);
    let asked = questions(&page);
    assert!(
        !asked.contains(&true),
        "opening the settings looked anew: {asked:?}"
    );
    close_settings(&page);
}

fn path_of_a_project() {
    let project = "agent-tab-cli-path-project";
    let page = open(project);
    note_questions(&page);
    open_agent_tab(&page);
    let field = page.get_by_test_id("agent-cli-path-claude");
    field.wait_visible(3_000);
    field.fill("/opt/project/claude");

    let of_the_project = || {
        page.evaluate_with(
            "async (path) => {
              const overrides = await window.electronAPI.config.getProjectOverridesByPath(path);
              return overrides?.agent?.cliPaths?.claude ?? null;
            }",
            format!("/mock/projects/{project}"),
        )
    };
    poll(of_the_project)
        .timeout(3_000)
        .pauses(&[100, 200, 300])
        .to_be("/opt/project/claude");
    let of_all = page.evaluate(
        "async () => (await window.electronAPI.config.getGlobal()).agent.cliPaths.claude ?? null",
    );
    assert_eq!(of_all, Value::Null, "the path went to all projects");

    poll(|| questions(&page).len())
        .timeout(3_000)
        .pauses(&[200, 200, 300, 300])
        .until(|count| *count >= 1);
    close_settings(&page);
}
