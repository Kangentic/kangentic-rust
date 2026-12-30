//! The usage dashboard's numbers: one history for all periods, with each running session in it once.
//!
//! No sum stands here. The history is held against itself, so this passes on each day of the week and at each hour.
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::frame::{Demo, expect_no_errors};
use crate::runner::File;
use crate::scenes::id;

pub const FILE: File = File::free(&[
    (
        "a usage still has its bars drawn at ready, since Animations off holds the chart tweens too",
        bars_are_drawn,
    ),
    (
        "the usage fixture reads every period from one history: Today is the last bar of the longer periods",
        one_history,
    ),
    (
        "the usage fixture counts each running session once: the baseline is what the ledger holds of them",
        each_session_once,
    ),
])
.lasting(Duration::from_secs(30));

/// Half of the last digit that is looked at, and the error of adding up many numbers.
const NEAR: f64 = 5e-7;
const ROUNDING: f64 = 1e-9;

#[track_caller]
fn open() -> Demo {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "usage"), ("embed", "1"), ("still", "1")]);
    demo
}

/// The posters are taken at this moment. Once each bar was a pixel high then.
fn bars_are_drawn() {
    let demo = open();
    let highest: f64 = demo.page.read(
        "() => Math.max(0, ...[...document.querySelectorAll('.recharts-bar-rectangle path')]
          .map((bar) => bar.getBoundingClientRect().height))",
        Value::Null,
    );
    assert!(highest > 20.0, "the highest bar has {highest} pixels");
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bar {
    bucket_start_ms: f64,
    cost_usd: f64,
    input_tokens: u64,
    output_tokens: u64,
    session_count: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    total_cost_usd: f64,
    total_input_tokens: u64,
    total_output_tokens: u64,
    session_count: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Baseline {
    cost_usd: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Period {
    range_start_ms: f64,
    range_end_ms: f64,
    kpis: Totals,
    cost_series: Vec<Bar>,
    live_ledger_baseline: Baseline,
}

impl Period {
    fn cost_of_bars(&self) -> f64 {
        self.cost_series.iter().map(|bar| bar.cost_usd).sum()
    }

    /// The Cost tile: what the history holds, without the running sessions, and then each of them with what it costs now.
    fn tile(&self, live: &[Live]) -> f64 {
        self.kpis.total_cost_usd - self.live_ledger_baseline.cost_usd + cost_of(live, |_| true)
    }
}

#[derive(Debug, Deserialize)]
struct Periods {
    today: Period,
    week: Period,
    month: Period,
    all: Period,
}

impl Periods {
    fn each(&self) -> [(&'static str, &Period); 4] {
        [
            ("today", &self.today),
            ("week", &self.week),
            ("month", &self.month),
            ("all", &self.all),
        ]
    }
}

/// A running session that the tile adds.
#[derive(Debug, Deserialize)]
struct Live {
    start: f64,
    cost: f64,
}

fn cost_of(live: &[Live], is_counted: impl Fn(&Live) -> bool) -> f64 {
    let counted = live.iter().filter(|one| is_counted(one));
    counted.map(|one| one.cost).sum()
}

/// What the dashboard gets for all projects, and for one of them. Which sessions it adds is a rule of the app: they run or wait, are no
/// Command Terminal, and belong to the project.
fn each_scope(demo: &Demo, check: impl Fn(&str, &Periods, &[Live])) {
    let one = id("PROJECT_CONTOSO");
    for (name, scope) in [
        ("all projects", json!({ "kind": "all" })),
        (
            "one project",
            json!({ "kind": "project", "projectId": one }),
        ),
    ] {
        let (periods, live): (Periods, Vec<Live>) = demo.page.read(
            "async (scope) => {
              const { sessions, usage } = window.electronAPI;
              const readings = await sessions.getUsage();
              const live = (await sessions.list()).filter((session) => (
                ['running', 'queued'].includes(session.status) && !(session.transient && !session.workflowId)
                && (scope.kind === 'all' || session.projectId === scope.projectId) && readings[session.id]
              )).map((session) => ({ start: Date.parse(session.startedAt), cost: readings[session.id].cost.totalCostUsd }));
              const read = (period) => [period, usage.__dashboardStatsFixture(scope, period, null, null)];
              return [Object.fromEntries(['today', 'week', 'month', 'all'].map(read)), live];
            }",
            scope,
        );
        check(name, &periods, &live);
    }
}

#[track_caller]
fn is_near(one: f64, other: f64, what: &str) {
    assert!((one - other).abs() < NEAR, "{what}: {one} and {other}");
}

fn one_history() {
    let demo = open();
    each_scope(&demo, |scope, periods, _| {
        let today = &periods.today;
        // Its sessions can be none right after midnight.
        assert!(
            today.kpis.total_cost_usd > 0.0,
            "{scope}: today cost nothing"
        );
        for (name, period) in periods.each() {
            let what = format!("{scope}, {name}");
            is_near(period.cost_of_bars(), period.kpis.total_cost_usd, &what);
            let sessions: u64 = period.cost_series.iter().map(|bar| bar.session_count).sum();
            assert_eq!(sessions, period.kpis.session_count, "{what}");
            if name == "today" {
                continue;
            }
            let last = period.cost_series.last().expect("a last bar");
            is_near(last.bucket_start_ms, today.range_start_ms, &what);
            is_near(last.cost_usd, today.kpis.total_cost_usd, &what);
            assert_eq!(
                [last.input_tokens, last.output_tokens, last.session_count],
                [
                    today.kpis.total_input_tokens,
                    today.kpis.total_output_tokens,
                    today.kpis.session_count
                ],
                "{what}"
            );
        }
        // A week that began in the month before is no part of this month, so these two are not compared.
        for (inner, outer) in [
            (today, &periods.week),
            (today, &periods.month),
            (today, &periods.all),
            (&periods.week, &periods.all),
            (&periods.month, &periods.all),
        ] {
            assert!(inner.kpis.total_cost_usd <= outer.kpis.total_cost_usd + ROUNDING);
            assert!(inner.kpis.session_count <= outer.kpis.session_count);
        }
        assert!(periods.all.kpis.total_cost_usd > periods.week.kpis.total_cost_usd);
    });
    expect_no_errors();
}

/// Once the sessions that run were no part of the history. So the tile read three times what the bars did.
fn each_session_once() {
    let demo = open();
    each_scope(&demo, |scope, periods, live| {
        assert!(!live.is_empty(), "{scope}: nothing runs");
        for (name, period) in periods.each() {
            let what = format!("{scope}, {name}");
            let is_inside =
                |one: &Live| (period.range_start_ms..period.range_end_ms).contains(&one.start);
            let baseline = period.live_ledger_baseline.cost_usd;
            is_near(baseline, cost_of(live, is_inside), &what);
            // The baseline alone would be right too with sessions that are in no bar.
            let ends = period.cost_series.iter().skip(1);
            let ends = ends
                .map(|bar| bar.bucket_start_ms)
                .chain([period.range_end_ms]);
            for (bar, end) in period.cost_series.iter().zip(ends) {
                let is_in_bar = |one: &Live| (bar.bucket_start_ms..end).contains(&one.start);
                let cost = cost_of(live, is_in_bar);
                assert!(bar.cost_usd >= cost - ROUNDING, "{what}: {bar:?}");
                let count = live.iter().filter(|one| is_in_bar(one)).count();
                assert!(bar.session_count >= count as u64, "{what}: {bar:?}");
            }
            assert!(
                period.kpis.total_cost_usd >= baseline - ROUNDING,
                "{what}: {baseline}"
            );
            let inside = live.iter().filter(|one| is_inside(one)).count();
            assert!(period.kpis.session_count >= inside as u64, "{what}");
            let before = cost_of(live, |one| !is_inside(one));
            is_near(period.tile(live), period.cost_of_bars() + before, &what);
        }
        // All of them began in these ninety days.
        let all = &periods.all;
        is_near(all.tile(live), all.cost_of_bars(), scope);
    });
    expect_no_errors();
}
