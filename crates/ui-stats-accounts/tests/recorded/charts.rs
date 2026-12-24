//! What Recharts works out for the charts. `tests/drawn/` compares what is drawn of it.

use kangentic_ui_stats_accounts::stats::charts::layout::{
    Bar, Bars, Line, LinePoint, RingLayout, Sectors, Size,
};
use kangentic_ui_stats_accounts::stats::charts::motion::{Motion, Moves, ease_out};
use kangentic_ui_stats_accounts::stats::charts::pointing::{ChartKey, Field, Pointing, tip_place};
use kangentic_ui_stats_accounts::stats::charts::shapes::{
    Area, Point, area_under, line, round_bar, sector, square_bar,
};
use kangentic_ui_stats_accounts::stats::charts::ticks::{Keep, fixed_ticks, labels_that_fit, nice_ticks};
use kangentic_ui_stats_accounts::stats::use_stats_data::DonutSlice;
use serde::Deserialize;
use serde_json::json;

use super::load;

/// As the recording rounds what a sine or a power is in.
fn digits12(value: f64) -> f64 {
    format!("{value:.11e}").parse().expect("a number")
}

#[test]
fn a_motion_slows_down_as_the_original_does() {
    for case in load("chart-ease-out") {
        case.assert_returns(&digits12(ease_out(case.argument(0))));
    }
}

#[test]
fn axes_have_the_same_ticks() {
    for case in load("chart-nice-ticks") {
        case.assert_returns(&nice_ticks(case.argument(0), case.argument(1)));
    }
    for case in load("chart-fixed-ticks") {
        case.assert_returns(&fixed_ticks(case.argument(0), case.argument(1)));
    }
}

#[test]
fn the_same_labels_show() {
    for case in load("chart-labels") {
        let (places, sizes): (Vec<f64>, Vec<f64>) = (case.argument(0), case.argument(1));
        let keep = match case.argument::<String>(4).as_str() {
            "preserveEnd" => Keep::End,
            _ => Keep::StartAndEnd,
        };
        let shown = labels_that_fit(&places, case.argument(2), case.argument(3), keep, |index| {
            sizes[index]
        });
        let shown: Vec<_> = shown.iter().map(|shown| (shown.index, shown.at)).collect();
        case.assert_returns(&shown);
    }
}

#[derive(Deserialize)]
struct RecordedBar {
    bucket: f64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    ground: f64,
}

fn bars(recorded: Vec<RecordedBar>) -> Bars {
    let bars = recorded.into_iter().map(|bar| Bar {
        bucket: bar.bucket,
        area: Area {
            x: bar.x,
            y: bar.y,
            width: bar.width,
            height: bar.height,
        },
        ground: bar.ground,
    });
    Bars(bars.collect())
}

#[test]
fn bars_move_the_same_way() {
    for case in load("chart-bar-motion") {
        let before = case.argument::<Option<Vec<RecordedBar>>>(0).map(bars);
        let drawn = Bars::on_the_way(before.as_ref(), &bars(case.argument(1)), case.argument(2));
        let areas = drawn
            .0
            .iter()
            .map(|bar| (bar.area.x, bar.area.y, bar.area.width, bar.area.height));
        case.assert_returns(&areas.collect::<Vec<_>>());
    }
}

fn line_of(recorded: Vec<(f64, f64, f64)>) -> Line {
    let points = recorded.into_iter().map(|(bucket, x, y)| LinePoint {
        bucket,
        at: Point { x, y },
    });
    Line {
        points: points.collect(),
        ground: 0.0,
    }
}

#[test]
fn a_line_moves_the_same_way() {
    for case in load("chart-line-motion") {
        let before = case.argument::<Option<Vec<_>>>(0).map(line_of);
        let drawn = Line::on_the_way(before.as_ref(), &line_of(case.argument(1)), case.argument(2));
        let places = drawn.points.iter().map(|point| (point.at.x, point.at.y));
        case.assert_returns(&places.collect::<Vec<_>>());
    }
}

fn ring(slices: Vec<(String, f64)>) -> RingLayout {
    let slices = slices.into_iter().map(|(id, value)| DonutSlice {
        label: id.clone(),
        id,
        value,
        cost_usd: 0.0,
        color_var: String::new(),
    });
    let size = Size {
        width: 140.0,
        height: 120.0,
    };
    RingLayout::new(size, &slices.collect::<Vec<_>>())
}

#[test]
fn a_ring_is_cut_the_same_way() {
    for case in load("chart-pie-sectors") {
        let ring = ring(case.argument(0));
        let parts = ring.sectors.0.iter().zip(ring.spots());
        let parts = parts.map(|(part, spot)| {
            json!([
                part.start,
                part.end,
                part.padding,
                digits12(spot.x),
                digits12(spot.y)
            ])
        });
        case.assert_returns(&parts.collect::<Vec<_>>());
    }
}

#[test]
fn a_ring_moves_the_same_way() {
    for case in load("chart-pie-motion") {
        let before = case
            .argument::<Option<Vec<_>>>(0)
            .map(|slices| ring(slices).sectors);
        let next = ring(case.argument(1)).sectors;
        let Sectors(drawn) = Sectors::on_the_way(before.as_ref(), &next, case.argument(2));
        let angles = drawn.iter().map(|part| (part.start, part.end));
        case.assert_returns(&angles.collect::<Vec<_>>());
    }
}

#[test]
fn outlines_are_the_same_text() {
    for case in load("chart-bar-path") {
        let area = Area {
            x: case.argument(0),
            y: case.argument(1),
            width: case.argument(2),
            height: case.argument(3),
        };
        case.assert_returns(&if case.argument(4) {
            round_bar(area, 4.0)
        } else {
            square_bar(area)
        });
    }
    for case in load("chart-sector-path") {
        let center = Point { x: 70.0, y: 70.0 };
        case.assert_returns(&sector(center, 47.6, 65.8, case.argument(0), case.argument(1)));
    }
    #[derive(Deserialize)]
    struct At {
        x: f64,
        y: f64,
    }
    let points = |points: Vec<At>| -> Vec<Point> {
        points
            .into_iter()
            .map(|point| Point {
                x: point.x,
                y: point.y,
            })
            .collect()
    };
    // The original has no outline for no point.
    let some = |path: String| Some(path).filter(|path| !path.is_empty());
    for case in load("chart-line-path") {
        case.assert_returns(&some(line(&points(case.argument(0)))));
    }
    for case in load("chart-area-path") {
        case.assert_returns(&some(area_under(&points(case.argument(0)), case.argument(1))));
    }
}

#[test]
fn a_tooltip_stands_in_the_same_place() {
    for case in load("chart-tip-place") {
        case.assert_returns(&tip_place(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        ));
    }
}

#[test]
fn a_click_beside_the_plot_shows_no_bucket() {
    let field = Field {
        plot: Area {
            x: 50.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        buckets: vec![60.0, 100.0, 140.0],
        chart_height: 130.0,
    };
    let hovered = Pointing::default().then(|now| now.moved_to(field.at(Point { x: 105.0, y: 20.0 })));
    assert_eq!(hovered.seen(3).index, Some(1));
    // Fewer buckets than there were when it was pointed at.
    assert_eq!(hovered.seen(1).index, Some(0));
    assert_eq!(hovered.seen(0).index, None);

    let beside = field.at(Point { x: 20.0, y: 20.0 });
    let left = hovered
        .then(|now| now.moved_to(beside))
        .then(|now| now.clicked(beside));
    assert_eq!(left.seen(3).index, None);
    assert_eq!(left.seen(3).at, Some(Point { x: 100.0, y: 20.0 }));
}

#[test]
fn escape_hides_a_tooltip_until_it_moves() {
    let spots = [10.0, 20.0].map(|x| Point { x, y: 5.0 });
    let focused = Pointing::default().then(|now| now.focused(&spots));
    let hidden = focused.then(Pointing::escaped);
    assert!(hidden.seen(2).is_dismissed);
    assert_eq!(hidden.seen(2).index, Some(0));
    assert!(
        hidden
            .then(|now| now.pressed(ChartKey::Left, &spots))
            .seen(2)
            .is_dismissed
    );
    assert!(
        !hidden
            .then(|now| now.pressed(ChartKey::Right, &spots))
            .seen(2)
            .is_dismissed
    );
}

/// A state that is one number, to follow what a motion does with it.
#[derive(Debug, Clone, PartialEq)]
struct Number(f64);

impl Moves for Number {
    fn on_the_way(before: Option<&Self>, next: &Self, progress: f64) -> Self {
        let from = before.map_or(0.0, |before| before.0);
        Self(from + (next.0 - from) * progress)
    }
}

/// Draws at each of these times, and gives what was drawn.
fn play(motion: &mut Motion<Number>, times: &[f64]) -> Vec<f64> {
    times
        .iter()
        .map(|time| {
            motion.frame(*time);
            motion.draw().0
        })
        .collect()
}

#[test]
fn a_motion_takes_250_ms_from_its_second_frame() {
    let mut motion = Motion::new(Number(10.0), true);
    assert_eq!(motion.draw().0, 0.0);
    let drawn = play(&mut motion, &[1000.0, 1016.0, 1141.0, 1266.0]);
    assert_eq!(drawn[..2], [0.0, 0.0]);
    assert_eq!(drawn[2], 10.0 * ease_out(0.5));
    assert_eq!(drawn[3], 10.0);
    assert!(motion.is_done());
}

#[test]
fn a_change_on_the_way_goes_on_from_what_is_drawn() {
    let mut motion = Motion::new(Number(10.0), true);
    motion.draw();
    let on_the_way = play(&mut motion, &[0.0, 0.0, 100.0])[2];
    assert!(on_the_way > 0.0 && on_the_way < 10.0);
    motion.go_to(&Number(0.0), true);
    assert_eq!(motion.draw().0, on_the_way);
    assert!(!motion.is_entrance());
    assert_eq!(
        play(&mut motion, &[116.0, 116.0, 366.0]),
        [on_the_way, on_the_way, 0.0]
    );
}

#[test]
fn a_change_without_motion_is_there_at_once() {
    let mut motion = Motion::new(Number(10.0), false);
    assert_eq!(motion.draw().0, 10.0);
    motion.go_to(&Number(20.0), false);
    assert_eq!(motion.draw().0, 20.0);
    assert!(motion.is_done());
    // The original does not keep what it drew without motion, so the next one starts from the state before.
    motion.go_to(&Number(30.0), true);
    assert_eq!(motion.draw().0, 10.0);
}

#[test]
fn motion_that_is_turned_off_ends_at_once() {
    let mut motion = Motion::new(Number(10.0), true);
    motion.draw();
    play(&mut motion, &[0.0, 0.0, 50.0]);
    motion.go_to(&Number(10.0), false);
    assert_eq!(motion.draw().0, 10.0);
}
