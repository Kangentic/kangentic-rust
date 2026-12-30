//! The priority, the labels and the pull request on a card of the Agent Monitor.
//!
//! They look as on the board, and the same settings hide them. The line above the foot of a card closes the row of labels, and is
//! there only with such a row.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Monitor card priority and labels > a priority-only card shows the meter after #N and no rule under its trail, and a labelled one its label row, the rule and no meter",
        look_of_cards,
    ),
    (
        "the Pull requests setting hides the PR link on monitor cards (#1317)",
        pull_requests_setting,
    ),
    (
        "the Priority and Labels settings hide each on monitor cards",
        priority_and_labels_settings,
    ),
]);

/// The sessions whose tasks have only this.
const PRIORITY: &str = "sess-priority-only";
const LABEL: &str = "sess-label-only";
const PULL_REQUEST: &str = "sess-with-pr";

#[track_caller]
fn open_monitor() -> Page {
    let page = launch_seeded(&fill(
        include_str!("seeds/monitor_card_priority.js"),
        &[
            ("PRIORITY", PRIORITY),
            ("LABEL", LABEL),
            ("PULL_REQUEST", PULL_REQUEST),
        ],
    ));
    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-grid").wait_visible(10_000);
    page
}

fn card(page: &Page, session: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="monitor-card"][data-session-id="{session}"]"#
    ))
}

fn meter(page: &Page, session: &str) -> Locator {
    card(page, session).get_by_test_id("priority-pill")
}

fn label_row(page: &Page, session: &str) -> Locator {
    card(page, session).get_by_test_id("task-pills")
}

/// Writes a setting the way its switch does.
#[track_caller]
fn configure(page: &Page, settings: &Value) {
    page.evaluate_with(
        "(settings) => window.__zustandStores.config.getState().updateConfig(settings)",
        settings,
    );
}

/// Waits until the foot of a card has its line, or has none. Each element has a border in this app, and most are 0 pixels wide.
#[track_caller]
fn expect_footer_line(page: &Page, session: &str, is_there: bool) {
    let footer = card(page, session).get_by_test_id("monitor-card-usage");
    poll(|| {
        footer.wait_visible(5_000);
        footer.evaluate("(element) => parseFloat(getComputedStyle(element).borderTopWidth) > 0")
    })
    .to_be(is_there);
}

fn look_of_cards() {
    let page = open_monitor();
    let first = card(&page, PRIORITY);
    // Without the words of the agent a missing line would say nothing.
    expect(&first.get_by_test_id("monitor-card-trail")).to_be_visible();
    let mark = meter(&page, PRIORITY);
    expect(&mark).to_have_accessible_name("Priority: High");
    expect(&mark).to_have_attribute("data-variant", "inline");
    expect(&mark.locator(r#"[data-testid="priority-meter"] [data-filled]"#)).to_have_count(3);
    let after_number = r#"[data-testid="monitor-card-display-id"] + [data-testid="priority-pill"]"#;
    expect(&first.locator(after_number)).to_have_count(1);
    expect(&first.get_by_test_id("monitor-card-display-id")).to_have_text("#1040");
    expect(&label_row(&page, PRIORITY)).to_have_count(0);
    expect_footer_line(&page, PRIORITY, false);

    expect(&label_row(&page, LABEL)).to_have_text("bug");
    expect(&meter(&page, LABEL)).to_have_count(0);
    expect_footer_line(&page, LABEL, true);
}

fn pull_requests_setting() {
    set_timeout(60_000);
    let page = open_monitor();
    let link = card(&page, PULL_REQUEST).get_by_test_id("monitor-card-pr-link");
    expect(&link).to_be_visible();
    // The card of the board has a shorter one, without the icon and without the ring that beats while the checks run.
    expect(&link).to_have_text(pattern(r"PR #\d+", ""));
    expect(&link.locator(".lucide-external-link")).to_have_count(1);
    expect(&page.get_by_test_id("monitor-card-pr-link-pulse")).to_have_count(1);
    configure(&page, &json!({ "showTaskPullRequests": false }));
    expect(&link).to_have_count(0);
    configure(&page, &json!({ "showTaskPullRequests": true }));
    expect(&link).to_be_visible();
}

fn priority_and_labels_settings() {
    set_timeout(60_000);
    let page = open_monitor();
    configure(&page, &json!({ "showTaskPriority": false }));
    expect(&meter(&page, PRIORITY)).to_have_count(0);
    expect(&label_row(&page, LABEL)).to_have_text("bug");
    configure(&page, &json!({ "showTaskPriority": true }));

    configure(&page, &json!({ "showTaskLabels": false }));
    expect(&label_row(&page, LABEL)).to_have_count(0);
    expect(&meter(&page, PRIORITY)).to_have_count(1);
    expect_footer_line(&page, LABEL, false);
}
