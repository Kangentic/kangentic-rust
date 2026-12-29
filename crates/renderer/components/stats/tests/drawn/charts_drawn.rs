//! Every chart beside what a browser drew of the original: at rest, under the pointer and after keys.
//!
//! `fixtures/drawn/charts.json` comes from `examples/original/charts.tsx`. A chart needs a page that measures it,
//! so `scripts/port-record.mjs` cannot make this one.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::charts::{CaseChart, Drawing, Input};
use super::pieces::pieces;
use dioxus::prelude::*;
use kangentic_ui_stats::charts::layout::{BarLayout, LineLayout, RingLayout, Size};
use kangentic_ui_stats::charts::pointing::{ChartKey, Field, Pointing, Spot};
use kangentic_ui_stats::charts::shapes::Point;
use kangentic_ui_stats::charts::stage::ChartStart;
use serde::Deserialize;

#[derive(Deserialize)]
struct Recorded {
    input: Input,
    /// In order, so a text of the same length is always the same one.
    texts: BTreeMap<String, (f64, f64)>,
    markup: String,
    steps: Vec<Played>,
}

#[derive(Deserialize)]
struct Played {
    step: Step,
    tip: Option<(f64, f64)>,
    markup: String,
}

#[derive(Deserialize)]
struct Step {
    name: String,
    #[serde(rename = "move")]
    to: Option<(f64, f64)>,
    #[serde(default)]
    leave: bool,
    #[serde(default)]
    focus: bool,
    #[serde(default)]
    keys: Vec<String>,
}

/// The chart as the server would draw it, with what a page would have measured.
fn draw(input: &Input, start: ChartStart) -> String {
    #[derive(Clone, Props)]
    struct RootProps {
        input: Input,
        start: ChartStart,
    }
    impl PartialEq for RootProps {
        fn eq(&self, _: &Self) -> bool {
            false
        }
    }
    #[expect(non_snake_case, reason = "a component")]
    fn Root(RootProps { input, start }: RootProps) -> Element {
        use_context_provider(|| start);
        rsx! {
            CaseChart { input, animate: false, onclicked: |_| {} }
        }
    }
    let props = RootProps {
        input: input.clone(),
        start,
    };
    let mut page = VirtualDom::new_with_props(Root, props);
    page.rebuild_in_place();
    dioxus_ssr::render(&page)
}

/// Takes the two numbers out of a `transform`.
fn place_in(piece: &str) -> Option<(String, [f64; 2])> {
    let (before, after) = piece.split_once("translate(")?;
    let (place, after) = after.split_once(')')?;
    let (x, y) = place.split_once(", ")?;
    let number = |value: &str| value.trim_end_matches("px").parse().expect("a number");
    Some((format!("{before}{after}"), [number(x), number(y)]))
}

/// A browser writes six digits of a place, and rounds the last one in its own way.
fn is_alike(port: Option<&String>, original: Option<&String>) -> bool {
    if port == original {
        return true;
    }
    let places = (
        port.and_then(|piece| place_in(piece)),
        original.and_then(|piece| place_in(piece)),
    );
    let (Some((port, at)), Some((original, original_at))) = places else {
        return false;
    };
    let is_near = |(one, other): (f64, f64)| (one - other).abs() < 0.001;
    port == original && at.into_iter().zip(original_at).all(is_near)
}

/// What stands after the number of an id: `_r_9a_` of React, `9` or `9-0` here.
fn after_number(id: &str) -> &str {
    let is_digit = |letter: char| letter.is_ascii_digit();
    if let Some(number) = id.strip_prefix("_r_") {
        return number.split_once('_').map_or("", |(_, after)| after);
    }
    let after = id.trim_start_matches(is_digit);
    let part = after
        .strip_prefix('-')
        .filter(|part| part.starts_with(is_digit));
    part.map_or(after, |part| part.trim_start_matches(is_digit))
}

/// The markup with what may differ taken out: the numbers in ids.
fn compared(html: &str) -> Vec<String> {
    let plain = |part: &str| {
        let Some((name, value)) = part.split_once('=') else {
            return part.to_owned();
        };
        for id in ["recharts-bar-", "recharts-area-", "recharts-pie-"] {
            if let Some((before, number)) = value.split_once(id) {
                return format!("{name}={before}{id}{}", after_number(number));
            }
        }
        if name == "id" && value.starts_with("recharts") && value.ends_with("-clip") {
            return "id=recharts-clip".to_owned();
        }
        part.to_owned()
    };
    // Classes start like the ids do.
    let is_class = |part: &str| part.starts_with("class=");
    pieces(html)
        .iter()
        .map(|piece| {
            let parts = piece.split(" | ");
            let parts = parts.map(|part| {
                if is_class(part) {
                    part.to_owned()
                } else {
                    plain(part)
                }
            });
            parts.collect::<Vec<_>>().join(" | ")
        })
        .collect()
}

/// What the pointer can be on in this chart.
enum Under {
    Field(Field),
    Ring(RingLayout),
}

impl Under {
    fn new(input: &Input) -> Self {
        let size = size_of(input);
        match &input.drawing {
            Drawing::Bar { series, rows, .. } => {
                Self::Field(BarLayout::new(size, series, rows).field)
            }
            Drawing::Area {
                points, y_domain, ..
            } => Self::Field(LineLayout::new(size, points, *y_domain).field),
            Drawing::Spark { points } => Self::Field(LineLayout::bare(size, points).field),
            Drawing::Donut { slices, .. } => Self::Ring(RingLayout::new(size, slices)),
        }
    }

    /// The browser's part of it: which sector is at a point.
    fn at(&self, point: Point) -> Option<Spot> {
        let ring = match self {
            Self::Field(field) => return field.at(point),
            Self::Ring(ring) => ring,
        };
        let (right, up) = (point.x - ring.center.x, ring.center.y - point.y);
        let radius = right.hypot(up);
        let angle = up.atan2(right).to_degrees().rem_euclid(360.0);
        let index = ring
            .sectors
            .0
            .iter()
            .position(|sector| sector.start <= angle && angle <= sector.end)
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

fn size_of(input: &Input) -> Size {
    Size {
        width: input.width,
        height: input.height,
    }
}

fn play(pointing: Pointing, step: &Step, under: &Under) -> Pointing {
    let mut now = pointing;
    if let Some((x, y)) = step.to {
        let spot = under.at(Point { x, y });
        now = now.then(|now| now.moved_to(spot));
    }
    if step.leave {
        now = now.then(Pointing::left);
    }
    if step.focus {
        now = now.then(|now| now.focused(&under.by_keyboard()));
    }
    for key in &step.keys {
        let key = ChartKey::from_name(key).expect("a key of a chart");
        now = now.then(|now| now.pressed(key, &under.by_keyboard()));
    }
    now
}

/// The first pieces that differ, so a failure is short enough to read.
fn difference(port: &str, original: &str) -> Option<String> {
    let (port, original) = (compared(port), compared(original));
    let count = port.len().max(original.len());
    let at = (0..count).find(|index| !is_alike(port.get(*index), original.get(*index)))?;
    let show = |pieces: &[String]| {
        let end = pieces.len().min(at + 3);
        pieces[at.min(end)..end].join("\n    ")
    };
    Some(format!(
        "piece {at} of {}:\n  port\n    {}\n  original\n    {}",
        original.len(),
        show(&port),
        show(&original)
    ))
}

/// At 60 by 36 the axes take all of it. Recharts draws no area there, as `a chart follows the size of its place`
/// of `kangentic-charts` recorded.
#[test]
fn a_line_without_room_draws_neither_a_line_nor_a_dot() {
    let drawn = |width: f64, height: f64, count: u32| {
        let points: Vec<_> = (0..count)
            .map(|at| serde_json::json!({ "x": at, "y": 9 }))
            .collect();
        let input: Input = serde_json::from_value(serde_json::json!({
            "name": "a line", "width": width, "height": height,
            "chart": "area", "points": points, "y": "plain", "x": "hour",
        }))
        .expect("a case of a chart");
        let start = ChartStart {
            size: size_of(&input),
            pointing: Pointing::default(),
            tip: None,
            text_size: Rc::new(|_: &str| (10.0, 10.0)),
        };
        draw(&input, start)
    };
    for (count, shown) in [(1, "recharts-area-dot"), (24, "recharts-area-curve")] {
        assert!(drawn(400.0, 180.0, count).contains(shown), "{count} points");
        let without_room = drawn(60.0, 36.0, count);
        assert!(
            !without_room.contains("recharts-area"),
            "{count} points: {without_room}"
        );
    }
}

#[test]
fn the_charts_draw_what_the_original_drew() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/drawn/charts.json");
    let recorded = std::fs::read_to_string(file).expect("the recording");
    let cases: Vec<Recorded> = serde_json::from_str(&recorded).expect("a recording of charts");
    assert_eq!(cases.len(), 26);
    let mut wrong = Vec::new();
    for case in &cases {
        let under = Under::new(&case.input);
        let sizes = Rc::new(case.texts.clone());
        let start = |pointing, tip| {
            let sizes = Rc::clone(&sizes);
            ChartStart {
                size: size_of(&case.input),
                pointing,
                tip,
                text_size: Rc::new(move |label: &str| {
                    // The original measured the labels it then hid too. Those are as wide as another of the same
                    // length.
                    let alike = || sizes.iter().find(|(other, _)| other.len() == label.len());
                    let size = sizes.get(label).or_else(|| Some(alike()?.1));
                    *size.unwrap_or_else(|| panic!("no size of {label:?}"))
                }),
            }
        };
        let mut check = |name: &str, start: ChartStart, original: &str| {
            if let Some(difference) = difference(&draw(&case.input, start), original) {
                wrong.push(format!("{} ({name}), {difference}", case.input.name));
            }
        };
        check("at rest", start(Pointing::default(), None), &case.markup);
        let (mut pointing, mut tip) = (Pointing::default(), None);
        for played in &case.steps {
            pointing = play(pointing, &played.step, &under);
            tip = played
                .tip
                .filter(|(width, height)| *width > 0.0 && *height > 0.0)
                .or(tip);
            check(&played.step.name, start(pointing, tip), &played.markup);
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
}
