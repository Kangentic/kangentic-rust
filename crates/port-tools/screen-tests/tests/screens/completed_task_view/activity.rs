//! A task of which the app noted when an agent was active and when it waited. The strip, the route and the runs tell the two apart, and
//! the route has a line with a band for each stretch of time.
use serde_json::{Value, json};

use super::report::{
    ISOLATED, MAIN, at, conversation, executing, first_run, full_report, minutes, passed, planning,
    review, run, split, stay, with,
};
use super::{App, METRICS, STATUS, reported, reported_in_utc};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::steps::set_timeout;

const PLANNING: &str = "lane-planning";
const EXECUTING: &str = "lane-executing";
const NO_ACTIVITY: &str = "Runtime: no activity was recorded for this run";

/// A stretch of time in which the agent was `active`, or waited for the user (`waiting`) or for an approval (`approval`).
fn band(kind: &str, started: &str, duration: u64, lane: &str) -> Value {
    json!({ "kind": kind, "startedAt": at(started), "durationMs": duration, "swimlaneId": lane })
}

/// All that was noted, with the times in milliseconds.
fn activity(active: u64, waiting: u64, approval: u64, bands: &[Value]) -> Value {
    json!({ "activeMs": active, "waitingMs": waiting, "approvalMs": approval, "bands": bands })
}

/// A stay or a column of which nothing was noted.
fn unknown(part: Value) -> Value {
    split(part, None)
}

/// The full report with what was noted: 78 minutes active and 8 waiting, of 1 hour 59 minutes. Nothing was noted in the first run.
fn noted_report() -> Value {
    let bands = [
        band("active", "03:04", minutes(16), PLANNING),
        band("approval", "03:20", minutes(4), PLANNING),
        band("active", "03:24", minutes(46), EXECUTING),
        band("waiting", "04:10", minutes(4), EXECUTING),
        band("active", "04:14", minutes(16), "lane-review"),
    ];
    let noted = activity(minutes(78), minutes(8), minutes(4), &bands);
    let mut report = with(full_report(), json!({ "activity": noted }));
    for (place, active, waiting) in [(0, 16, 4), (1, 46, 4), (2, 16, 0)] {
        let column = &mut report["route"][place];
        *column = split(column.take(), Some((minutes(active), minutes(waiting))));
        for stay in column["visits"].as_array_mut().into_iter().flatten() {
            *stay = unknown(stay.take());
        }
    }
    let long = Some((minutes(62), minutes(8)));
    let short = Some((minutes(16), 0));
    for (place, run, times) in [(0, 0, None), (0, 1, long), (1, 0, short)] {
        let run = &mut report["conversations"][place]["runs"][run];
        *run = split(run.take(), times);
    }
    let runs = &mut report["totals"]["runs"];
    *runs = split(runs.take(), Some((minutes(78), minutes(8))));
    report
}

/// The core counts 50 minutes active and 40 waiting in one hour, as with two sessions at once.
fn overfull_report() -> Value {
    let bands = [
        band("active", "12:00", minutes(30), PLANNING),
        band("waiting", "12:30", minutes(30), PLANNING),
    ];
    let stay = unknown(stay("12:00", minutes(60)));
    with(
        full_report(),
        json!({
            "startedAt": at("12:00"),
            "endedAt": at("13:00"),
            "route": [unknown(passed(planning(), minutes(60), &[stay]))],
            "activity": activity(minutes(50), minutes(40), 0, &bands),
        }),
    )
}

/// The route with its line.
struct Route {
    card: Locator,
    line: Locator,
    /// Where the mouse is on the line, with the tip.
    pointer: Locator,
}

impl App {
    fn route(&self) -> Route {
        let card = self.get_by_test_id("completed-route");
        let line = card.get_by_test_id("route-timeline-lane");
        let pointer = line.get_by_test_id("route-timeline-hover");
        Route {
            card,
            line,
            pointer,
        }
    }

    /// How long the agent was active in each run.
    fn active_cells(&self) -> Locator {
        self.runs().get_by_test_id("completed-run-active")
    }

    /// Waits until the text of a figure of the strip is right.
    #[track_caller]
    fn until_metric(&self, name: &str, is_right: impl Fn(&str) -> bool) {
        let metric = self.metric(name);
        poll(|| metric.inner_text()).until(|text| is_right(text));
    }
}

impl Route {
    fn bands(&self, kind: &str) -> Locator {
        self.line.locator(&format!(
            r#"[data-testid="route-timeline-band"][data-kind="{kind}"]"#
        ))
    }

    fn legend(&self, name: &str) -> Locator {
        self.card.get_by_test_id(&format!("route-legend-{name}"))
    }

    fn stays(&self) -> Locator {
        self.card.get_by_test_id("route-visit")
    }

    /// The two times below the line.
    fn ends(&self) -> Locator {
        self.card
            .locator(r#"[data-testid="route-timeline"] > div"#)
            .last()
            .locator("span")
    }

    /// Moves the mouse to the middle of a band. One tip belongs to the whole line and says what is below the mouse.
    #[track_caller]
    fn point_at(&self, kind: &str, place: usize) {
        let area = self.bands(kind).nth(place).bounding_box();
        assert!(area.width > 0.0);
        let (x, y) = area.middle();
        self.line.page().mouse_move(x, y);
    }

    #[track_caller]
    fn expect_tip(&self, wanted: &str) {
        expect(&self.pointer).to_have_accessible_description(pattern(wanted, ""));
    }
}

/// Whether the text ends with this word, and not with a longer one that ends so.
fn ends_with_word(text: &str, word: &str) -> bool {
    let before = text.strip_suffix(word);
    before.is_some_and(|before| {
        !before.ends_with(|letter: char| letter.is_ascii_alphanumeric() || letter == '_')
    })
}

pub fn active_and_waiting() {
    set_timeout(45_000);
    let app = reported(noted_report()).open();
    // Both in place of the runtime.
    expect(&app.metric("agent-runtime")).to_have_count(0);
    expect(&app.metric("active")).to_contain_text("1h 18m");
    expect(&app.metric("waiting")).to_contain_text("8m");
    expect(&app.metric("active"))
        .to_have_accessible_description(pattern("out of 1h 26m with an agent running", ""));
    expect(&app.metric("waiting"))
        .to_have_accessible_description(pattern("8m waiting on you, 4m of it on an approval", ""));

    let route = app.route();
    expect(&route.line).to_be_visible();
    for kind in ["active", "approval", "waiting", "none"] {
        expect(&route.bands(kind).first()).to_be_attached();
    }
    // What is left of 1h 59m had no agent.
    expect(&route.legend("active")).to_contain_text("1h 18m");
    expect(&route.legend("waiting")).to_contain_text("8m");
    expect(&route.legend("no-agent")).to_contain_text("33m");
    expect(&route.line).to_have_attribute("aria-label", pattern("active 1h 18m", "i"));
    expect(&app.pill_of("Planning"))
        .to_have_accessible_description(pattern("Active 16m, waiting 4m", ""));

    // A little way in is the first band of Planning.
    let area = route.line.bounding_box();
    assert!(area.width > 0.0);
    let (_, middle) = area.middle();
    app.page.mouse_move(area.x + area.width * 0.05, middle);
    route.expect_tip("^Planning, .*: active, 16m$");
    app.page.mouse_move(0.0, 0.0);
    expect(&route.pointer).to_have_count(0);

    app.open_usage();
    let runs = app.runs();
    let head = runs.locator("thead");
    expect(&head).to_contain_text("Active");
    expect(&head).to_contain_text("Waiting");
    expect(&head).not().to_contain_text("Runtime");
    // Nothing was noted in the first run, so its runtime stands there.
    let active = app.active_cells();
    expect(&active).to_have_texts(&["12m 2s", "1h 2m", "16m"]);
    expect(&active.first().locator("span")).to_have_accessible_description(NO_ACTIVITY);
    expect(&runs.get_by_test_id("completed-run-waiting")).to_have_texts(&["-", "8m", "0s"]);
    // The total is that of the task, as in the strip, and not the sum of the rows.
    expect(&runs.get_by_test_id("completed-runs-total-active")).to_have_text("1h 18m");
    expect(&runs.get_by_test_id("completed-runs-total-waiting")).to_have_text("8m");

    // Last, because it makes the page smaller.
    app.tab("Summary").click();
    app.narrow();
    for name in ["elapsed", "active", "waiting", "changes", "cost"] {
        expect(&app.metric(name)).to_be_visible();
    }
    app.expect_inside_the_strip(METRICS);
    app.expect_inside_the_strip(STATUS);
}

pub fn three_days() {
    set_timeout(45_000);
    // Two short stretches of work with five hours of waiting between them, then 20 minutes of waiting and an approval, and no agent for
    // the days until the task was done.
    let bands = [
        band("active", "12:00", minutes(30), PLANNING),
        band("waiting", "12:30", minutes(300), PLANNING),
        band("active", "17:30", minutes(30), EXECUTING),
        band("waiting", "18:00", minutes(20), EXECUTING),
        band("approval", "18:20", minutes(10), EXECUTING),
        band("active", "18:30", minutes(20), EXECUTING),
    ];
    let in_planning = unknown(stay("12:00", minutes(30)));
    let in_executing = unknown(stay("17:30", minutes(90)));
    let report = with(
        full_report(),
        json!({
            "startedAt": at("12:00"),
            "endedAt": "2026-10-16T12:00:00.000Z",
            "route": [
                unknown(passed(planning(), minutes(30), &[in_planning])),
                unknown(passed(executing(), minutes(90), &[in_executing])),
            ],
            "activity": activity(minutes(80), minutes(320), minutes(10), &bands),
        }),
    );
    let app = reported_in_utc(report).open();
    let route = app.route();
    expect(&route.line).to_be_visible();

    // The two long stretches are folded, and say how long they really were.
    let folds = route.line.get_by_test_id("route-timeline-fold");
    expect(&folds).to_have_count(2);
    expect(&folds.nth(0)).to_have_text("5h");
    expect(&folds.nth(1)).to_have_text("2d 17h");
    route.point_at("waiting", 0);
    // Before PM is a narrow space that does not break, so the patterns take any space.
    route
        .expect_tip(r"^Waited 5h on you, Oct 13, 2026, 12:30:00\sPM to Oct 13, 2026, 5:30:00\sPM$");
    route.point_at("none", 0);
    route.expect_tip(
        r"^No agent for 2d 17h, Oct 13, 2026, 6:50:00\sPM to Oct 16, 2026, 12:00:00\sPM$",
    );

    route.point_at("waiting", 1);
    route.expect_tip(r"^Executing, Oct 13(, \d{4})?, 6:00\sPM: waiting on you, 20m$");
    route.point_at("approval", 0);
    route.expect_tip(r"^Executing, Oct 13(, \d{4})?, 6:20\sPM: waiting on an approval, 10m$");
    route.point_at("active", 0);
    route.expect_tip(r"^Planning, Oct 13(, \d{4})?, 12:00\sPM: active, 30m$");

    let ends = route.ends();
    expect(&ends).to_have_count(2);
    expect(&ends.nth(0)).to_have_text(pattern(r"^Oct 13(, \d{4})?, 12:00\sPM$", ""));
    expect(&ends.nth(1)).to_have_text(pattern(r"^Oct 16(, \d{4})?, 12:00\sPM$", ""));
}

pub fn one_hour() {
    set_timeout(45_000);
    let app = reported_in_utc(overfull_report()).open();
    let route = app.route();
    expect(&route.line).to_be_visible();

    // All on one day, so the date is left out.
    let ends = route.ends();
    expect(&ends).to_have_count(2);
    expect(&ends.nth(0)).to_have_text(pattern(r"^12:00\sPM$", ""));
    expect(&ends.nth(1)).to_have_text(pattern(r"^1:00\sPM$", ""));

    expect(&route.legend("active")).to_contain_text("Active 50m");
    expect(&route.legend("waiting")).to_contain_text("Waiting 40m");
    expect(&route.legend("no-agent")).to_have_text("No agent 0s");
    let name = "Timeline: active 50m, waiting 40m, no agent 0s";
    expect(&route.line).to_have_attribute("aria-label", name);

    expect(&route.line).to_have_attribute("role", "group");
    expect(&route.line)
        .not()
        .to_have_attribute("tabindex", pattern(".*", ""));
}

pub fn no_end() {
    let report = with(overfull_report(), json!({ "endedAt": null }));
    let app = reported_in_utc(report).open();
    let route = app.route();
    // Nobody knows how long the task took, so nothing is left over for "No agent".
    expect(&route.legend("active")).to_contain_text("Active 50m");
    expect(&route.legend("no-agent")).to_have_text("No agent 0s");
    expect(&route.line).to_be_visible();
    expect(&app.metric("ended")).to_have_count(0);
    assert_eq!(crate::page::page_errors(), [""; 0]);
}

pub fn rounds_to_minutes() {
    set_timeout(45_000);
    // There are seconds in each figure, so one in whole minutes reads differently.
    let active = minutes(12) + 40_000;
    let waiting = minutes(3) + 30_000;
    let bands = [
        band("active", "03:04", active, PLANNING),
        band("waiting", "03:24", waiting, EXECUTING),
    ];
    let first = split(stay("03:24", minutes(50)), Some((minutes(40), minutes(10))));
    let second = split(stay("04:30", minutes(10)), Some((minutes(8), minutes(2))));
    let in_executing = passed(executing(), minutes(60), &[first, second]);
    let in_planning = unknown(stay("03:04", minutes(20)));
    let report = with(
        full_report(),
        json!({
            "startedAt": at("03:04"),
            "endedAt": "2026-10-13T05:03:40.000Z",
            "route": [
                unknown(passed(planning(), minutes(20), &[in_planning])),
                split(in_executing, Some((minutes(48), minutes(12)))),
            ],
            "activity": activity(active, waiting, 0, &bands),
        }),
    );
    let app = reported_in_utc(report).open();

    let stays = app.route().stays();
    expect(&stays).to_have_count(2);
    let opens = "Opens this part of the conversation$";
    let first = format!(r": 50m\. Active 40m, waiting 10m {opens}");
    expect(&stays.nth(0)).to_have_accessible_description(pattern(&first, ""));
    let second = format!(r": 10m\. Active 8m, waiting 2m {opens}");
    expect(&stays.nth(1)).to_have_accessible_description(pattern(&second, ""));

    // Nobody waited for an approval, so the tip has nothing of one.
    expect(&app.metric("waiting")).to_have_accessible_description("3m 30s waiting on you");
    expect(&app.metric("elapsed")).to_have_accessible_description(pattern(
        r"^1h 59m, Oct 13, 2026, 3:04:00\sAM to Oct 13, 2026, 5:03:40\sAM$",
        "",
    ));

    app.until_metric("elapsed", |text| text.contains("1h 59m"));
    app.until_metric("active", |text| text.contains("12m 40s"));
    app.until_metric("waiting", |text| text.contains("3m 30s"));

    // A strip below 560 pixels has room for whole minutes only.
    app.make_page_narrow();
    poll(|| app.strip_width()).until(|width| *width < 560.0);
    app.until_metric("elapsed", |text| text.contains("2h"));
    app.until_metric("elapsed", |text| !text.contains("1h 59m"));
    app.until_metric("active", |text| ends_with_word(text, "13m"));
    app.until_metric("waiting", |text| ends_with_word(text, "4m"));
}

pub fn nothing_recorded() {
    let in_planning = unknown(stay("03:04", minutes(20)));
    let in_executing = [
        unknown(stay("03:24", minutes(50))),
        unknown(stay("04:30", minutes(10))),
    ];
    let route = json!([
        unknown(passed(planning(), minutes(20), &[in_planning])),
        unknown(passed(executing(), minutes(60), &in_executing)),
    ]);
    let app = reported_in_utc(with(full_report(), json!({ "route": route }))).open();
    let route = app.route();
    expect(&route.card.get_by_test_id("route-timeline")).to_have_count(0);
    let stays = route.stays();
    expect(&stays).to_have_count(2);
    expect(&stays.nth(0))
        .to_have_accessible_description(pattern(": 50m Opens this part of the conversation$", ""));
    expect(&stays.nth(0))
        .not()
        .to_have_accessible_description(pattern("Active", ""));
    expect(&app.pill_of("Executing")).to_have_accessible_description(pattern(
        "^Executing: 1h Opens this part of the conversation$",
        "",
    ));
}

pub fn sorts_by_active() {
    // The first run has only a runtime, and the third has nothing at all.
    let main = [
        unknown(with(first_run(), json!({ "runtimeMs": minutes(20) }))),
        split(
            run(
                "leg-2",
                "03:18",
                Some(24.19),
                Some(3_900_000),
                241,
                &[planning(), executing()],
            ),
            Some((minutes(62), minutes(8))),
        ),
        unknown(run("leg-3", "03:30", None, None, 0, &[executing()])),
    ];
    let isolated = split(
        run(
            "review-1",
            "04:14",
            Some(16.74),
            Some(1_415_000),
            274,
            &[review()],
        ),
        Some((minutes(16), 0)),
    );
    let bands = [band("active", "03:04", minutes(16), PLANNING)];
    let report = with(
        full_report(),
        json!({
            "activity": activity(minutes(78), minutes(8), minutes(4), &bands),
            "conversations": [conversation(MAIN, &main), conversation(ISOLATED, &[isolated])],
        }),
    );
    let app = reported_in_utc(report).open_usage();
    let active = app.active_cells();
    expect(&active).to_have_texts(&["20m", "1h 2m", "-", "16m"]);

    // The runtime of the first run is sorted among the others, and the dash is always last.
    app.runs()
        .get_by_test_id("completed-runs-sort-active")
        .click();
    expect(&active).to_have_texts(&["1h 2m", "20m", "16m", "-"]);
    expect(&active.nth(1).locator("span")).to_have_accessible_description(NO_ACTIVITY);
    expect(&app.runs().get_by_test_id("completed-run-waiting").nth(3)).to_have_text("-");
}
