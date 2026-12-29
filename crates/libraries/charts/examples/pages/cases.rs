//! What the charts of this example show. The page of Recharts reads the same `cases.json`.

use std::rc::Rc;

use kangentic_charts::layout::{Slice, Stack, Valued};
use kangentic_shared_domain::js;
use serde::Deserialize;

/// The kinds of charts there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bars,
    Line,
    Bare,
    Ring,
}

/// How a value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Writing {
    #[default]
    Plain,
    Cost,
    Percent,
    Small,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Case {
    pub name: String,
    pub chart: Kind,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub write: Writing,
    pub series: Option<usize>,
    pub range: Option<(f64, f64)>,
    pub states: Vec<State>,
}

/// One set of values, given or made.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct State {
    #[serde(default)]
    count: usize,
    #[serde(default)]
    scale: f64,
    values: Option<Vec<Vec<f64>>>,
    #[serde(default)]
    first: usize,
    #[serde(default)]
    labels: Vec<String>,
}

/// One bucket, point or part of a ring.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub x: f64,
    pub label: String,
    pub id: String,
    pub values: Vec<f64>,
}

impl Valued for Row {
    fn x(&self) -> f64 {
        self.x
    }

    fn y(&self) -> f64 {
        self.values[0]
    }
}

/// A series is its place among the values.
impl Stack<usize> for Row {
    fn x(&self) -> f64 {
        self.x
    }

    fn value_of(&self, series: &usize) -> f64 {
        self.values[*series]
    }
}

impl Slice for Row {
    fn id(&self) -> &str {
        &self.id
    }

    fn value(&self) -> f64 {
        self.values[0]
    }
}

#[expect(
    clippy::expect_used,
    reason = "without its cases there is nothing to show"
)]
pub fn all() -> Rc<Vec<Case>> {
    Rc::new(serde_json::from_str(include_str!("../cases.json")).expect("the cases"))
}

const HOUR: f64 = 3_600_000.0;
/// The first of June 2026.
const START: f64 = 1_780_272_000_000.0;

/// Numbers that look random and are the same on every run.
fn noise(index: usize, scale: f64) -> f64 {
    js::round(((index * 7919 + 104_729) % 1000) as f64 * scale) / 1000.0
}

pub fn time(x: f64, step: &str) -> String {
    let minutes = ((x - START) / 60_000.0).floor();
    let hours = (minutes / 60.0).floor();
    if step == "day" {
        format!("Jun {}", (hours / 24.0).floor() + 1.0)
    } else {
        format!("{:0>2}:{:0>2}", hours % 24.0, minutes % 60.0)
    }
}

pub fn write(kind: Writing, value: f64) -> String {
    match kind {
        Writing::Plain => js::stringify(&serde_json::json!(value)),
        Writing::Cost => format!("${}", js::to_fixed(value, 2)),
        Writing::Percent => format!("{}%", js::round(value * 1000.0) / 10.0),
        Writing::Small => format!("{}", js::round(value * 1e8)),
    }
}

impl Case {
    pub fn rows(&self, state: usize) -> Vec<Row> {
        let state = &self.states[state];
        let parts = self.series.unwrap_or(1);
        let count = state.values.as_ref().map_or(state.count, Vec::len);
        let row = |index: usize| {
            let place = index + state.first;
            let step = if self.step == "day" {
                24.0 * HOUR
            } else {
                HOUR
            };
            let x = START + place as f64 * step;
            let made = |part| {
                if parts > 1 && (place + part) % 4 == 3 {
                    0.0
                } else {
                    noise(place * 3 + part, state.scale)
                }
            };
            Row {
                x,
                label: state
                    .labels
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| time(x, &self.step)),
                id: format!("part {place}"),
                values: match &state.values {
                    Some(values) => values[index].clone(),
                    None => (0..parts).map(made).collect(),
                },
            }
        };
        (0..count).map(row).collect()
    }
}
