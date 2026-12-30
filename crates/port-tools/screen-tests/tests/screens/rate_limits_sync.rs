//! The limits belong to the account and not to one agent. So the bar of each task shows the newest number that any agent has told of,
//! with its own agent's limits alone, and never a limit whose time is over.
use serde_json::{Value, json};

use crate::app::{fill, page_now};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, TASK, usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Rate limits cross-session sync > the pill of a stale session shows the fresher snapshot, and its tip has one block per window with its share and reset",
        stale_session,
    ),
    (
        "Rate limits cross-session sync > the pill of a fresh session shows the same snapshot, with a time marker and a fill bar of its width for each window",
        fresh_session,
    ),
    (
        "Rate limits with one reported window > a 7d-only report shows one bar, and a sibling's lapsed 5h window stays out",
        one_window,
    ),
    (
        "Rate limits with one reported window > a lapsed window already in the snapshot is not drawn",
        lapsed_window,
    ),
    (
        "Rate limits with one reported window > another agent's windows in the shared snapshot are not drawn on this agent's pill",
        window_of_another_agent,
    ),
    (
        "Rate limits with one reported window > a session's own stamped windows pick its agent when the task has none of its own",
        own_windows_pick_the_agent,
    ),
]);

const HOUR_SECONDS: i64 = 60 * 60;
const DAY_SECONDS: i64 = 24 * HOUR_SECONDS;

/// The task of the agent whose numbers are the newer ones. The other one is `TASK`.
const FRESH_TASK: &str = "task-fresh";

/// The limit of five hours, with so much of it used and so many seconds left.
fn five_hours(used: u32, resets_in: i64) -> Value {
    json!({
        "id": "five-hour", "label": "5h session", "iconKind": "session", "usedPercentage": used,
        "resetsIn": resets_in, "windowDurationSeconds": 5 * HOUR_SECONDS,
    })
}

fn seven_days(used: u32, resets_in: i64) -> Value {
    json!({
        "id": "seven-day", "label": "7d weekly", "iconKind": "period", "usedPercentage": used,
        "resetsIn": resets_in, "windowDurationSeconds": 7 * DAY_SECONDS,
    })
}

/// A limit of another agent than Claude. It says whose it is.
fn other_agent() -> Value {
    json!({
        "id": "antigravity-quota-gemini-weekly", "label": "gemini-weekly", "iconKind": "period", "usedPercentage": 9,
        "resetsIn": 2 * DAY_SECONDS, "agent": "antigravity",
    })
}

/// The limit of seven days as Claude tells it when more than one agent has limits.
fn seven_days_of_claude() -> Value {
    let mut limit = seven_days(56, 3 * DAY_SECONDS);
    limit["agent"] = json!("claude");
    limit
}

/// The board with both agents, where the newer one and the older one told of these limits.
#[track_caller]
fn launch(fresh: &[Value], stale: &[Value]) -> Page {
    let limits = json!({ "fresh": fresh, "stale": stale }).to_string();
    let usage = usage(&json!({ "id": "claude-sonnet", "displayName": "Claude Sonnet" }));
    OneAgent {
        activity: Some("idle"),
        after: fill(
            include_str!("seeds/rate_limits_sync.js"),
            &[("LIMITS", &limits), ("USAGE", &usage.to_string())],
        ),
        ..OneAgent::default()
    }
    .launch()
}

/// Both agents have the same two limits, which end at the same time. The newer numbers are 73 and 41.
#[track_caller]
fn launch_with_two_limits() -> Page {
    launch(
        &[
            five_hours(73, HOUR_SECONDS),
            seven_days(41, 5 * DAY_SECONDS),
        ],
        &[five_hours(18, HOUR_SECONDS), seven_days(4, 5 * DAY_SECONDS)],
    )
}

/// The newer agent has a limit of seven days alone. The older one still tells of a limit of five hours that ended a minute ago.
#[track_caller]
fn launch_with_one_limit() -> Page {
    launch(
        &[seven_days(56, 3 * DAY_SECONDS)],
        &[five_hours(57, -60), seven_days(50, 3 * DAY_SECONDS)],
    )
}

/// Puts limits into the store itself, past the part that joins what the agents say. So only the bar is left to leave one out.
#[track_caller]
fn store_limits(page: &Page, session: &str, limits: &[Value]) {
    let now = page_now();
    page.evaluate_with(
        "({ limits, capturedAt, sourceSessionId }) => {
          const now = Math.floor(capturedAt / 1000);
          const rateLimits = limits.map(({ resetsIn, ...limit }) => ({ ...limit, resetsAt: now + resetsIn }));
          window.__zustandStores.session.setState({ latestRateLimits: { rateLimits, capturedAt, sourceSessionId } });
        }",
        json!({ "limits": limits, "capturedAt": now, "sourceSessionId": session }),
    );
}

#[track_caller]
fn open_pill(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(15_000);
    let bar = dialog.locator(r#"[data-testid="usage-bar"].min-h-8"#);
    expect(&bar).timeout(10_000).to_be_visible();
    bar.get_by_test_id("rate-limits-pill")
}

#[track_caller]
fn close_task(page: &Page) {
    page.get_by_test_id("task-detail-close").click();
    page.get_by_test_id("task-detail-dialog").wait_hidden(3_000);
}

/// The colored part of each limit.
fn fills(pill: &Locator) -> Locator {
    pill.locator("span.block.h-full.rounded-full")
}

fn markers(pill: &Locator) -> Locator {
    pill.get_by_test_id("rate-limit-time-marker")
}

/// One value of the style that the app wrote onto the element.
#[track_caller]
fn style(element: &Locator, name: &str) -> String {
    let value = element.evaluate_with("(element, name) => element.style[name]", name);
    value.as_str().expect("a text").to_owned()
}

/// How far from the left the mark of the time stands, in percent.
#[track_caller]
fn left_of(marker: &Locator) -> f64 {
    let left = style(marker, "left");
    let percent = left.strip_suffix('%').expect("a share of the bar");
    percent.parse().expect("a number")
}

#[track_caller]
fn description(pill: &Locator) -> String {
    pill.get_attribute("aria-description")
        .expect("a text for screen readers")
}

fn stale_session() {
    let page = launch_with_two_limits();
    // Its own numbers are 18 and 4.
    let pill = open_pill(&page, TASK);
    expect(&pill).to_be_visible();
    expect(&pill).to_contain_text("73%");
    expect(&pill).to_contain_text("41%");
    expect(&pill).not().to_contain_text("18%");
    expect(&pill).not().to_contain_text("4%");

    expect(&pill).not().to_have_some_attribute("title");
    // Somebody who hears the page gets it all without the mouse.
    expect(&pill).to_have_accessible_description(pattern(
        r"5h session 73%\. Resets in .*7d weekly 41%\. Resets [A-Z]",
        "",
    ));

    pill.hover();
    let tip = page.get_by_test_id("rate-limits-tip");
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("data-shape", "rich");
    expect(&tip.locator(r#"[data-tooltip-part="header"]"#)).to_have_text("Rate limits");

    let windows = tip.get_by_test_id("rate-limits-tip-window");
    expect(&windows).to_have_count(2);
    let (five_hours, seven_days) = (windows.nth(0), windows.nth(1));
    expect(&five_hours).to_contain_text("5h session");
    expect(&five_hours).to_contain_text("73%");
    // A time within the hour counts down, and one days away is a date.
    expect(&five_hours).to_contain_text(pattern(r"Resets in \d", ""));
    expect(&seven_days).to_contain_text("7d weekly");
    expect(&seven_days).to_contain_text("41%");
    expect(&seven_days)
        .to_contain_text(pattern(r"Resets [A-Z][a-z]{2} \d{1,2}, \d{1,2}:\d{2}", ""));

    // It says when, and not which agent it was, because the numbers are those of the account.
    expect(&tip.get_by_test_id("rate-limits-tip-updated"))
        .to_have_text(pattern(r"^Updated (just now|\d+ minutes? ago)$", ""));
    expect(&tip).not().to_contain_text("via");

    page.mouse_move(0.0, 0.0);
    expect(&tip).to_have_count(0);
    close_task(&page);
}

fn fresh_session() {
    let page = launch_with_two_limits();
    let pill = open_pill(&page, FRESH_TASK);
    expect(&pill).to_be_visible();
    expect(&pill).to_contain_text("73%");
    expect(&pill).to_contain_text("41%");

    // An hour is left of five, so about 80 percent have gone. Of the seven days about 28.6 have.
    let markers = markers(&pill);
    expect(&markers).to_have_count(2);
    let left = left_of(&markers.nth(0));
    assert!(left > 75.0, "{left}");
    assert!(left < 85.0, "{left}");
    let left = left_of(&markers.nth(1));
    assert!(left > 23.0, "{left}");
    assert!(left < 34.0, "{left}");

    // These grow by their width and not by a scale, because a small number has to stay two pixels wide.
    let fills = fills(&pill);
    expect(&fills).to_have_count(2);
    assert_eq!(style(&fills.nth(0), "width"), "73%");
    assert_eq!(style(&fills.nth(0), "transform"), "");
    assert_eq!(style(&fills.nth(0), "minWidth"), "2px");
    assert_eq!(style(&fills.nth(1), "width"), "41%");
    assert_eq!(style(&fills.nth(1), "transform"), "");
    close_task(&page);
}

fn one_window() {
    let page = launch_with_one_limit();
    let pill = open_pill(&page, FRESH_TASK);
    expect(&pill).to_be_visible();
    expect(&fills(&pill)).to_have_count(1);
    assert_eq!(style(&fills(&pill).first(), "width"), "56%");
    expect(&markers(&pill)).to_have_count(1);
    expect(&pill).to_contain_text("56%");
    expect(&pill).not().to_contain_text("57%");

    expect(&pill).to_have_accessible_description(pattern(r"^7d weekly 56%\. Resets ", ""));
    let description = description(&pill);
    assert!(!description.contains("5h session"), "{description}");

    pill.hover();
    let tip = page.get_by_test_id("rate-limits-tip");
    expect(&tip).to_be_visible();
    let windows = tip.get_by_test_id("rate-limits-tip-window");
    expect(&windows).to_have_count(1);
    expect(&windows.first()).to_contain_text("7d weekly");
}

fn lapsed_window() {
    let page = launch_with_one_limit();
    store_limits(
        &page,
        "session-one",
        &[five_hours(57, -60), seven_days(56, 3 * DAY_SECONDS)],
    );
    let pill = open_pill(&page, FRESH_TASK);
    expect(&pill).to_be_visible();
    expect(&fills(&pill)).to_have_count(1);
    expect(&pill).to_contain_text("56%");
    expect(&pill).not().to_contain_text("57%");
}

fn window_of_another_agent() {
    let page = launch_with_one_limit();
    store_limits(
        &page,
        "session-fresh",
        &[seven_days_of_claude(), other_agent()],
    );
    let pill = open_pill(&page, FRESH_TASK);
    expect(&pill).to_be_visible();
    expect(&fills(&pill)).to_have_count(1);
    expect(&pill).to_have_accessible_description(pattern(r"^7d weekly 56%\. Resets ", ""));
    let description = description(&pill);
    assert!(!description.contains("gemini-weekly"), "{description}");
}

/// Both tasks have the agent of the project. The newer session tells of the limit of another agent, so its bar shows that one, and not
/// the one of Claude from the older session.
fn own_windows_pick_the_agent() {
    let page = launch(&[other_agent()], &[seven_days_of_claude()]);
    let pill = open_pill(&page, FRESH_TASK);
    expect(&pill).to_be_visible();
    expect(&fills(&pill)).to_have_count(1);
    expect(&pill).to_have_accessible_description(pattern("gemini-weekly", ""));
    let description = description(&pill);
    assert!(!description.contains("7d weekly"), "{description}");
}
