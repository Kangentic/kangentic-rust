//! The parts of a chart beside what `fixtures/record.ts` recorded of Recharts.

use kangentic_charts::layout::{Bar, Bars, Line, LinePoint, RingLayout, Sectors, Size, Slice};
use kangentic_charts::motion::{Motion, Moves, RING_BEGIN_MS, ease_out};
use kangentic_charts::number::{between, round4, text};
use kangentic_charts::pointing::{ChartKey, Field, Pointing, Spot, tip_place};
use kangentic_charts::shapes::{Area, Point, area_under, bar_outline, line, sector};
use kangentic_charts::ticks::{Keep, fixed_ticks, labels_that_fit, nice_ticks};
use kangentic_port_fixtures::Case;
use serde::{Deserialize, Serialize};
use serde_json::json;

fn load(recording: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording)
}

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
fn the_same_labels_show_and_no_more_are_measured() {
    #[derive(Serialize)]
    struct Labels {
        shown: Vec<(usize, f64)>,
        measured: Vec<usize>,
    }
    for case in load("chart-labels") {
        let (places, sizes): (Vec<f64>, Vec<f64>) = (case.argument(0), case.argument(1));
        let keep = match case.argument::<String>(4).as_str() {
            "preserveEnd" => Keep::End,
            _ => Keep::StartAndEnd,
        };
        let mut measured = Vec::new();
        let shown = labels_that_fit(&places, case.argument(2), case.argument(3), keep, |index| {
            measured.push(index);
            sizes[index]
        });
        let shown = shown.iter().map(|shown| (shown.index, shown.at)).collect();
        case.assert_returns(&Labels { shown, measured });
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
        let drawn = Line::on_the_way(
            before.as_ref(),
            &line_of(case.argument(1)),
            case.argument(2),
        );
        let places = drawn.points.iter().map(|point| (point.at.x, point.at.y));
        case.assert_returns(&places.collect::<Vec<_>>());
    }
}

/// The id and the value of a slice.
struct Recorded(String, f64);

impl Slice for Recorded {
    fn id(&self) -> &str {
        &self.0
    }

    fn value(&self) -> f64 {
        self.1
    }
}

fn ring(slices: Vec<(String, f64)>) -> RingLayout {
    let slices = slices.into_iter().map(|(id, value)| Recorded(id, value));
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
        case.assert_returns(&bar_outline(area, !case.argument::<bool>(4)));
    }
    for case in load("chart-sector-path") {
        let center = Point { x: 70.0, y: 70.0 };
        case.assert_returns(&sector(
            center,
            47.6,
            65.8,
            case.argument(0),
            case.argument(1),
        ));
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
        case.assert_returns(&some(area_under(
            &points(case.argument(0)),
            case.argument(1),
        )));
    }
}

#[test]
fn a_click_on_a_slice_takes_the_tooltip_from_the_keyboard() {
    for case in load("chart-slice-pointing") {
        let mut pointing = Pointing::default();
        let shown = case
            .argument::<Vec<Vec<serde_json::Value>>>(0)
            .into_iter()
            .map(|play| {
                let spot = play.get(1).map(|index| {
                    let index = index.as_u64().expect("an index");
                    Spot {
                        index: usize::try_from(index).expect("an index"),
                        at: Point {
                            x: index as f64 * 10.0,
                            y: 5.0,
                        },
                    }
                });
                // The keyboard comes to a chart at its first slice, and goes on from there.
                let spots = [0.0, 10.0, 20.0].map(|x| Point { x, y: 5.0 });
                pointing = pointing.then(|now| match (play[0].as_str().expect("a name"), spot) {
                    ("enter", spot) => now.moved_to(spot),
                    ("click", spot) => now.clicked(spot),
                    ("key", Some(spot)) => (0..spot.index).fold(now.focused(&spots), |now, _| {
                        now.pressed(ChartKey::Right, &spots)
                    }),
                    _ => now.left(),
                });
                let seen = pointing.seen(3);
                (seen.index, seen.at.map(|at| at.x))
            });
        case.assert_returns(&shown.collect::<Vec<_>>());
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
    let hovered =
        Pointing::default().then(|now| now.moved_to(field.at(Point { x: 105.0, y: 20.0 })));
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

/// `tests/page/heard.spec.ts` does the same with the chart of Recharts.
#[test]
fn the_keyboard_comes_back_to_the_bucket_it_left() {
    let spots = [10.0, 20.0, 30.0].map(|x| Point { x, y: 5.0 });
    let on_second = Pointing::default()
        .then(|now| now.focused(&spots))
        .then(|now| now.pressed(ChartKey::Right, &spots));
    assert_eq!(on_second.seen(3).index, Some(1));
    let left = on_second.then(Pointing::blurred);
    assert_eq!(left.seen(3).index, None);
    // It does not show again by itself.
    let back = left.then(|now| now.focused(&spots));
    assert_eq!(back.seen(3).index, None);
    let one_on = back.then(|now| now.pressed(ChartKey::Right, &spots));
    assert_eq!(one_on.seen(3).index, Some(2));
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
fn a_motion_takes_the_same_time() {
    for case in load("chart-motion-times") {
        let mut motion = Motion::new(Number(1.0), true);
        if case.argument::<String>(0) == "pie" {
            motion = motion.after(RING_BEGIN_MS);
        }
        assert_eq!(motion.draw().0, 0.0);
        let times: Vec<f64> = case.argument(1);
        let drawn = times.into_iter().map(|time| {
            motion.frame(time);
            // A page that draws again hands in what it shows once more, and the way goes on.
            motion.go_to(&Number(1.0), true);
            let is_entrance = motion.is_entrance();
            let progress = motion.progress();
            let Number(drawn) = motion.draw();
            assert_eq!(progress, drawn);
            // The first way lasts until its end was drawn once.
            assert!(is_entrance || drawn == 1.0);
            assert_eq!(motion.is_entrance(), drawn != 1.0);
            digits12(drawn)
        });
        case.assert_returns(&drawn.collect::<Vec<_>>());
    }
}

/// JavaScript writes a -0 as 0.
#[test]
fn a_number_that_rounds_to_nothing_has_no_sign() {
    assert_eq!(round4(-0.0).to_string(), "0");
    assert_eq!(round4(-0.000_01).to_string(), "0");
    assert_eq!(between(0.0, -0.000_01, 1.0).to_string(), "0");
    assert_eq!(text(-0.0), "0");
}

/// `AnimatedItems.js` keys a motion by what it is given, and a ring is given all of its props.
#[test]
fn a_ring_that_changes_on_the_way_waits_again() {
    let mut motion = Motion::new(Number(10.0), true).after(RING_BEGIN_MS);
    motion.draw();
    let on_the_way = play(&mut motion, &[0.0, 400.0, 500.0])[2];
    assert!(on_the_way > 0.0 && on_the_way < 10.0);
    motion.go_anew(&Number(10.0), true);
    assert_eq!(motion.draw().0, on_the_way);
    let drawn = play(&mut motion, &[516.0, 915.0, 916.0, 1166.0]);
    assert_eq!(drawn, [on_the_way, on_the_way, on_the_way, 10.0]);
    // At its end there is nothing left to move.
    motion.go_anew(&Number(10.0), true);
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
