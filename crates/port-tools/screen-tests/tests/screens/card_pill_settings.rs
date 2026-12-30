//! The switches for what a card shows. Without these one switch can change the setting of another, hide the priority in the window of
//! a task too, or be off for somebody who never touched it. A long title or many labels can also push the footer out of a card.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app, open_settings};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "the Priority and Labels switches write their own keys, and only cards obey them",
        switches,
    ),
    (
        "at 125 percent scaling the meter stays even, and a long title and twenty labels stay inside the card",
        crowded_card,
    ),
    ("a saved config without the keys reads as on", no_saved_keys),
]);

const LABELLED: &str = "task-labelled";
const DONE: &str = "task-done";
const CROWDED: &str = "task-crowded";

/// How much larger the system draws everything in the case with the crowded card.
const SCALING: f64 = 1.25;

/// The board, after the scripts that come on top of the seed.
#[track_caller]
fn open(how: &Open, has_no_keys: bool, more: &[&str]) -> Page {
    set_timeout(60_000);
    let seed = fill(
        include_str!("seeds/card_pill_settings.js"),
        &[("HAS_NO_KEYS", &has_no_keys.to_string())],
    );
    let mut scripts = vec![seed.as_str()];
    scripts.extend(more);
    let page = open_app(how, &scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    card(&page, LABELLED).wait_visible(15_000);
    page
}

fn usual() -> Open {
    Open {
        size: Some(WINDOW),
        ..Open::default()
    }
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

/// The switch of a setting.
fn switch(page: &Page, setting: &str) -> Locator {
    page.get_by_test_id(&format!("setting-row-{setting}"))
}

#[track_caller]
fn expect_on(switch: &Locator) {
    expect(switch).to_have_attribute("aria-checked", "true");
}

#[track_caller]
fn expect_off(switch: &Locator) {
    expect(switch).to_have_attribute("aria-checked", "false");
}

#[track_caller]
fn open_task_tab(page: &Page) {
    open_settings(page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Task"))
        .click();
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

/// The two keys as they are saved. One that was never saved is not in the answer.
#[track_caller]
fn saved(page: &Page) -> Value {
    page.evaluate(
        "async () => {
          const config = await window.electronAPI.config.getGlobal();
          return { priority: config.showTaskPriority, labels: config.showTaskLabels };
        }",
    )
}

#[track_caller]
fn expect_saved(page: &Page, priority: bool, labels: bool) {
    poll(|| saved(page))
        .timeout(3_000)
        .to_be(json!({ "priority": priority, "labels": labels }));
}

/// The same for the three kinds of links. A key that was never saved counts as on, so this is what a card reads.
#[track_caller]
fn expect_links(page: &Page, artifacts: bool, issues: bool, pull_requests: bool) {
    let seen = || {
        page.evaluate(
            "async () => {
              const config = await window.electronAPI.config.getGlobal();
              return {
                artifacts: config.showTaskArtifacts !== false,
                issues: config.showTaskIssues !== false,
                pullRequests: config.showTaskPullRequests !== false,
              };
            }",
        )
    };
    poll(seen).timeout(3_000).to_be(json!({
        "artifacts": artifacts,
        "issues": issues,
        "pullRequests": pull_requests,
    }));
}

/// All of it happens on one page, part after part. The first part leaves both switches off for the later ones.
fn switches() {
    let page = open(&usual(), false, &[]);
    own_keys(&page);
    keys_of_the_links(&page);
    cards_draw_neither(&page);
    window_still_shows_both(&page);
    backlog_still_shows_both(&page);
}

#[track_caller]
fn own_keys(page: &Page) {
    open_task_tab(page);
    let priority = switch(page, "showTaskPriority");
    let labels = switch(page, "showTaskLabels");
    expect_on(&priority);
    expect_on(&labels);

    priority.click();
    expect_off(&priority);
    expect_saved(page, false, true);
    priority.click();
    expect_saved(page, true, true);

    labels.click();
    expect_off(&labels);
    expect_saved(page, true, false);
    priority.click();
    expect_saved(page, false, false);
    close_settings(page);
}

#[track_caller]
fn keys_of_the_links(page: &Page) {
    open_task_tab(page);
    let artifacts = switch(page, "showTaskArtifacts");
    let issues = switch(page, "showTaskIssues");
    let pull_requests = switch(page, "showTaskPullRequests");
    for link in [&artifacts, &issues, &pull_requests] {
        expect_on(link);
    }
    let labels_area = switch(page, "showTaskLabels").try_bounding_box();
    let artifacts_area = artifacts.try_bounding_box();
    let is_below = match (labels_area, artifacts_area) {
        (Some(labels), Some(artifacts)) => artifacts.y > labels.y,
        _ => false,
    };
    assert!(
        is_below,
        "Artifacts is not below Labels: {artifacts_area:?}, {labels_area:?}"
    );

    issues.click();
    expect_off(&issues);
    expect_links(page, true, false, true);
    issues.click();
    pull_requests.click();
    expect_links(page, true, true, false);
    pull_requests.click();
    artifacts.click();
    expect_links(page, false, true, true);
    artifacts.click();
    expect_links(page, true, true, true);
    close_settings(page);
}

#[track_caller]
fn cards_draw_neither(page: &Page) {
    for task in [LABELLED, DONE] {
        let card = card(page, task);
        expect(&card.get_by_test_id("priority-pill")).to_have_count(0);
        expect(&card.get_by_test_id("task-pills")).to_have_count(0);
    }
}

/// A finished task opens the view that only shows. One in To Do opens its form, which has other parts for both.
#[track_caller]
fn window_still_shows_both(page: &Page) {
    card(page, DONE).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    page.get_by_role(&Role::named("tab", "Description")).click();
    expect(&dialog.get_by_test_id("priority-pill")).to_have_accessible_name("Priority: Urgent");
    expect(&dialog.get_by_test_id("task-pills")).to_contain_text("git");
    // A key goes to the terminal of the window, which keeps it. So this one goes to the page itself.
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        }",
    );
    dialog.wait_hidden(3_000);
}

#[track_caller]
fn backlog_still_shows_both(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    let row = page
        .get_by_test_id("backlog-task-row")
        .having_text("Backlog item with pills");
    row.wait_visible(10_000);
    expect(&row.get_by_test_id("priority-pill")).to_have_count(1);
    let labels = row.get_by_test_id("backlog-labels");
    expect(&labels).to_contain_text("bug");
    expect(&labels).to_contain_text("ui");
}

fn crowded_card() {
    let how = Open {
        scale: Some(SCALING),
        ..usual()
    };
    let crowded = include_str!("seeds/card_pill_settings_crowded.js");
    let page = open(&how, false, &[crowded]);
    even_meter(&page);
    all_inside_the_card(&page);
}

#[derive(Deserialize)]
struct Bar {
    left: f64,
    width: f64,
}

/// Each bar and each gap of the meter is a whole number of the screen's own pixels. Else some look thicker than others.
#[track_caller]
fn even_meter(page: &Page) {
    let bars = card(page, LABELLED).locator(r#"[data-testid="priority-meter"] > span"#);
    expect(&bars).not().to_have_count(0);
    let bars = bars.evaluate_all(
        "(all) => all.map((bar) => {
          const { left, width } = bar.getBoundingClientRect();
          return { left, width };
        })",
    );
    let bars: Vec<Bar> = serde_json::from_value(bars).expect("a list of bars");
    assert!(bars.len() > 1, "there is no gap to look at");
    let widths = bars.iter().map(|bar| bar.width);
    let gaps = bars
        .windows(2)
        .map(|pair| pair[1].left - pair[0].left - pair[0].width);
    for length in widths.chain(gaps) {
        let pixels = length * SCALING;
        assert!(pixels > 0.9, "a part of {pixels} pixels is not seen");
        // The browser itself lays out in parts of a 64th of a pixel.
        assert!(
            (pixels - pixels.round()).abs() < 0.05,
            "a part has {pixels} pixels"
        );
    }
}

#[derive(Debug, Deserialize)]
struct Edges {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    width: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Crowded {
    card: Edges,
    title: Edges,
    labels: Vec<Edges>,
    footer: Edges,
    lane: Edges,
    other_lane: Edges,
}

#[track_caller]
fn all_inside_the_card(page: &Page) {
    let crowded = card(page, CROWDED);
    expect(&crowded.get_by_test_id("status-bar")).to_be_visible();
    let measured = crowded.evaluate(
        r#"(card) => {
          const edges = (element) => {
            const { left, right, top, bottom, width } = element.getBoundingClientRect();
            return { left, right, top, bottom, width };
          };
          return {
            card: edges(card),
            title: edges(card.querySelector('[data-card-title-row]')),
            labels: [...card.querySelector('[data-testid="task-pills"]').children].map(edges),
            footer: edges(card.querySelector('[data-testid="status-bar"]')),
            lane: edges(card.closest('[data-swimlane-name]')),
            otherLane: edges(document.querySelector('[data-swimlane-name="Testing"]')),
          };
        }"#,
    );
    let Crowded {
        card,
        title,
        labels,
        footer,
        lane,
        other_lane,
    } = serde_json::from_value(measured).expect("the parts of a card");

    assert_eq!(labels.len(), 20);
    assert!(
        (lane.width - other_lane.width).abs() < 2.0,
        "the card made its column wider: {lane:?}, {other_lane:?}"
    );
    assert!(
        card.right <= lane.right + 1.0,
        "the card leaves its column: {card:?}, {lane:?}"
    );
    for part in [&title, &footer].into_iter().chain(&labels) {
        assert!(part.left >= card.left - 1.0, "{part:?} leaves {card:?}");
        assert!(part.right <= card.right + 1.0, "{part:?} leaves {card:?}");
        assert!(part.bottom <= card.bottom + 1.0, "{part:?} leaves {card:?}");
    }
    // The labels have rows of their own, between the title and the footer.
    let lowest = labels.iter().map(|label| label.bottom);
    let lowest = lowest.fold(f64::NEG_INFINITY, f64::max);
    assert!(
        footer.top >= lowest - 1.0,
        "a label at {lowest} runs into {footer:?}"
    );
    let highest = labels.iter().map(|label| label.top);
    let highest = highest.fold(f64::INFINITY, f64::min);
    assert!(
        title.bottom <= highest + 1.0,
        "a label at {highest} runs into {title:?}"
    );
}

fn no_saved_keys() {
    let page = open(&usual(), true, &[]);
    assert_eq!(saved(&page), json!({}), "the seed left the keys there");
    let card = card(&page, LABELLED);
    let meter = card.locator(r#"[data-card-title-row] > [data-testid="priority-pill"]"#);
    expect(&meter).to_have_count(1);
    expect(&card.get_by_test_id("task-pills")).to_contain_text("ui");

    open_task_tab(&page);
    for setting in [
        "showTaskPriority",
        "showTaskLabels",
        "showTaskArtifacts",
        "showTaskIssues",
        "showTaskPullRequests",
    ] {
        expect_on(&switch(&page, setting));
    }
}
