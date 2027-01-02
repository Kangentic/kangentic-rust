//! The MCP Server tab with its list of tools, in groups that open and close.
use kangentic_browser_page::Media;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{close_settings, open_tab, settings_on};
use crate::app::open_settings;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

/// The list of 0.74.0, as the tests of the settings hold the app's own list against it.
const RECORDING: &str =
    include_str!("../../../../../renderer/components/settings/panel/fixtures/mcp-tools.json");
/// The tools it does not have, and the ones that say something else since.
const NEWER: &str =
    include_str!("../../../../../renderer/components/settings/panel/fixtures/newer/mcp-tool.json");

#[derive(Deserialize)]
struct Recording<Output> {
    cases: Vec<Case<Output>>,
}

#[derive(Deserialize)]
struct Case<Output> {
    output: Output,
}

/// The page of the documentation, the groups and the tools.
type List = (String, Vec<Group>, Vec<Tool>);

/// Its fields stand in a list, in this order.
#[derive(Deserialize)]
struct Group {
    id: String,
    label: String,
    starts_closed: bool,
}

/// The same.
#[derive(Deserialize)]
struct Tool {
    name: String,
    #[serde(rename = "label")]
    _label: String,
    blurb: String,
    group: String,
    documentation: String,
}

struct Listed {
    groups: Vec<Group>,
    tools: Vec<Tool>,
}

impl Listed {
    fn read() -> Self {
        let recording: Recording<List> = serde_json::from_str(RECORDING).expect("a recording");
        let case = recording.cases.into_iter().next().expect("its one case");
        let (_, groups, mut tools) = case.output;
        let newer: Recording<Tool> = serde_json::from_str(NEWER).expect("a recording");
        for Case { output: newer } in newer.cases {
            match tools.iter_mut().find(|tool| tool.name == newer.name) {
                Some(tool) => *tool = newer,
                None => tools.push(newer),
            }
        }
        Self { groups, tools }
    }

    fn count_in(&self, group: &str) -> usize {
        self.tools.iter().filter(|tool| tool.group == group).count()
    }

    /// How many tools show when the tab opens.
    fn count_open(&self) -> usize {
        let open = self.groups.iter().filter(|group| !group.starts_closed);
        open.map(|group| self.count_in(&group.id)).sum()
    }
}

fn toggle(page: &Page, group: &str) -> Locator {
    page.get_by_test_id(&format!("mcp-tool-group-{group}-toggle"))
}

fn body(page: &Page, group: &str) -> Locator {
    page.get_by_test_id(&format!("mcp-tool-group-{group}-body"))
}

fn chevron(page: &Page, group: &str) -> Locator {
    toggle(page, group).locator(".card-group-chevron")
}

#[track_caller]
fn expect_open(page: &Page, group: &str, is_open: bool) {
    expect(&toggle(page, group)).to_have_attribute("aria-expanded", is_open.to_string());
}

pub fn shows_the_tools() {
    let listed = Listed::read();
    let page = settings_on("MCP Server");
    expect(&page.get_by_role(&Role::named("switch", "MCP server"))).to_be_visible();
    expect(&page.get_by_text("Give agents tools to work with your board.")).to_be_visible();
    // Two rows that were taken out are not there, and the row of the connection is.
    expect(&page.get_by_text("Max Tasks Per Session")).to_have_count(0);
    expect(&page.get_by_test_id("setting-row-mcpServer.connection"))
        .to_contain_text("MCP connection");
    expect(&page.get_by_test_id("mcp-connection-status")).to_have_text("Connected");
    expect(&page.get_by_test_id("mcp-docs-row")).to_have_count(0);

    for group in &listed.groups {
        let toggle = toggle(&page, &group.id);
        expect(&toggle).to_contain_text(group.label.as_str());
        expect(&toggle).to_contain_text(listed.count_in(&group.id).to_string());
        expect_open(&page, &group.id, !group.starts_closed);
    }

    // Some tools of each group. Short names are also words elsewhere in the panel.
    let in_group = |group: &str| page.get_by_test_id(&format!("mcp-tool-group-{group}"));
    let [tasks, artifacts, board] = ["tasks", "artifacts", "board"].map(in_group);
    expect(&tasks.get_by_text("Create Task")).to_be_visible();
    expect(&tasks.get_by_text_exactly("Move Task")).to_be_visible();
    expect(&tasks.get_by_text("Delete Task")).to_be_visible();
    expect(&artifacts.get_by_text("Save Artifact")).to_be_visible();
    expect(&tasks.get_by_text("Save Artifact")).to_have_count(0);
    expect(&board.get_by_text("List Backlog")).to_be_visible();
    expect(&board.get_by_text_exactly("Search")).to_be_visible();
    expect(&in_group("sessions").get_by_text("Session History")).to_be_visible();
    expect(&in_group("browser").get_by_text("Bounding Box")).to_be_visible();
    expect(&body(&page, "diagnostics")).to_be_hidden();
    toggle(&page, "diagnostics").click();
    for tool in ["Tail Logs", "Query Database", "List Worktrees"] {
        expect(&in_group("diagnostics").get_by_text_exactly(tool)).to_be_visible();
    }
    let cells = page.get_by_test_id("mcp-tool-cell");
    expect(&cells).to_have_count(listed.tools.len());

    // A cell can cut its name short, so its tip begins with the whole one.
    let create = listed
        .tools
        .iter()
        .find(|tool| tool.name == "kangentic_create_task");
    let create = present(create, "tool that creates a task");
    let cell = cells.having_text("Create Task");
    cell.hover();
    let tip = page.locator("[data-tooltip]");
    expect(&tip).to_have_text(pattern("^Create Task", ""));
    expect(&tip).to_contain_text(create.blurb.as_str());
    expect(&tip).to_contain_text("Opens the docs page");

    page.evaluate(
        "() => {
          window.__openedExternalUrls = [];
          window.electronAPI.shell.openExternal = async (url) => { window.__openedExternalUrls.push(url); };
        }",
    );
    cell.click();
    poll(|| page.evaluate("() => window.__openedExternalUrls"))
        .to_be(json!([create.documentation]));
    expect(&tip).to_have_count(0);

    expect(&page.get_by_role(&Role::exactly("button", "About MCP server")))
        .to_have_accessible_description(pattern("^Each agent session gets a local MCP server", ""));
    close_settings(&page);
}

/// A closed group keeps its cells in the page and hides them, so only those that can be seen are counted.
pub fn groups_collapse() {
    let listed = Listed::read();
    let page = settings_on("MCP Server");
    let cells = page.locator(r#"[data-testid="mcp-tool-cell"]:visible"#);
    let board = body(&page, "board");
    let all_open = listed.count_open();
    expect(&board).to_be_visible();
    expect_open(&page, "diagnostics", false);
    expect(&cells).to_have_count(all_open);

    toggle(&page, "board").click();
    expect_open(&page, "board", false);
    expect(&board).to_be_hidden();
    expect(&cells).to_have_count(all_open - listed.count_in("board"));

    toggle(&page, "board").click();
    expect_open(&page, "board", true);
    expect(&board).to_be_visible();
    expect(&cells).to_have_count(all_open);

    // The panel comes back on this tab, with each group as it was at first.
    toggle(&page, "board").click();
    expect(&board).to_be_hidden();
    toggle(&page, "diagnostics").click();
    expect_open(&page, "diagnostics", true);
    close_settings(&page);
    open_settings(&page);
    expect_open(&page, "board", true);
    expect_open(&page, "diagnostics", false);
    expect(&cells).to_have_count(all_open);
    close_settings(&page);
}

/// Whether the element takes the focus. It gives it back.
#[track_caller]
fn takes_focus(cell: &Locator) -> Value {
    cell.evaluate(
        "(element) => {
          element.focus();
          const landed = document.activeElement === element;
          element.blur();
          return landed;
        }",
    )
}

/// While a group closes it still counts as visible, and only at the end it does not.
#[track_caller]
fn expect_visibility(body: &Locator, wanted: &str) {
    poll(|| body.evaluate("(element) => getComputedStyle(element).visibility"))
        .timeout(3_000)
        .to_be(wanted);
}

/// How the arrow of a group is turned, and what of it can move.
#[track_caller]
fn turn(page: &Page, group: &str) -> (String, String) {
    let read = chevron(page, group).evaluate(
        "(element) => {
          const { rotate, transitionProperty } = getComputedStyle(element);
          return [rotate, transitionProperty];
        }",
    );
    serde_json::from_value(read).expect("two texts")
}

pub fn closed_group_takes_no_focus() {
    let page = settings_on("MCP Server");
    let first_cell = |group: &str| body(&page, group).get_by_test_id("mcp-tool-cell").first();
    let board = body(&page, "board");
    let board_cell = first_cell("board");
    expect_open(&page, "board", true);
    assert_eq!(takes_focus(&board_cell), true);

    expect_open(&page, "diagnostics", false);
    expect_visibility(&body(&page, "diagnostics"), "hidden");
    assert_eq!(takes_focus(&first_cell("diagnostics")), false);

    toggle(&page, "board").click();
    expect_visibility(&board, "hidden");
    assert_eq!(takes_focus(&board_cell), false);
    toggle(&page, "board").click();
    expect_visibility(&board, "visible");
    assert_eq!(takes_focus(&board_cell), true);

    let controlled = toggle(&page, "tasks")
        .get_attribute("aria-controls")
        .unwrap_or_default();
    assert_ne!(controlled, "");
    let is_body = body(&page, "tasks").evaluate_with(
        "(element, id) => document.getElementById(id) === element",
        controlled,
    );
    assert_eq!(is_body, true);

    // The arrow turns by the property `rotate`, so it moves only when its transition is about that one.
    expect_open(&page, "tasks", true);
    expect_open(&page, "diagnostics", false);
    let (open, open_moves) = turn(&page, "tasks");
    let (closed, closed_moves) = turn(&page, "diagnostics");
    assert_eq!(open, "180deg");
    assert_eq!(closed, "none");
    for moves in [open_moves, closed_moves] {
        assert!(
            moves.split(',').any(|property| property.trim() == "rotate"),
            "it moves only by {moves}"
        );
    }
    close_settings(&page);
}

/// How long each property of the element takes to change, in seconds.
#[track_caller]
fn transition_seconds(element: &Locator) -> Vec<f64> {
    let read = element.evaluate("(element) => getComputedStyle(element).transitionDuration");
    let text = read.as_str().expect("a text");
    let seconds = |entry: &str| {
        let (number, scale) = match entry.strip_suffix("ms") {
            Some(number) => (number, 0.001),
            None => (entry.trim_end_matches('s'), 1.0),
        };
        number.parse::<f64>().expect("a number") * scale
    };
    text.split(',').map(|entry| seconds(entry.trim())).collect()
}

/// Whether a group and its arrow move when it opens. Two claims.
#[track_caller]
fn expect_motion(page: &Page, is_moving: bool) {
    for part in [body(page, "board"), chevron(page, "board")] {
        let seconds = transition_seconds(&part);
        assert!(
            !seconds.is_empty() && seconds.iter().all(|time| (*time > 0.0) == is_moving),
            "{} takes {seconds:?}",
            part.selector()
        );
    }
}

/// The app's own rule against animations does not reach transitions, so the groups have a rule of their own for it.
pub fn groups_without_motion() {
    let page = settings_on("MCP Server");
    let html = page.locator("html");
    let no_motion = || pattern(r"(^|\s)no-motion(\s|$)", "");
    let animations = page.get_by_test_id("setting-row-animationsEnabled");
    expect(&html).not().to_have_class(no_motion());
    expect_motion(&page, true);

    open_tab(&page, "Performance");
    expect(&animations).to_have_attribute("aria-checked", "true");
    animations.click();
    expect(&html).to_have_class(no_motion());
    open_tab(&page, "MCP Server");
    expect_motion(&page, false);

    open_tab(&page, "Performance");
    animations.click();
    expect(&html).not().to_have_class(no_motion());
    open_tab(&page, "MCP Server");
    expect_motion(&page, true);

    // The wish of the system counts too, with the animations of the app on.
    page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    let is_reduced = page.evaluate("() => matchMedia('(prefers-reduced-motion: reduce)').matches");
    assert_eq!(is_reduced, true);
    expect(&html).not().to_have_class(no_motion());
    expect_motion(&page, false);
    close_settings(&page);
}
