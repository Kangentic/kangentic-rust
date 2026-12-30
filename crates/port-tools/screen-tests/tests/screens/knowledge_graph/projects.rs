//! The picker of projects: which ones the map shows, and which ones a question is about.
use serde_json::{Value, json};

use super::common::{Graph, Setup, answered, chat_row, project};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};

/// A project of which nothing is indexed. The picker shows it, and nobody can choose it.
fn website() -> Value {
    project("project-3", "Website", 0, 0, None)
}

/// The open project, a second one with this graph, and one of which nothing is indexed.
fn with_second_project(second: &'static str) -> Setup {
    Setup {
        second: Some(second),
        projects: json!([
            project("project-1", "Kangentic", 20, 30, Some(1_700_000_100_000)),
            project("project-2", "Mobile App", 10, 12, Some(1_700_000_050_000)),
            website(),
        ]),
        ..Setup::map(20)
    }
}

/// A part of the open picker, by the end of its test id.
fn in_picker(graph: &Graph, id: &str) -> Locator {
    graph
        .part("projects-menu")
        .get_by_test_id(&format!("knowledge-graph-projects-{id}"))
}

fn row_of(graph: &Graph, project: &str) -> Locator {
    graph.part("projects-menu").locator(&format!(
        r#"[data-testid="knowledge-graph-projects-row"][data-project-id="{project}"]"#
    ))
}

pub fn one_project() {
    let graph = Setup {
        projects: json!([
            project("project-1", "Kangentic", 12, 20, Some(1_700_000_100_000)),
            website(),
        ]),
        ..Setup::map(12)
    }
    .open();
    let picker = graph.part("projects");
    expect(&picker).to_contain_text("Kangentic");
    expect(&picker).to_contain_text("1 of 1");
    // The picker names the project, so the header does not do it again.
    let header = graph.page.get_by_test_id("surface-header-knowledge-graph");
    expect(&header.locator("h1")).to_have_text("Knowledge Graph");
    expect(&header).not().to_contain_text("Kangentic");

    picker.click();
    expect(&in_picker(&graph, "row")).to_have_count(1);
    let not_indexed = in_picker(&graph, "row-unselectable");
    expect(&not_indexed).to_have_text(pattern("Website", ""));
    expect(&not_indexed).to_be_disabled();
    // One project is always on, so here is nothing to add and nothing to take away.
    expect(&in_picker(&graph, "all")).to_be_disabled();
    expect(&in_picker(&graph, "none")).to_be_disabled();
}

pub fn second_project() {
    let graph = with_second_project("drawn").open();
    let picker = graph.part("projects");
    let islands = graph.part("island-label");
    let regions = graph.part("region-row");
    expect(&picker).to_contain_text("Kangentic");
    // The one that is not indexed does not count.
    expect(&picker).to_contain_text("1 of 2");
    expect(&islands).to_have_count(0);
    expect(&regions).to_have_count(2);

    picker.click();
    let not_indexed = in_picker(&graph, "row-unselectable");
    expect(&not_indexed).to_contain_text("Website");
    expect(&not_indexed).to_be_disabled();
    row_of(&graph, "project-2").click();
    // The press closes the picker, and the graph stays.
    graph.page.press("Escape");
    expect(&graph.part("projects-menu")).to_be_hidden();
    expect(&graph.part("page")).to_be_visible();

    // Each project is an island on the map, and has its regions in the list. The open one comes first.
    let names = ["Kangentic", "Mobile App"];
    expect(&picker).to_contain_text("All projects");
    expect(&islands).to_have_texts(&names);
    expect(&regions).to_have_count(4);
    expect(&graph.part("region-group")).to_have_texts(&names);
    expect(&graph.part("search-input")).to_have_attribute("placeholder", "Ask across 2 projects");
}

pub fn project_picker() {
    let graph = with_second_project("drawn").open();
    let picker = graph.part("projects");
    let search = graph.part("projects-search");
    let rows = in_picker(&graph, "row");
    expect(&picker).to_contain_text("Kangentic");
    picker.click();
    search.fill("mob");
    expect(&rows).to_have_count(1);
    expect(&rows).to_contain_text("Mobile App");
    expect(&in_picker(&graph, "row-unselectable")).to_have_count(0);

    // Opened again, it has forgotten the search.
    picker.click();
    expect(&graph.part("projects-menu")).to_have_count(0);
    picker.click();
    expect(&search).to_have_value("");
    expect(&rows).to_have_count(2);

    graph.part("projects-all").click();
    expect(&picker).to_contain_text("All projects");
    // There is always a map, so None leaves the open project, and the last one cannot be switched off.
    graph.part("projects-none").click();
    expect(&picker).to_contain_text("Kangentic");
    expect(&picker).to_contain_text("1 of 2");
    let open_project = row_of(&graph, "project-1");
    open_project.click();
    expect(&open_project).to_have_attribute("aria-selected", "true");
    expect(&picker).to_contain_text("1 of 2");
}

/// The first map of a large project takes about a minute. Without the picker there, only closing the graph would lead back.
pub fn scope_that_is_building() {
    let graph = with_second_project("building").open();
    let picker = graph.part("projects");
    expect(&picker).to_contain_text("Kangentic");
    picker.click();
    row_of(&graph, "project-2").click();
    // Now only the one that is building is left.
    row_of(&graph, "project-1").click();
    expect(&graph.part("body")).to_contain_text("Building the map");
    let picker = graph
        .part("pending-scope")
        .get_by_test_id("knowledge-graph-projects");
    expect(&picker).to_be_visible();

    // It is another picker, and it is closed.
    expect(&graph.part("projects-menu")).to_be_hidden();
    picker.click();
    row_of(&graph, "project-1").click();
    expect(&graph.part("region-row")).to_have_count(2);
}

pub fn answer_across_projects() {
    let mobile = json!({
        "key": "m-task-1",
        "taskId": "m-task-1",
        "displayId": 101,
        "title": "Mobile 1",
        "strength": 1,
        "docKeys": ["conversation::m-1"],
        "passage": { "sessionId": "m-session-1", "turnUuid": "u-1" },
        "projectId": "project-2",
        "projectName": "Mobile App",
        "ref": "mobile-app#101",
    });
    let mut open_project = chat_row(0, 0.8);
    open_project["projectId"] = json!("project-1");
    open_project["projectName"] = json!("Kangentic");
    open_project["ref"] = json!("kangentic#100");
    let rows = [mobile, open_project];
    let graph = Setup {
        answer: answered("Mostly mobile-app#101, then kangentic#100.", &rows, &rows),
        ..with_second_project("drawn")
    }
    .open();
    let picker = graph.part("projects");
    expect(&picker).to_contain_text("Kangentic");
    picker.click();
    row_of(&graph, "project-2").click();
    graph.page.press("Escape");
    expect(&graph.part("projects-menu")).to_be_hidden();
    expect(&graph.part("island-label")).to_have_count(2);

    graph.ask("what touched pairing?");
    poll(|| graph.answer_calls().len()).to_be(1_usize);
    let calls = graph.answer_calls();
    assert_eq!(
        calls[0]["context"]["projectIds"],
        json!(["project-1", "project-2"])
    );
    // The agent wrote both with their project. That of the open one is left out.
    expect(&graph.part("chat-ticket")).to_have_texts(&["Mobile App #101", "#100"]);
    expect(&graph.part("chat-row-project")).to_have_texts(&["Mobile App", "Kangentic"]);

    // The transcript is asked for in the project of the row.
    graph.page.evaluate(
        "() => {
          window.__transcriptProjects = [];
          window.__mockTranscriptsGetOverride = (input) => {
            window.__transcriptProjects.push(input.projectId ?? null);
            return undefined;
          };
        }",
    );
    graph.part("chat-row").first().click();
    graph
        .page
        .get_by_test_id("conversation-window")
        .wait_visible(10_000);
    let asked =
        || -> Vec<Option<String>> { graph.page.read("() => window.__transcriptProjects", ()) };
    poll(asked).until(|projects| {
        projects
            .iter()
            .any(|project| project.as_deref() == Some("project-2"))
    });
}
