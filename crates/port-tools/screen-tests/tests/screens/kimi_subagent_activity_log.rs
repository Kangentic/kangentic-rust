//! An agent can start an agent of its own. The Activity tab of the terminal panel has a row for its start and one for its end, each with
//! a badge and its name.
use serde_json::json;

use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "ActivityLog - SubagentStart and SubagentStop rendering > Activity tab button is visible when a running session exists",
        has_a_tab,
    ),
    (
        "ActivityLog - SubagentStart and SubagentStop rendering > SubagentStart event renders as \"Subagent\" badge with detail \"explore\"",
        start,
    ),
    (
        "ActivityLog - SubagentStart and SubagentStop rendering > SubagentStop event renders as \"Subagent done\" badge with detail \"explore\"",
        end,
    ),
    (
        "ActivityLog - SubagentStart and SubagentStop rendering > both subagent events appear in the Activity log (two rows visible)",
        both,
    ),
]);

/// The app with an agent whose own agent, `explore`, has come and gone.
#[track_caller]
fn open() -> Page {
    OneAgent {
        project: json!({ "default_agent": "kimi" }),
        task: json!({ "agent": "kimi" }),
        lane: Some("Planning"),
        activity: Some("idle"),
        after: format!(
            "window.__mockPreConfigure((state) => {{
              const now = Date.now();
              state.eventCache['{SESSION}'] = [
                {{ ts: now, type: 'subagent_start', detail: 'explore' }},
                {{ ts: now + 500, type: 'subagent_stop', detail: 'explore' }},
              ];
            }});"
        ),
        ..OneAgent::default()
    }
    .launch()
}

fn tab(page: &Page) -> Locator {
    page.locator(r#"button:has-text("Activity")"#)
}

/// The badge of the start and that of the end, with the tab open.
#[track_caller]
fn open_tab(page: &Page) -> (Locator, Locator) {
    tab(page).click();
    let started = page.get_by_text_exactly("Subagent");
    (started, page.get_by_text_exactly("Subagent done"))
}

fn has_a_tab() {
    let page = open();
    expect(&tab(&page)).timeout(10_000).to_be_visible();
}

fn start() {
    let page = open();
    let (started, _) = open_tab(&page);
    expect(&started).to_be_visible();
    expect(&started.first()).to_be_visible();
    expect(&page.get_by_text("explore").first()).to_be_visible();
}

fn end() {
    let page = open();
    let (_, ended) = open_tab(&page);
    expect(&ended).to_be_visible();
}

fn both() {
    let page = open();
    let (started, ended) = open_tab(&page);
    expect(&started).to_be_visible();
    expect(&ended).to_be_visible();
    expect(&page.get_by_text_exactly("explore")).to_have_count(2);
}
