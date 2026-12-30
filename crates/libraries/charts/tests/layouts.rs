//! Whole charts of made-up values beside the ones of Recharts' own store, and the tooltip's plain functions.
//! `PORT_SAMPLES=5000 node scripts/port-record.mjs crates/libraries/charts/fixtures/record.ts` makes many more.

use std::collections::BTreeMap;

use kangentic_charts::layout::{BarLayout, LineLayout, Size, Stack, Tick, Valued};
use kangentic_charts::pointing::{Field, Pointing, Spot, point_in};
use kangentic_charts::shapes::{Area, Point};
use kangentic_charts::ticks::{fixed_ticks, nice_ticks};
use kangentic_charts::tips::{TipLook, TipSize, border_box};
use kangentic_port_fixtures::{Case, load};
use serde_json::{Value, json};

use super::markup::{answers, lines_of};

fn cases(recording: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), recording)
}

/// A time and a value.
struct At(f64, f64);

impl Valued for At {
    fn x(&self) -> f64 {
        self.0
    }

    fn y(&self) -> f64 {
        self.1
    }
}

/// A bucket and its value of each series.
struct Row(f64, Vec<f64>);

impl Stack<usize> for Row {
    fn x(&self) -> f64 {
        self.0
    }

    fn value_of(&self, series: &usize) -> f64 {
        self.1[*series]
    }
}

fn size_of(case: &Case) -> Size {
    Size {
        width: case.argument(0),
        height: case.argument(1),
    }
}

fn pointed(field: &Field, places: Vec<(f64, f64)>) -> Vec<Value> {
    let spots = places.into_iter().map(|(x, y)| field.at(Point { x, y }));
    let spots = spots.map(|spot| spot.map(|Spot { index, at }| (index, at.x, at.y)));
    spots.map(|spot| json!(spot)).collect()
}

fn ticks_of(ticks: &[Tick]) -> Vec<(f64, f64)> {
    ticks.iter().map(|tick| (tick.value, tick.at)).collect()
}

#[test]
fn stacked_bars_stand_in_the_same_places() {
    for case in cases("chart-bar-layout") {
        let series: Vec<usize> = (0..case.argument(2)).collect();
        let rows: Vec<Vec<f64>> = case.argument(3);
        let rows = rows.into_iter().enumerate();
        let rows: Vec<Row> = rows
            .map(|(index, values)| Row(index as f64, values))
            .collect();
        let layout = BarLayout::new(size_of(&case), &series, &rows);
        let places = |bars: &Vec<kangentic_charts::layout::Bar>| -> Vec<_> {
            let areas = bars.iter().map(|bar| bar.area);
            areas
                .map(|area| (area.x, area.y, area.width, area.height))
                .collect()
        };
        let bars = layout.bars.iter().map(|bars| places(&bars.0));
        case.assert_returns(&json!({
            "ticks": ticks_of(&layout.y_axis.ticks),
            "buckets": layout.field.buckets,
            "pointed": pointed(&layout.field, case.argument(4)),
            "bars": bars.collect::<Vec<_>>(),
        }));
    }
}

fn line_of(layout: &LineLayout) -> Vec<(f64, f64)> {
    let points = layout.line.points.iter();
    points.map(|point| (point.at.x, point.at.y)).collect()
}

#[test]
fn a_line_goes_through_the_same_places() {
    for case in cases("chart-line-layout") {
        let points: Vec<(f64, f64)> = case.argument(2);
        let points: Vec<At> = points.into_iter().map(|(x, y)| At(x, y)).collect();
        let layout = LineLayout::new(size_of(&case), &points, case.argument(3));
        case.assert_returns(&json!({
            "ticks": ticks_of(&layout.y_axis.ticks),
            "times": ticks_of(&layout.x_ticks),
            "pointed": pointed(&layout.field, case.argument(4)),
            "line": line_of(&layout),
        }));
    }
}

#[test]
fn a_line_with_no_axes_goes_through_the_same_places() {
    for case in cases("chart-bare-layout") {
        let points: Vec<(f64, f64)> = case.argument(2);
        let points: Vec<At> = points.into_iter().map(|(x, y)| At(x, y)).collect();
        case.assert_returns(&line_of(&LineLayout::bare(size_of(&case), &points)));
    }
}

#[test]
fn very_large_and_very_small_values_have_marks_too() {
    for case in cases("chart-extreme-ticks") {
        case.assert_returns(&nice_ticks(case.argument(0), case.argument(1)));
    }
    let number = |text: String| match text.as_str() {
        "Infinity" => f64::INFINITY,
        text => text.parse().expect("a number"),
    };
    let recorded = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/chart-extreme-ranges.json"
    );
    let recorded = std::fs::read_to_string(recorded).expect("the recording");
    let recorded: Value = serde_json::from_str(&recorded).expect("a recording");
    let texts_of = |list: &Value| -> Vec<String> {
        serde_json::from_value(list.clone()).expect("a list of texts")
    };
    let ranges = recorded["cases"].as_array().expect("cases");
    assert!(ranges.len() >= 49);
    for case in ranges {
        let mut ends = texts_of(&case["input"]).into_iter().map(number);
        let (lowest, highest) = (
            ends.next().expect("one end"),
            ends.next().expect("the other"),
        );
        // The library's decimals lose a digit after their twentieth. In one of some thousand ranges that turns the
        // last bit of a mark, so one bit may differ here. The ranges of the app are compared to the last bit.
        let theirs = texts_of(&case["output"]).into_iter().map(number);
        let ours = fixed_ticks(lowest, highest);
        assert_eq!(ours.len(), theirs.len(), "{lowest} to {highest}: {ours:?}");
        for (ours, theirs) in ours.into_iter().zip(theirs) {
            let is_close = ours == theirs || ours.next_up() == theirs || ours.next_down() == theirs;
            assert!(is_close, "{lowest} to {highest}: {ours} and not {theirs}");
        }
    }
}

#[test]
fn a_pointer_is_at_the_same_point_of_a_chart() {
    for case in cases("chart-point-in") {
        let at = Point {
            x: case.argument(0),
            y: case.argument(1),
        };
        let (x, y, width, height) = case.argument(2);
        let shown = Area {
            x,
            y,
            width,
            height,
        };
        let point = point_in(at, shown, case.argument(3));
        case.assert_returns(&(point.x, point.y));
    }
}

#[test]
fn a_tooltip_looks_the_same_in_every_corner() {
    for case in cases("chart-tip-look") {
        let at: Option<BTreeMap<String, f64>> = case.argument(0);
        let at = at.map(|at| Point {
            x: at["x"],
            y: at["y"],
        });
        let spot = at.map(|at| Spot { index: 0, at });
        let (x, y, width, height) = case.argument(2);
        let room = Area {
            x,
            y,
            width,
            height,
        };
        let seen = Pointing::default().then(|now| now.moved_to(spot)).seen(1);
        let look = TipLook::new(seen, TipSize::of(case.argument(1)), room);
        case.assert_returns(&(look.class, look.transform));
    }
}

/// The browser draws nothing for a bar with a part that is no number, so each of the four counts.
#[test]
fn an_area_with_a_part_that_is_no_number_is_not_finite() {
    let room = Area {
        x: 1.0,
        y: -2.0,
        width: 0.0,
        height: 4.0,
    };
    assert!(room.is_finite());
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let broken = [
            Area { x: bad, ..room },
            Area { y: bad, ..room },
            Area { width: bad, ..room },
            Area {
                height: bad,
                ..room
            },
        ];
        for area in broken {
            assert!(!area.is_finite(), "{area:?}");
        }
    }
}

#[test]
fn an_element_is_as_large_as_with_recharts() {
    for case in cases("chart-border-box") {
        let style: BTreeMap<String, String> = case.argument(0);
        case.assert_returns(&border_box(|name| style[name].clone()));
    }
}

/// `heard.spec.ts` gives the tooltip these sizes one after the other, and records where it stands.
#[test]
fn a_tooltip_lets_a_change_of_a_pixel_be() {
    let recorded = answers("heard.json");
    let known = &recorded["a tooltip that changes its size stands where it does with Recharts"];
    let room = Area {
        x: 52.0,
        y: 6.0,
        width: 340.0,
        height: 144.0,
    };
    let sizes = [
        (100.0, 50.0),
        (101.0, 50.0),
        (102.5, 50.0),
        (102.5, 51.0),
        (102.5, 52.5),
        (99.0, 52.5),
        (99.0, 0.0),
        (0.0, 52.5),
        (0.0, 0.0),
        (60.0, 40.0),
    ];
    let place = &lines_of(&known["at first"])[0];
    let mut tip = TipSize::default();
    let mut seen = Pointing::default().seen(7);
    // The last of the seven buckets, at the lower right.
    seen.index = Some(6);
    seen.at = Some(Point {
        x: 52.0 + 340.0 / 7.0 * 6.5,
        y: 140.0,
    });
    assert!(place.contains("recharts-tooltip-wrapper"));
    for (width, height) in sizes {
        tip = tip.then((width, height));
        let transform = TipLook::new(seen, tip, room).transform.expect("a place");
        let line = &lines_of(&known[&format!("{width} by {height}")])[0];
        let theirs = line.split_once("transform:translate(").expect("a place").1;
        let numbers = |text: &str| -> Vec<f64> {
            text.trim_start_matches("translate(")
                .split(')')
                .next()
                .into_iter()
                .flat_map(|text| text.split(", "))
                .map(|text| text.trim_end_matches("px").parse().expect("a number"))
                .collect()
        };
        let pairs = numbers(&transform).into_iter().zip(numbers(theirs));
        for (ours, theirs) in pairs {
            assert!(
                (ours - theirs).abs() < 0.001,
                "{width} by {height}: {transform} and not {theirs}"
            );
        }
    }
}
