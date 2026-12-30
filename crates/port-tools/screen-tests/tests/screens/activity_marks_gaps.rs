//! The activity marks beyond the card of the board. Without these, a person who turned animations off keeps paying for marks that
//! spin, or a mark takes another size or color and the row around it jumps.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "turning animations off stops the motion of the marks already on screen, and turning them on starts it",
        animations_setting,
    ),
    (
        "a detached monitor window whose settings arrive late stops the motion of its marks once they do",
        late_settings,
    ),
    (
        "a mark is 12 px in its tip, keeps the card as high when it turns idle, and takes the color of the theme",
        size_and_color,
    ),
]);

/// What a case may take, in milliseconds.
const TIME: u64 = 45_000;
/// One task whose agent works.
const SEED: &str = include_str!("seeds/activity_marks_gaps.js");

#[track_caller]
fn open_with(seeds: &[&str]) -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    open_app(&how, seeds)
}

#[track_caller]
fn open() -> Page {
    set_timeout(TIME);
    let page = open_with(&[SEED]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// Changes a setting and loads it, as the settings do.
#[track_caller]
fn set_config(page: &Page, change: Value) {
    page.evaluate_with(
        "async (change) => {
          await window.electronAPI.config.set(change);
          await window.__zustandStores.config.getState().loadConfig();
        }",
        change,
    );
}

fn animations_setting() {
    let page = open();
    let card =
        page.locator(r#"[data-task-id="task-mark-gap"] [data-mark="agent-working"] .kng-spin"#);
    expect(&card).to_have_css("animation-duration", "1.4s");

    set_config(&page, json!({ "animationsEnabled": false }));
    expect(&card).to_have_css("animation-duration", "0s");
    let durations = || {
        page.locator(".kng-spin, .kng-blink").evaluate_all(
            "(nodes) => [...new Set(nodes.map((node) => getComputedStyle(node).animationDuration))]",
        )
    };
    poll(durations).to_be(json!(["0s"]));

    set_config(&page, json!({ "animationsEnabled": true }));
    expect(&card).to_have_css("animation-duration", "1.4s");
}

fn late_settings() {
    set_timeout(TIME);
    // A window of its own does not draw the name of the app, so nothing waits for that here.
    let page = open_with(&[
        SEED,
        include_str!("seeds/activity_marks_gaps_late_settings.js"),
    ]);
    page.wait_for_function("() => window.__configAsked", (), TIME);
    page.evaluate("() => { window.__releaseConfig(); }");
    expect(&page.get_by_test_id("app-rail-workflows")).to_have_count(0);
    let mark = page
        .locator(r#"[data-mark="agent-working"] .kng-spin"#)
        .first();
    expect(&mark).to_be_visible();
    expect(&mark).to_have_css("animation-duration", "0s");
}

fn size_and_color() {
    let page = open();
    let card = page.locator(r#"[data-task-id="task-mark-gap"]"#).first();
    let card_mark = card.locator("svg[data-mark]");
    expect(&card_mark).to_have_attribute("data-mark", "agent-working");
    let height = || card.try_bounding_box().map_or(0.0, |area| area.height);
    let working_height = height();

    // The app rail in another theme. A line of the drawing is looked at, because the color of the whole svg only repeats that of the
    // button.
    let line = page
        .get_by_test_id("app-rail-workflows")
        .locator("svg[data-mark]")
        .locator("path")
        .first();
    let color = || line.evaluate("(node) => getComputedStyle(node).stroke");
    let before = color();
    set_config(&page, json!({ "theme": "light" }));
    poll(color).until(|color| *color != before);
    // The color eases to the new one, so both are read in one look.
    let follows_button = || {
        line.evaluate(
            "(node) => {
              const button = node.closest('button');
              return button !== null && getComputedStyle(node).stroke === getComputedStyle(button).color;
            }",
        )
    };
    poll(follows_button).to_be(true);

    page.evaluate(
        "() => {
          const reason = { kind: 'idle', since: Date.now() - 120000 };
          window.__mockFireActivity('sess-mark-gap', 'idle', reason, 'proj-mark-gap', 'task-mark-gap');
        }",
    );
    expect(&card_mark).to_have_attribute("data-mark", "agent-idle");
    expect(&card_mark).to_have_css("width", "16px");
    let idle_height = height();
    assert!(
        (idle_height - working_height).abs() < 1.5,
        "the card was {working_height} high and is {idle_height}"
    );
    card_mark.hover();
    let in_the_tip = page
        .get_by_role(&Role::of("tooltip"))
        .locator("svg[data-mark]");
    expect(&in_the_tip).to_have_css("width", "12px");
}
