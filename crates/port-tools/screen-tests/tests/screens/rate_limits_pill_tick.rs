//! The limits of an account in the bar of a task that stays open. Every half minute a limit whose time is over leaves it, and the mark
//! of the time that has gone moves on, also when no agent says anything new.
use serde_json::{Value, json};

use crate::app::{WINDOW, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, TASK, usage};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Rate limits pill tick > a window that is open when the pill mounts leaves it on the next tick after its reset",
        one_window_goes,
    ),
    (
        "Rate limits pill tick > the pill leaves the bar once its last open window has lapsed",
        last_window_goes,
    ),
    (
        "Rate limits pill tick > the time marker moves right on the tick by the share of the window that passed",
        marker_moves,
    ),
]);

/// How often the bar looks at the time.
const PILL_TICK_MS: i64 = 30_000;
const HOUR_SECONDS: i64 = 60 * 60;
const DAY_SECONDS: i64 = 24 * HOUR_SECONDS;

/// The limit of five hours, which ends so many seconds after the page begins to load.
fn five_hours(resets_in: i64) -> Value {
    json!({
        "id": "five-hour", "label": "5h session", "iconKind": "session", "usedPercentage": 73,
        "resetsIn": resets_in, "windowDurationSeconds": 5 * HOUR_SECONDS,
    })
}

fn seven_days(resets_in: i64) -> Value {
    json!({
        "id": "seven-day", "label": "7d weekly", "iconKind": "period", "usedPercentage": 41,
        "resetsIn": resets_in, "windowDurationSeconds": 7 * DAY_SECONDS,
    })
}

/// Opens the app with a clock and one agent that has told of these limits, and then the task. The task has to be open before the time
/// moves, because one that opens later reads the new time as it comes.
#[track_caller]
fn open_pill(limits: &[Value]) -> (Page, Locator) {
    let usage = usage(&json!({ "id": "claude-sonnet", "displayName": "Claude Sonnet" }));
    // The time is read once, so that a limit ends at the same moment however often the app asks.
    let answer = format!(
        "{{
          const now = Math.floor(Date.now() / 1000);
          const rateLimits = {limits}.map(({{ resetsIn, ...limit }}) => ({{ ...limit, resetsAt: now + resetsIn }}));
          window.electronAPI.sessions.getUsage = async () => ({{ 'session-one': {{ ...{usage}, rateLimits }} }});
        }}",
        limits = json!(limits),
    );
    let seed = OneAgent {
        activity: Some("idle"),
        ..OneAgent::default()
    }
    .seed();
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[&seed, &answer]);
    page.install_clock(None);
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);

    page.locator(&format!(r#"[data-task-id="{TASK}"]"#))
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(15_000);
    let bar = dialog.locator(r#"[data-testid="usage-bar"].min-h-8"#);
    expect(&bar).timeout(10_000).to_be_visible();
    let pill = bar.get_by_test_id("rate-limits-pill");
    (page, pill)
}

/// The colored part of each limit.
fn fills(pill: &Locator) -> Locator {
    pill.locator("span.block.h-full.rounded-full")
}

fn markers(pill: &Locator) -> Locator {
    pill.get_by_test_id("rate-limit-time-marker")
}

/// How many limits the store holds. Only news of an agent changes that, and the time does not.
#[track_caller]
fn stored_limits(page: &Page) -> usize {
    page.read(
        "() => window.__zustandStores.session.getState().latestRateLimits?.rateLimits.length ?? 0",
        Value::Null,
    )
}

fn one_window_goes() {
    // Two minutes are enough for a slow start, and a jump of a few minutes is past them.
    let (page, pill) = open_pill(&[five_hours(120), seven_days(5 * DAY_SECONDS)]);
    expect(&fills(&pill)).to_have_count(2);
    expect(&pill).to_contain_text("73%");
    expect(&pill).to_contain_text("41%");
    assert_eq!(stored_limits(&page), 2);

    page.fast_forward(5 * PILL_TICK_MS);

    expect(&fills(&pill)).to_have_count(1);
    expect(&pill).to_contain_text("41%");
    expect(&pill).not().to_contain_text("73%");
    let width = fills(&pill).first().evaluate("(fill) => fill.style.width");
    assert_eq!(width, "41%");
    expect(&markers(&pill)).to_have_count(1);
    let description = pill
        .get_attribute("aria-description")
        .expect("a text for screen readers");
    assert!(description.contains("7d weekly"), "{description}");
    assert!(!description.contains("5h session"), "{description}");

    // The store holds both still, so it was the bar that left one out.
    assert_eq!(stored_limits(&page), 2);
}

fn last_window_goes() {
    let (page, pill) = open_pill(&[five_hours(120), seven_days(180)]);
    expect(&fills(&pill)).to_have_count(2);

    page.fast_forward(8 * PILL_TICK_MS);

    expect(&page.get_by_test_id("rate-limits-pill")).to_have_count(0);
    assert_eq!(stored_limits(&page), 2);
}

fn marker_moves() {
    // An hour is left of five, so about 80 percent have gone.
    let (page, pill) = open_pill(&[five_hours(HOUR_SECONDS)]);
    let marker = markers(&pill);
    expect(&marker).to_have_count(1);
    let read_left = || {
        let left = marker.evaluate("(marker) => parseFloat(marker.style.left)");
        left.as_f64().expect("a share of the bar")
    };
    let before = read_left();
    assert!(before > 75.0, "{before}");
    assert!(before < 85.0, "{before}");

    // A minute of 300 is a third of a percent. The clock also goes on by itself meanwhile.
    page.fast_forward(2 * PILL_TICK_MS);
    poll(|| read_left() - before).until(|moved| *moved > 0.2);
    let moved = read_left() - before;
    assert!(moved < 0.6, "it moved by {moved}");
    expect(&fills(&pill)).to_have_count(1);
}
