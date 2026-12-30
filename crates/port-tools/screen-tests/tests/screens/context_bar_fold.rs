//! The bar of the terminal panel is one row. What has no room goes into a list behind its last button, and the agent, the model and
//! the effort stay.
use serde::Deserialize;
use serde_json::json;

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, context_bar, update_usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Context bar fold > a bar with room folds nothing; a narrow one keeps one row, folds the shell first, and lists it under +N",
        folds_the_shell_first,
    ),
    (
        "Context bar fold > cost and the context counts fold before a bar drops under 80px, and the list keeps their pill look",
        keeps_room_for_the_meters,
    ),
    (
        "Context bar fold > tool calls folded into the list open their table above the +N pill",
        table_of_tool_calls,
    ),
]);

/// A second row would make the bar higher than this.
const ONE_ROW: f64 = 40.0;

/// The app in a wide window, with an agent that has said all that the bar can show.
#[track_caller]
fn open() -> (Page, Locator) {
    let page = OneAgent {
        before: "window.__mockAgentListOverrides = {
          claude: { found: true, path: '/usr/bin/claude', version: '2.1.314' },
        };"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch();
    let bar = context_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    update_usage(
        &page,
        &json!({
            "model": {
                "id": "claude-sonnet-5-5",
                "displayName": "Sonnet 5.5",
                "effort": "medium",
                "reportedByAgent": true,
            },
            "contextWindow": {
                "usedPercentage": 11,
                "usedTokens": 105_500,
                "cacheTokens": 20_000,
                "totalInputTokens": 105_500,
                "totalOutputTokens": 4_200,
                "contextWindowSize": 1_000_000,
            },
            "cost": { "totalCostUsd": 12.34, "totalDurationMs": 600_000 },
            "toolCallCount": 42,
        }),
    );
    poll(|| bar.text_content()).until(|text| text.contains("Sonnet 5.5"));
    (page, bar)
}

fn folds_the_shell_first() {
    let (page, bar) = open();
    let folded = bar.locator("[data-folded]");
    let more = bar.get_by_test_id("context-bar-overflow");
    expect(&folded).to_have_count(0);
    expect(&more).to_have_attribute("aria-hidden", "true");

    page.set_viewport_size(900, 700);
    expect(&bar.locator(r#"[data-fold-id="shell"][data-folded]"#)).to_have_count(1);
    assert!(bar.bounding_box().height <= ONE_ROW);
    expect(&bar.locator(r#"[data-fold-id="agent"]"#)).to_be_visible();
    expect(&bar.locator(r#"[data-fold-id="agent"][data-folded]"#)).to_have_count(0);
    expect(&bar.get_by_test_id("context-bar-model-trigger")).to_be_visible();
    expect(&bar.get_by_test_id("context-bar-effort-trigger")).to_be_visible();
    let fits = bar.evaluate("(bar) => bar.scrollWidth <= bar.clientWidth + 1");
    assert_eq!(fits, json!(true), "something runs over the end of the bar");

    expect(&more).to_be_visible();
    let count = bar
        .locator(":scope > [data-folded], :scope > * > [data-folded]")
        .count();
    expect(&more).to_have_text(format!("+{count}"));
    more.click();
    let list = page.get_by_test_id("context-bar-overflow-list");
    expect(&list).to_be_visible();
    expect(&list.locator(r#"[data-overflow-item="shell"]"#)).to_contain_text(pattern("bash", "i"));

    page.press("Escape");
    expect(&list).to_have_count(0);
    expect(&bar).to_be_visible();

    page.set_viewport_size(1920, 1080);
    expect(&folded).to_have_count(0);
}

#[derive(Debug, Deserialize)]
struct Row {
    /// Something shows that may go into the list.
    has_optional: bool,
    /// The width of the narrowest meter, if there is one.
    narrowest: Option<f64>,
}

#[derive(Deserialize)]
struct Fills {
    list: String,
    pill: String,
}

fn keeps_room_for_the_meters() {
    let (page, bar) = open();
    let row = || -> Row {
        let row = bar.evaluate(
            r#"(bar) => {
              const optional = ['shell', 'version', 'agent-active', 'elapsed', 'tokens', 'tool-calls', 'cost', 'context-fraction'];
              const meters = [...bar.querySelectorAll('[data-meter] [data-meter-track]')]
                .filter((track) => !track.closest('[data-folded]'))
                .map((track) => track.getBoundingClientRect().width);
              return {
                has_optional: optional.some((id) => bar.querySelector(`[data-fold-id="${id}"]:not([data-folded])`)),
                narrowest: meters.length > 0 ? Math.min(...meters) : null,
              };
            }"#,
        );
        serde_json::from_value(row).expect("a row")
    };
    // While anything else shows, each meter has the 80 pixels that it is easy to read with.
    for width in [1400, 1200, 1100, 1000, 900, 800, 760] {
        page.set_viewport_size(width, 700);
        poll(row).until(|row| !row.has_optional || row.narrowest.is_none_or(|width| width >= 79.5));
    }
    expect(&bar.locator(r#"[data-fold-id="cost"][data-folded]"#)).to_have_count(1);
    expect(&bar.locator(r#"[data-fold-id="context"][data-folded]"#)).to_have_count(0);

    // The list has the fill of the bar, so each thing in it needs its own to stand out.
    bar.get_by_test_id("context-bar-overflow").click();
    let list = page.get_by_test_id("context-bar-overflow-list");
    expect(&list).to_be_visible();
    let fills = list.evaluate(
        r#"(list) => {
          const pill = list.querySelector('[data-overflow-item="cost"] > *');
          const fill = (element) => (element ? getComputedStyle(element).backgroundColor : '');
          return { list: fill(list), pill: fill(pill) };
        }"#,
    );
    let fills: Fills = serde_json::from_value(fills).expect("two colors");
    assert_ne!(fills.pill, "");
    assert_ne!(fills.pill, fills.list);
}

fn table_of_tool_calls() {
    let (page, bar) = open();
    page.set_viewport_size(760, 700);
    expect(&bar.locator(r#"[data-fold-id="tool-calls"][data-folded]"#)).to_have_count(1);
    let more = bar.get_by_test_id("context-bar-overflow");
    more.click();
    page.get_by_test_id("context-bar-tool-calls-overflow")
        .click();
    expect(&page.get_by_test_id("context-bar-overflow-list")).to_have_count(0);
    let table = page.get_by_test_id("context-bar-tool-breakdown-popover");
    expect(&table).to_be_visible();
    // It belongs to the button, because its own place in the bar is not drawn.
    let area = table.bounding_box();
    assert!(area.bottom() <= more.bounding_box().y + 2.0);
}
