//! A terminal that cannot draw with the graphics card draws without it, and tries the card again later. Without this one bad moment of the
//! card leaves the terminal slow until the app starts again.
use serde::Deserialize;
use serde_json::json;

use crate::app::{WINDOW, mark_first_output, open_app};
use crate::counted::present;
use crate::expect::poll;
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "WebGL retry schedule on a real attach failure > a terminal whose WebGL attach throws keeps a retry armed and attempts again",
    tries_again,
)]);

/// What the page says of how a terminal is drawn.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    renderer: String,
    context_loss_count: u32,
    failed_attempts: u32,
    retry_armed: bool,
    suspended_by_budget: bool,
    permanent_dom_fallback: Option<bool>,
}

#[track_caller]
fn report(page: &Page) -> Option<Report> {
    page.read(
        "(session) => window.__kangenticTerminalRenderers?.()[session] ?? null",
        SESSION,
    )
}

fn tries_again() {
    set_timeout(45_000);
    let agent = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/webgl-retry",
            "branch_name": "feature/webgl-retry",
            "base_branch": "main",
        }),
        ..OneAgent::default()
    };
    // Without WebGL in the browser each try fails as it does with a card that is blocked.
    let how = Open {
        switches: TERMINAL_TEXT,
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[&agent.seed()]);
    page.wait_for_selector("text=Kangentic", 15_000);
    let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    lane.wait_visible(15_000);

    // The terminal opens without its cover, and has something to draw.
    mark_first_output(&page, SESSION);
    page.evaluate(
        r"() => { window.electronAPI.sessions.getScrollback = async () => 'WEBGL-RETRY-FRAME\r\n'; }",
    );
    lane.locator("text=The one task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
        .locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);

    // The first try fails as the terminal opens, and the second one two seconds later. A third one is to come.
    let state = || {
        report(&page).map(|report| {
            let has_tried_again = report.failed_attempts >= 2;
            (report.renderer, report.retry_armed, has_tried_again)
        })
    };
    poll(state)
        .timeout(10_000)
        .to_be(Some(("dom".to_owned(), true, true)));

    let report = present(report(&page), "report of the terminal");
    assert!(!report.suspended_by_budget);
    assert_eq!(report.context_loss_count, 0);
    assert_eq!(report.permanent_dom_fallback, None);
}
