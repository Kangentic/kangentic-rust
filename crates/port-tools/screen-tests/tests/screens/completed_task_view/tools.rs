//! The table of the tools that all runs of a task called. The total of Runs opens it.
use serde_json::{Value, json};

use super::report::{tool, with};
use super::{App, Completed};
use crate::expect::expect;
use crate::locator::{Find, Locator};

/// The table of a task that called these tools.
struct Tools {
    app: App,
    table: Locator,
    /// The names, from top to bottom.
    names: Locator,
}

impl Tools {
    #[track_caller]
    fn open(tools: &[Value]) -> Self {
        let app = Completed {
            summary: json!({ "toolBreakdown": tools }),
            ..Completed::default()
        }
        .open_usage();
        app.get_by_test_id("completed-total-tool-calls").click();
        let table = app.get_by_test_id("session-summary-by-tool");
        expect(&table).to_be_visible();
        let names = table.locator("tbody tr td:first-child");
        Self { app, table, names }
    }

    fn head(&self) -> Locator {
        self.table.locator("thead tr")
    }

    /// The button in the head of a column.
    fn sort(&self, column: &str) -> Locator {
        self.app.get_by_test_id(&format!("by-tool-sort-{column}"))
    }

    fn header(&self, column: &str) -> Locator {
        self.table.locator("th").having(&self.sort(column))
    }

    fn row(&self, tool: &str) -> Locator {
        self.table.locator("tbody tr").having_text(tool)
    }

    #[track_caller]
    fn expect_order(&self, names: &[&str]) {
        expect(&self.names).to_have_texts(names);
    }
}

/// How many tokens the answers of a tool had.
fn with_tokens(tool: Value, tokens: u32) -> Value {
    with(tool, json!({ "resultTokens": tokens }))
}

pub fn no_rows() {
    let app = Completed::default().open_usage();
    expect(&app.get_by_test_id("completed-runs-total")).to_contain_text("5");
    expect(&app.get_by_test_id("completed-total-tool-calls")).to_have_count(0);
}

pub fn columns_left_out() {
    let tools = Tools::open(&[tool("Bash", 3, 4_200)]);
    for column in ["Cost", "In", "Out", "Failed"] {
        expect(&tools.head()).not().to_contain_text(column);
    }
}

pub fn cost_and_failed() {
    let failed = json!({ "interruptedCount": 1, "costUsd": 0.04 });
    let tools = Tools::open(&[
        with(tool("Bash", 5, 12_000), failed),
        tool("Read", 20, 1_500),
    ]);
    expect(&tools.head()).to_contain_text("Cost");
    expect(&tools.head()).to_contain_text("Failed");
    expect(&tools.row("Read")).to_contain_text("-");
}

pub fn sorts() {
    let tools = Tools::open(&[
        tool("Bash", 3, 4_200),
        tool("Read", 12, 850),
        tool("Edit", 7, 9_000),
    ]);
    tools.expect_order(&["Read", "Edit", "Bash"]);
    expect(&tools.header("calls")).to_have_attribute("aria-sort", "descending");
    tools.sort("time").click();
    tools.expect_order(&["Edit", "Bash", "Read"]);
    tools.sort("time").click();
    tools.expect_order(&["Read", "Bash", "Edit"]);
    expect(&tools.header("time")).to_have_attribute("aria-sort", "ascending");
}

pub fn sorts_by_name() {
    let tools = Tools::open(&[
        tool("Read", 3, 850),
        tool("Edit", 12, 9_000),
        tool("Bash", 7, 4_200),
    ]);
    let header = tools.header("tool");
    tools.expect_order(&["Edit", "Bash", "Read"]);
    expect(&header).not().to_have_some_attribute("aria-sort");

    tools.sort("tool").click();
    tools.expect_order(&["Bash", "Edit", "Read"]);
    expect(&header).to_have_attribute("aria-sort", "ascending");
    expect(&tools.header("calls"))
        .not()
        .to_have_some_attribute("aria-sort");

    tools.sort("tool").click();
    tools.expect_order(&["Read", "Edit", "Bash"]);
    expect(&header).to_have_attribute("aria-sort", "descending");
}

pub fn sorts_without_tokens() {
    let tools = Tools::open(&[
        tool("Edit", 20, 0),
        with_tokens(tool("Read", 9, 0), 41_000),
        with_tokens(tool("Bash", 4, 0), 2_300),
    ]);
    tools.expect_order(&["Edit", "Read", "Bash"]);
    // Edit has no tokens, so it is last whichever way the others go.
    tools.sort("tokens").click();
    tools.expect_order(&["Read", "Bash", "Edit"]);
    tools.sort("tokens").click();
    tools.expect_order(&["Bash", "Read", "Edit"]);
}

pub fn waited_calls() {
    let waited = |tool: Value, calls: u32| with(tool, json!({ "waitedCount": calls }));
    let tools = Tools::open(&[
        waited(tool("Bash", 3, 4_200), 1),
        tool("Read", 12, 850),
        waited(tool("AskUserQuestion", 2, 0), 2),
    ]);
    expect(&tools.sort("time")).to_have_accessible_description(
        "How long each tool ran. Leaves out the 3 calls that waited for your answer or approval.",
    );
    // Time and Avg.
    let cells = tools.row("AskUserQuestion").locator("td");
    expect(&cells.nth(2)).to_have_text("-");
    expect(&cells.nth(3)).to_have_text("-");
    let cells = tools.row("Bash").locator("td");
    expect(&cells.nth(2)).to_have_text("4.2s");
    expect(&cells.nth(3)).to_have_text("2.1s");
}

pub fn explains_headers() {
    // With all that a column needs to be there.
    let costing = |tool: Value, cost: f64| with(tool, json!({ "costUsd": cost }));
    let tools = Tools::open(&[
        costing(with_tokens(tool("Bash", 4, 4_200), 2_300), 0.04),
        costing(with_tokens(tool("Read", 9, 850), 41_000), 0.01),
    ]);
    expect(&tools.sort("time")).to_have_accessible_description("How long each tool ran.");
    expect(&tools.sort("avg"))
        .to_have_accessible_description("Average run time of the calls Time counts.");
    expect(&tools.sort("tokens")).to_have_accessible_description(
        "Estimated tokens this tool's output added to the main conversation. Not billed tokens; subagent calls are not counted.",
    );
    // The name stays beside it.
    expect(&tools.sort("tokens")).to_have_accessible_name("Tokens");

    expect(&tools.sort("cost")).to_have_accessible_name("Cost");
    for column in ["cost", "calls", "tool"] {
        expect(&tools.sort(column)).to_have_accessible_description("");
    }
}

pub fn only_counts() {
    let tools = Tools::open(&[
        with_tokens(tool("Bash", 4, 0), 2_300),
        with_tokens(tool("Read", 9, 0), 41_000),
    ]);
    expect(&tools.head()).to_contain_text("Tokens");
    expect(&tools.head()).not().to_contain_text("Time");
    expect(&tools.head()).not().to_contain_text("Avg");
    expect(&tools.row("Read")).to_contain_text("41k");
}
