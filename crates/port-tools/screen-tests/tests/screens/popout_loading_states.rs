//! What a window of its own shows while its first read is out.
//!
//! One spinner comes after a short wait, and no grey stand-in for what is not there yet. The statistics keep all their tiles in place and let
//! them pulse, and they ask once, for the range and the project they will show.
//!
//! Each case holds one read back, and reads what the page ever showed. So it does not depend on how fast the computer is.
use serde_json::{Value, json};

use crate::app::{fill, open_app_after, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "the Workflows window draws no toolbar over a list not yet read, and its spinner arrives after the wait",
        workflows_wait,
    ),
    (
        "a Workflows window whose first read failed says so with Retry, and Retry brings the spinner back, then the list",
        workflows_retry,
    ),
    (
        "the Knowledge Graph window names the read, draws no pulsing bar, and lets the notice go",
        graph_notice,
    ),
    (
        "the Usage window pulses its tiles in place while the read is out, and lands without a value pulse",
        usage_tiles,
    ),
    (
        "the Usage window sends one first read, for the saved range and the current project",
        usage_first_read,
    ),
]);

const SEED: &str = include_str!("seeds/popout_loading_states.js");
/// Writes down what the page ever showed, in `__domRecord`.
const RECORDER: &str = include_str!("seeds/popout_loading_states_recorder.js");
/// One workflow, and a list that fails, waits or answers, as the case says.
const WORKFLOWS: &str = include_str!("seeds/popout_loading_states_workflows.js");
const PROJECT: &str = "popout-loading-project";

/// Lets each call of a method wait. `__release()` answers the last one.
const HOLD: &str = "(() => {
  const api = window.electronAPI.${API};
  const read = api.${METHOD}.bind(api);
  window.__release = null;
  api.${METHOD} = (...given) => new Promise((resolve) => {
    window.__release = () => resolve(read(...given));
  });
})();";

/// Lets the next read of the statistics wait, and any later one after `__holdNextStats()`.
const HOLD_STATISTICS: &str = "(() => {
  const usage = window.electronAPI.usage;
  window.__holdNextStats = () => {
    window.__release = null;
    usage.__dashboardStatsFixture = (...given) => new Promise((resolve) => {
      window.__release = () => {
        usage.__dashboardStatsFixture = null;
        resolve(usage.getDashboardStats(...given));
      };
    });
  };
  window.__holdNextStats();
})();";

const TILES: [&str; 11] = [
    "kpi-tokens",
    "kpi-cost",
    "kpi-burn-rate",
    "kpi-sessions",
    "kpi-tool-calls",
    "kpi-lines",
    "kpi-files",
    "kpi-cache",
    "kpi-subagents",
    "kpi-compactions",
    "kpi-avg-session",
];

/// Opens a page as the window of this kind.
#[track_caller]
fn launch(kind: &str, params: &Value, config: &Value, scripts: &[&str]) -> Page {
    let how = Open {
        size: Some((1600, 950)),
        ..Open::default()
    };
    let project = fill(
        SEED,
        &[("PROJECT", PROJECT), ("CONFIG", &config.to_string())],
    );
    let window = json!({ "kind": kind, "params": params });
    let window = format!("window.electronAPI.popOut.descriptor = {window};");
    let mut seeds = vec![project.as_str()];
    seeds.extend(scripts);
    seeds.push(&window);
    open_app_after(&how, &[RECORDER], &seeds)
}

#[track_caller]
fn launch_workflows(mode: &str, scripts: &[&str]) -> Page {
    let workflows = fill(WORKFLOWS, &[("PROJECT", PROJECT), ("MODE", mode)]);
    let mut seeds = vec![workflows.as_str()];
    seeds.extend(scripts);
    launch(
        "workflows",
        &json!({ "homeProjectId": PROJECT }),
        &json!({}),
        &seeds,
    )
}

#[track_caller]
fn ever_shown(page: &Page) -> Value {
    page.evaluate("() => window.__domRecord")
}

/// Answers the read that waits.
#[track_caller]
fn release(page: &Page) {
    page.evaluate("() => { window.__release(); }");
}

#[track_caller]
fn expect_a_read_waits(page: &Page) {
    poll(|| page.evaluate("() => typeof window.__release")).to_be("function");
}

#[track_caller]
fn set_mode(page: &Page, mode: &str) {
    page.evaluate_with("(mode) => { window.__workflowsMode = mode; }", mode);
}

/// Where the buttons for the range begin. That moves when the switch beside them comes or goes.
#[track_caller]
fn left_of_ranges(page: &Page) -> f64 {
    page.get_by_test_id("stats-period-group")
        .try_bounding_box()
        .filter(|area| area.width != 0.0)
        .expect("the buttons for the range are laid out")
        .x
}

#[track_caller]
fn height_of_strip(page: &Page) -> f64 {
    page.get_by_test_id("kpi-compact-strip")
        .try_bounding_box()
        .map_or(0.0, |area| area.height)
}

fn workflows_wait() {
    set_timeout(30_000);
    let hold = fill(HOLD, &[("API", "workflows"), ("METHOD", "listAll")]);
    let page = launch_workflows("pass", &[&hold]);
    let loading = page.get_by_test_id("workflows-loading");
    let toolbar = page.get_by_test_id("workflows-toolbar");

    // The read is out.
    expect(&page.get_by_test_id("workflows-list"))
        .timeout(15_000)
        .to_be_visible();
    expect(&loading).to_have_attribute("aria-busy", "true");
    expect(&toolbar).to_have_count(0);
    expect(&page.get_by_test_id("workflows-column-headers")).to_have_count(0);
    // The spinner comes later than the place where it stands.
    expect(&loading.locator("svg.animate-spin")).to_be_visible();
    let shown = ever_shown(&page);
    assert_eq!(shown["spinnerLessWrapper"]["workflows-loading"], true);
    assert_eq!(shown["spinnerInsideWrapper"]["workflows-loading"], true);

    // The answer is there.
    release(&page);
    expect(&toolbar).to_be_visible();
    expect(&loading).to_have_count(0);
}

fn workflows_retry() {
    set_timeout(30_000);
    let page = launch_workflows("fail", &[]);
    let failed = page.get_by_test_id("workflows-load-failed");
    let retry = page.get_by_test_id("workflows-load-retry");
    let loading = page.get_by_test_id("workflows-loading");
    let toolbar = page.get_by_test_id("workflows-toolbar");

    // It failed, and stays that way.
    expect(&failed).timeout(15_000).to_be_visible();
    expect(&retry).to_be_visible();
    settle_frames(&page, 10);
    expect(&failed).to_be_visible();
    expect(&toolbar).to_have_count(0);
    expect(&page.get_by_test_id("workflows-column-headers")).to_have_count(0);
    expect(&loading).to_have_count(0);

    // The second read is out.
    set_mode(&page, "hold");
    retry.click();
    expect(&loading).to_have_attribute("aria-busy", "true");
    expect(&failed).to_have_count(0);
    expect(&toolbar).to_have_count(0);
    poll(|| page.read::<u32>("() => window.__workflowsHeld.length", Value::Null))
        .until(|waiting| *waiting > 0);

    // It is answered.
    set_mode(&page, "pass");
    page.evaluate("() => { window.__releaseWorkflows(); }");
    expect(&toolbar).to_be_visible();
    expect(&loading).to_have_count(0);
    expect(&failed).to_have_count(0);
}

fn graph_notice() {
    set_timeout(30_000);
    let hold = fill(
        HOLD,
        &[("API", "knowledgeGraph"), ("METHOD", "graphSnapshot")],
    );
    let config = json!({ "knowledgeGraph": { "enabled": true } });
    let page = launch("knowledge-graph", &json!({}), &config, &[&hold]);
    let notice = page.get_by_test_id("knowledge-graph-reading");
    expect(&notice).timeout(15_000).to_be_visible();
    expect(&notice).to_contain_text("Reading the index");
    expect(&notice).to_contain_text("Loading what this project has indexed.");
    assert_eq!(ever_shown(&page)["sawPulsingBar"], false);

    expect_a_read_waits(&page);
    release(&page);
    expect(&notice).to_have_count(0);
}

fn usage_tiles() {
    set_timeout(30_000);
    let page = launch("stats", &json!({}), &json!({}), &[HOLD_STATISTICS]);
    let cost = page.get_by_test_id("kpi-cost");
    let switch = page.get_by_test_id("stats-metric-group");
    let place_of_switch = page.get_by_test_id("stats-metric-loading");

    // The read is out. Whether there is a cost is not known yet, so the place of the switch pulses.
    expect(&page.get_by_test_id("kpi-compact-strip"))
        .timeout(15_000)
        .to_be_visible();
    expect(&place_of_switch).to_be_visible();
    expect(&switch).to_have_count(0);
    let held_left = left_of_ranges(&page);
    for tile in TILES {
        expect(&page.get_by_test_id(tile)).to_have_attribute("aria-busy", "true");
        expect(&page.get_by_test_id(&format!("{tile}-value"))).to_have_text("");
    }
    expect(&page.get_by_test_id("background-card-loading")).to_be_visible();
    expect(&page.get_by_test_id("background-card-empty")).to_have_count(0);
    let charts = page.get_by_test_id("chart-card-loading");
    assert!(charts.count() > 0);
    expect(&charts.locator("svg")).to_have_count(0);
    let held_height = height_of_strip(&page);
    assert!(held_height > 0.0);

    // The figures come, and none of them pulses as if it had changed. All stays where it was.
    expect_a_read_waits(&page);
    release(&page);
    expect(&page.get_by_test_id("kpi-cost-value")).to_contain_text("$");
    for tile in TILES {
        expect(&page.get_by_test_id(tile))
            .not()
            .to_have_attribute("aria-busy", "true");
    }
    expect(&page.get_by_test_id("background-card-loading")).to_have_count(0);
    settle_frames(&page, 10);
    assert_eq!(ever_shown(&page)["sawValueUpdateClass"], false);
    assert!((height_of_strip(&page) - held_height).abs() <= 3.0);
    expect(&switch).to_be_visible();
    expect(&place_of_switch).to_have_count(0);
    assert!((left_of_ranges(&page) - held_left).abs() <= 3.0);

    // Another range is read. The switch stays, so the buttons do not move away under the mouse.
    let landed_left = left_of_ranges(&page);
    page.evaluate("() => { window.__holdNextStats(); }");
    page.get_by_test_id("stats-period-group")
        .get_by_role(&Role::named("button", "This Week"))
        .click();
    expect(&cost).to_have_attribute("aria-busy", "true");
    expect(&switch).to_be_visible();
    expect(&place_of_switch).to_have_count(0);
    assert!((left_of_ranges(&page) - landed_left).abs() <= 3.0);
    expect_a_read_waits(&page);
    release(&page);
    expect(&cost).not().to_have_attribute("aria-busy", "true");
    expect(&switch).to_be_visible();
}

/// The read for all projects is the slowest there is. A window that sent it first would make the one it needs wait.
fn usage_first_read() {
    set_timeout(30_000);
    let config = json!({ "usageStatsPeriod": "week", "usageStatsScope": "project" });
    let page = launch("stats", &json!({}), &config, &[]);
    expect(&page.get_by_test_id("kpi-cost-value"))
        .timeout(15_000)
        .to_contain_text("$");
    settle_frames(&page, 10);
    let asked = page.evaluate(
        "() => window.electronAPI.usage.__getDashboardStatsCalls
          .map((call) => ({ scope: call.scope, period: call.period }))",
    );
    assert_eq!(
        asked,
        json!([{ "scope": { "kind": "project", "projectId": PROJECT }, "period": "week" }])
    );
}
