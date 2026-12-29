//! What a chart shows after each step of the mouse and the keyboard, drawn with no page, beside what
//! `tests/page/pointed.spec.ts` recorded of Recharts for the same steps.

use std::rc::Rc;

use kangentic_charts::layout::{BarLayout, LineLayout, RingLayout, Size};
use kangentic_charts::pointing::{ChartKey, Field, Pointing, Spot};
use kangentic_charts::shapes::Point;
use kangentic_charts::tips::TipSize;
use serde::Deserialize;

use super::cases::{self, Case, Kind};
use super::markup::{answers, difference, draw, lines_of, text_size};

#[derive(Deserialize)]
struct Play {
    chart: String,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    #[serde(rename = "move")]
    to: Option<(f64, f64)>,
    #[serde(default)]
    leave: bool,
    #[serde(default)]
    keys: Vec<String>,
    #[serde(default)]
    next: bool,
}

/// What the pointer can be on in a chart.
enum Under {
    Field(Field),
    Ring(RingLayout),
}

impl Under {
    fn new(case: &Case, state: usize) -> Self {
        let rows = case.rows(state);
        let size = Size {
            width: case.width.round(),
            height: case.height.round(),
        };
        match case.chart {
            Kind::Bars => {
                let series: Vec<usize> = (0..case.series.unwrap_or(1)).collect();
                Self::Field(BarLayout::new(size, &series, &rows).field)
            }
            Kind::Line => Self::Field(LineLayout::new(size, &rows, case.range).field),
            Kind::Bare => Self::Field(LineLayout::bare(size, &rows).field),
            Kind::Ring => Self::Ring(RingLayout::new(size, &rows)),
        }
    }

    /// For a ring this is the browser's part: which sector is at a point.
    fn at(&self, point: Point) -> Option<Spot> {
        let ring = match self {
            Self::Field(field) => return field.at(point),
            Self::Ring(ring) => ring,
        };
        let (right, up) = (point.x - ring.center.x, ring.center.y - point.y);
        let radius = right.hypot(up);
        let angle = up.atan2(right).to_degrees().rem_euclid(360.0);
        let is_under = |start: f64, end: f64| start <= angle && angle <= end;
        let index = ring
            .sectors
            .0
            .iter()
            .position(|sector| is_under(sector.start, sector.end))
            .filter(|_| radius >= ring.inner && radius <= ring.outer)?;
        Some(Spot {
            index,
            at: ring.spots()[index],
        })
    }

    fn by_keyboard(&self) -> Vec<Point> {
        match self {
            Self::Field(field) => field.by_keyboard(),
            Self::Ring(ring) => ring.spots(),
        }
    }
}

fn play(mut now: Pointing, step: &Step, under: &Under) -> Pointing {
    if let Some((x, y)) = step.to {
        now = now.then(|now| now.moved_to(under.at(Point { x, y })));
    }
    if step.leave {
        now = now.then(Pointing::left);
    }
    for key in &step.keys {
        now = now.then(|now| match key.as_str() {
            "Tab" => now.focused(&under.by_keyboard()),
            "Escape" => now.escaped(),
            key => {
                ChartKey::from_name(key).map_or(now, |key| now.pressed(key, &under.by_keyboard()))
            }
        });
    }
    now
}

/// The tooltip, the cursor, the dot and the lit part, and all in them. As `shown` in the page test.
fn shown(lines: Vec<String>) -> Vec<String> {
    const SHOWN: [&str; 4] = [
        "recharts-tooltip-wrapper",
        "recharts-tooltip-cursor",
        "recharts-active-shape",
        "recharts-active-dot",
    ];
    let mut inside = usize::MAX;
    let is_shown = |line: &String| {
        let depth = line.len() - line.trim_start().len();
        if depth <= inside {
            let is_one = SHOWN.iter().any(|class| line.contains(class));
            inside = if is_one { depth } else { usize::MAX };
        }
        inside != usize::MAX
    };
    let mut is_shown = is_shown;
    lines.into_iter().filter(|line| is_shown(line)).collect()
}

#[test]
fn every_step_shows_what_recharts_shows() {
    let recorded = answers("pointed.json");
    let text_size = text_size();
    let cases = cases::all();
    let plays: Vec<Play> =
        serde_json::from_str(include_str!("../examples/steps.json")).expect("the steps");
    let mut compared = 0;
    let mut wrong = Vec::new();
    for Play { chart, steps } in plays {
        let case = cases.iter().find(|case| case.name == chart);
        let case = Rc::new(case.expect("a chart of this name").clone());
        let known = &recorded[&format!("{chart}: what is pointed at")];
        let answer = |start: &str| {
            let found = known.iter().find(|(name, _)| name.starts_with(start));
            found.expect("an answer").1
        };
        let (mut pointing, mut tip, mut state) = (Pointing::default(), TipSize::default(), 0);
        for (index, step) in steps.iter().enumerate() {
            state += usize::from(step.next);
            pointing = play(pointing, step, &Under::new(&case, state));
            let count = index + 1;
            let size: Option<(String, String)> =
                serde_json::from_value(answer(&format!("tooltip after {count}")).clone())
                    .expect("a width and a height");
            if let Some((width, height)) = size {
                let number = |text: String| text.parse::<f64>().expect("a number");
                tip = tip.then((number(width), number(height)));
            }
            let ours = shown(draw(&case, state, pointing, tip.filled(), &text_size));
            let theirs = lines_of(answer(&format!("after {count}:")));
            compared += 1;
            if let Some(found) = difference(&ours, &theirs) {
                wrong.push(format!("{chart} after {count}, {found}"));
            }
        }
    }
    assert!(compared >= 80, "only {compared} were compared");
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
}
