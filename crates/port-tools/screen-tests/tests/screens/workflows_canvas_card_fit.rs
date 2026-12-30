//! A card on the canvas of a workflow is as high as what it says, and the cards below it make room. Without these tests a card is half
//! empty or cut off, or lies over the next one. They compare cards with their own content and with each other, and know no size in pixels.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::workflow_seed::{PROJECT, WorkflowSeed, canvas_card, links};
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[
    (
        "Workflows canvas card height > a card is as tall as its content at compact density, and no two in a column overlap",
        fits_compact,
    ),
    (
        "Workflows canvas card height > a card is as tall as its content at default density, and no two in a column overlap",
        fits_default,
    ),
    (
        "Workflows canvas card height > a card is as tall as its content at comfortable density, and no two in a column overlap",
        fits_comfortable,
    ),
    (
        "Workflows canvas card height > a card that grows re-spaces its column instead of running into the card below",
        growing_card,
    ),
    (
        "Workflows canvas card height > selecting a card moves nothing at default density: every border is 1px",
        selecting_default,
    ),
    (
        "Workflows canvas card height > selecting a card moves nothing at comfortable density: every border is 1px",
        selecting_comfortable,
    ),
]);

/// The two tasks whose agent runs.
const WITH_AGENT: [&str; 2] = ["t413", "t416"];

/// What the agents have said, and a list of what goes wrong on the page: the error of a loop between sizes is an event of the window, and
/// no exception.
const AFTER: &str = "
window.__windowErrors = [];
window.addEventListener('error', (event) => { window.__windowErrors.push(event.message); });
window.__mockPreConfigure((state) => {
  const say = (session, texts) => {
    state.messageTrailCache[session] = texts.map((text, line) => ({ uuid: `${session}-${line}`, ts: line + 1, text }));
  };
  say('session-t413', [
    'Reading the cost roll-up.',
    'Summing each session into its task, and writing the migration test against a real database now.',
  ]);
  say('session-t416', [
    'Reviewed the summary serializer.',
    'Two findings need your call: show remaining as a percent or in dollars, and whether archived tasks count.',
  ]);
});
";

/// A running workflow. #413 and #416 both wait for #411, so they stand in one column.
fn seed() -> WorkflowSeed {
    let session = |task: &str, activity: &str| {
        json!({
            "taskId": task, "activity": activity, "startedAt": -3,
            "agentSessionId": format!("agent-{task}"),
        })
    };
    let task = |number: u32, lane: u32, title: &str, description: &str| {
        json!({
            "id": format!("t{number}"), "display_id": number, "title": title, "description": description,
            "swimlane_id": format!("lane-{lane}"), "workflow_id": "wf-fit",
            "created_at": -3, "updated_at": -3,
        })
    };
    let mut roll_up = task(
        413,
        5,
        "Cost roll-up per task",
        "Roll each session's cost up to its task.",
    );
    roll_up["labels"] = json!(["budgets", "stats"]);
    roll_up["pr_number"] = json!(1291);
    roll_up["pr_url"] = json!("https://github.com/example/repo/pull/1291");
    roll_up["pr_state"] = json!("open");
    roll_up["pr_merge_readiness"] = json!("ready");
    WorkflowSeed {
        project: json!({ "name": "card-fit" }),
        completed: vec![task(
            411,
            6,
            "Budget table and repository",
            "Add a budgets table with per-task limits.",
        )],
        tasks: vec![
            roll_up,
            task(
                416,
                3,
                "MCP: budgets in board_summary",
                "Add budget, spent and remaining to the summary.",
            ),
            task(
                415,
                0,
                "Card badge when a task passes its budget",
                "Show spent against budget in the card footer.",
            ),
        ],
        sessions: vec![
            session(WITH_AGENT[0], "thinking"),
            session(WITH_AGENT[1], "idle"),
        ],
        workflows: vec![json!({
            "id": "wf-fit", "title": "Usage budgets", "state": "running", "color_slot": 5,
        })],
        links: links(&[("t411", "t413"), ("t411", "t416"), ("t413", "t415")]),
        after: AFTER.to_owned(),
        size: Some((1600, 1000)),
        ..WorkflowSeed::default()
    }
}

/// Opens the workflow with cards of this density, and waits until the one that says most is drawn whole.
#[track_caller]
fn launch(density: &str) -> Page {
    set_timeout(30_000);
    let page = seed().launch();
    page.wait_for_function(
        "() => typeof window.__mockFireUsage === 'function'",
        (),
        15_000,
    );
    let usage = json!({
        "model": { "id": "claude-opus-5", "displayName": "Opus 5" },
        "contextWindow": {
            "usedPercentage": 42, "usedTokens": 420_000, "cacheTokens": 0,
            "totalInputTokens": 411_600, "totalOutputTokens": 8_400, "contextWindowSize": 1_000_000,
        },
        "cost": { "totalCostUsd": 0.5, "totalDurationMs": 18_000 },
    });
    for task in WITH_AGENT {
        page.evaluate_with(
            "([session, usage, project]) => { window.__mockFireUsage(session, usage, project); }",
            json!([format!("session-{task}"), usage, PROJECT]),
        );
    }
    page.evaluate_with(
        "async (cardDensity) => { await window.__zustandStores.config.getState().updateConfig({ cardDensity }); }",
        density,
    );
    open_workflow_on_page(&page, Some("Usage budgets"));
    expect(&page.get_by_test_id("workflow-canvas-card")).to_have_count(4);
    let busiest = canvas_card(&page, "t413");
    expect(&busiest.get_by_text("Summing each session")).to_be_visible();
    // A compact card has no row for these two.
    if density != "compact" {
        expect(&busiest.get_by_test_id("task-card-pr-link")).to_be_visible();
        expect(&busiest).to_contain_text("42%");
    }
    page
}

/// Where a card is, how high it is, and how high what it says would make it.
#[derive(Debug, Deserialize)]
struct Card {
    key: String,
    top: f64,
    bottom: f64,
    left: f64,
    height: f64,
    natural: f64,
}

#[track_caller]
fn cards(page: &Page) -> Vec<Card> {
    page.read(
        r#"() => [...document.querySelectorAll('[data-testid="workflow-canvas-card"]')].map((element) => {
          const { top, bottom, left } = element.getBoundingClientRect();
          const height = element.offsetHeight;
          const before = element.style.height;
          element.style.height = 'auto';
          const natural = element.offsetHeight;
          element.style.height = before;
          return { key: element.dataset.workflowTaskKey ?? '', top, bottom, left, height, natural };
        })"#,
        (),
    )
}

#[track_caller]
fn height_of(cards: &[Card], key: &str) -> f64 {
    let card = cards.iter().find(|card| card.key == key);
    card.expect("the card is on the canvas").height
}

/// The cards that lie over another one of their column.
fn overlaps(cards: &[Card]) -> Vec<String> {
    let mut found = Vec::new();
    for upper in cards {
        for lower in cards {
            let is_below = upper.key != lower.key
                && (upper.left - lower.left).abs() <= 1.0
                && upper.top <= lower.top;
            if is_below && upper.bottom > lower.top + 0.5 {
                found.push(format!("{} over {}", upper.key, lower.key));
            }
        }
    }
    found
}

#[track_caller]
fn expect_no_overlap(page: &Page) {
    poll(|| overlaps(&cards(page))).until(Vec::is_empty);
}

#[track_caller]
fn expect_no_errors(page: &Page) {
    assert_eq!(page.evaluate("() => window.__windowErrors"), json!([]));
}

/// The height and the place of each card, by its key.
#[track_caller]
fn heights_and_places(page: &Page) -> Value {
    page.evaluate(
        r#"() => Object.fromEntries([...document.querySelectorAll('.react-flow__node')].map((element) => {
          const card = element.querySelector('[data-testid="workflow-canvas-card"]');
          return [element.dataset.id ?? '', `${card?.offsetHeight} at ${element.style.transform}`];
        }))"#,
    )
}

#[track_caller]
fn expect_fit(density: &str) {
    let page = launch(density);
    let misfits = || -> Vec<String> {
        let cards = cards(&page).into_iter();
        cards
            .filter(|card| (card.natural - card.height).abs() > 1.0)
            .map(|card| card.key)
            .collect()
    };
    poll(misfits).until(Vec::is_empty);
    let cards = cards(&page);
    // One that waits in To Do has no words of an agent and no bar, so it is lower than the busy one.
    let (waiting, busy) = (height_of(&cards, "t415"), height_of(&cards, "t413"));
    assert!(waiting < busy, "{waiting} {busy}");
    assert_eq!(overlaps(&cards), Vec::<String>::new());
    expect_no_errors(&page);
}

fn fits_compact() {
    expect_fit("compact");
}

fn fits_default() {
    expect_fit("default");
}

fn fits_comfortable() {
    expect_fit("comfortable");
}

fn growing_card() {
    let page = launch("default");
    expect_no_overlap(&page);
    let before = height_of(&cards(&page), "t416");
    // With labels the card gets one more row, and #413 stands in its column.
    page.evaluate_with(
        "async (project) => {
          await window.electronAPI.tasks.update({ id: 't416', labels: ['mcp', 'summary', 'budgets'] });
          window.__mockFireTaskUpdatedByAgent('t416', 'MCP: budgets in board_summary', project);
        }",
        PROJECT,
    );
    poll(|| height_of(&cards(&page), "t416")).until(|height| *height > before);
    expect_no_overlap(&page);
    expect_no_errors(&page);
}

/// The board gives the card whose agent is on screen a wider border. The canvas does not, or each click would move the cards.
#[track_caller]
fn expect_selecting_moves_nothing(density: &str) {
    let page = launch(density);
    expect_no_overlap(&page);
    let card = canvas_card(&page, "t416");
    expect(&card).to_have_attribute("data-selected", "false");
    expect(&card).to_have_css("border-top-width", "1px");
    let settled = heights_and_places(&page);
    for key in ["t415", "t416", "t411", "t413"] {
        let card = canvas_card(&page, key);
        card.click();
        expect(&card).to_have_attribute("data-selected", "true");
        poll(|| heights_and_places(&page)).to_be(settled.clone());
    }
    expect_no_errors(&page);
}

fn selecting_default() {
    expect_selecting_moves_nothing("default");
}

fn selecting_comfortable() {
    expect_selecting_moves_nothing("comfortable");
}
