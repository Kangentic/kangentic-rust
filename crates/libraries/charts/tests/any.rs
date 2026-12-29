//! Values no chart should get, and what has to hold for them all the same: no panic, no endless loop, and lists that
//! stay short. `PROPTEST_CASES=200000 cargo test -p kangentic-charts any` runs many more.

use kangentic_charts::layout::{BarLayout, LineLayout, RingLayout, Size, Slice, Stack, Valued};
use kangentic_charts::motion::{Moves, ease_out};
use kangentic_charts::pointing::{ChartKey, Pointing, point_in, tip_place};
use kangentic_charts::shapes::{Area, Point, area_under, bar_outline, line, sector};
use kangentic_charts::ticks::{Keep, fixed_ticks, labels_that_fit, nice_ticks};
use kangentic_charts::tips::border_box;
use proptest::prelude::*;

/// Every number there is, and often one a chart could have.
fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>(),
        -1000.0..1000.0_f64,
        Just(0.0),
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::NEG_INFINITY),
        Just(f64::MIN_POSITIVE),
    ]
}

#[derive(Debug, Clone)]
struct Any(f64, f64);

impl Valued for Any {
    fn x(&self) -> f64 {
        self.0
    }

    fn y(&self) -> f64 {
        self.1
    }
}

impl Stack<usize> for Any {
    fn x(&self) -> f64 {
        self.0
    }

    fn value_of(&self, series: &usize) -> f64 {
        if *series == 0 { self.0 } else { self.1 }
    }
}

impl Slice for Any {
    fn id(&self) -> &str {
        if self.0 > 0.0 { "one" } else { "other" }
    }

    fn value(&self) -> f64 {
        self.1
    }
}

fn values() -> impl Strategy<Value = Vec<Any>> {
    proptest::collection::vec((number(), number()).prop_map(|(x, y)| Any(x, y)), 0..12)
}

fn point() -> impl Strategy<Value = Point> {
    (number(), number()).prop_map(|(x, y)| Point { x, y })
}

fn area() -> impl Strategy<Value = Area> {
    (number(), number(), number(), number()).prop_map(|(x, y, width, height)| Area {
        x,
        y,
        width,
        height,
    })
}

fn is_rising(ticks: &[f64]) -> bool {
    ticks.windows(2).all(|two| two[0] <= two[1])
}

fn check_axis(one: f64, other: f64, is_whole: bool) -> Result<(), TestCaseError> {
    let ticks = nice_ticks(one, is_whole);
    prop_assert_eq!(ticks.len(), if one == f64::INFINITY { 0 } else { 5 });
    prop_assert!(is_rising(&ticks), "{:?}", ticks);
    let (lowest, highest) = (one.min(other), one.max(other));
    let ticks = fixed_ticks(lowest, highest);
    prop_assert!((1..=6).contains(&ticks.len()), "{:?}", ticks);
    if lowest.is_finite() && highest.is_finite() {
        prop_assert!(is_rising(&ticks), "{:?}", ticks);
    }
    Ok(())
}

struct Asked {
    rows: Vec<Any>,
    next: Vec<Any>,
    size: Size,
    range: Option<(f64, f64)>,
    at: Point,
    progress: f64,
}

fn check_chart(asked: &Asked) -> Result<(), TestCaseError> {
    let Asked {
        rows,
        next,
        size,
        range,
        at,
        progress,
    } = asked;
    let (size, progress) = (*size, *progress);
    let bars = BarLayout::new(size, &[0, 1], rows);
    prop_assert!(bars.bars.len() <= 2);
    for bars in &bars.bars {
        prop_assert!(bars.0.len() <= rows.len());
        let _ = Moves::on_the_way(Some(bars), bars, progress);
    }
    prop_assert_eq!(bars.field.by_keyboard().len(), rows.len());
    let labels = bars.y_axis.labels(size, |_| 12.0);
    prop_assert!(bars.y_axis.lines(bars.field.plot, &labels).len() <= 7);
    for layout in [
        LineLayout::new(size, rows, *range),
        LineLayout::bare(size, rows),
    ] {
        prop_assert!(layout.line.points.len() <= rows.len());
        let spot = layout.field.at(*at);
        prop_assert!(spot.is_none_or(|spot| spot.index < rows.len()));
        let _ = line(&layout.line.path_points());
        let _ = area_under(&layout.line.path_points(), layout.line.ground);
    }
    let (ring, after) = (RingLayout::new(size, rows), RingLayout::new(size, next));
    prop_assert!(ring.spots().len() <= rows.len());
    let drawn = Moves::on_the_way(Some(&ring.sectors), &after.sectors, progress);
    prop_assert_eq!(drawn.0.len(), after.sectors.0.len());
    Ok(())
}

#[test]
fn an_axis_that_covers_nothing_has_its_marks() -> Result<(), TestCaseError> {
    check_axis(0.0, 0.0, false)
}

#[test]
fn an_axis_up_to_a_huge_value_has_its_marks() -> Result<(), TestCaseError> {
    check_axis(2.252_770_871_871_921e207, 0.0, false)
}

#[test]
fn a_whole_axis_up_to_the_smallest_value_has_its_marks() -> Result<(), TestCaseError> {
    check_axis(f64::MIN_POSITIVE, 0.0, true)
}

#[test]
fn a_chart_with_no_rows_and_no_room_is_laid_out() -> Result<(), TestCaseError> {
    check_chart(&Asked {
        rows: Vec::new(),
        next: Vec::new(),
        size: Size {
            width: 0.0,
            height: 0.0,
        },
        range: None,
        at: Point::default(),
        progress: 0.0,
    })
}

proptest! {
    #[test]
    fn an_axis_has_few_marks_and_they_rise(one in number(), other in number(), is_whole: bool) {
        check_axis(one, other, is_whole)?;
    }

    #[test]
    fn a_chart_of_any_values_is_laid_out(
        rows in values(), next in values(), width in number(), height in number(), range: Option<(f64, f64)>,
        at in point(), progress in 0.0..=1.0_f64,
    ) {
        check_chart(&Asked { rows, next, size: Size { width, height }, range, at, progress })?;
    }

    #[test]
    fn labels_that_show_are_some_of_those_there_are(
        ticks in proptest::collection::vec(number(), 0..12), length in number(), gap in number(),
        size in number(), keeps_start: bool,
    ) {
        let keep = if keeps_start { Keep::StartAndEnd } else { Keep::End };
        let shown = labels_that_fit(&ticks, length, gap, keep, |_| size);
        prop_assert!(shown.len() <= ticks.len());
        prop_assert!(shown.windows(2).all(|two| two[0].index < two[1].index));
        prop_assert!(shown.iter().all(|shown| shown.index < ticks.len()));
    }

    #[test]
    fn anything_has_an_outline(
        points in proptest::collection::vec(point(), 0..8), bar in area(), base in number(), start in number(), end in number(),
    ) {
        let _ = line(&points);
        let _ = area_under(&points, base);
        let _ = bar_outline(bar, true);
        let _ = bar_outline(bar, false);
        let _ = sector(Point::default(), 1.0, 2.0, start, end);
        let _ = ease_out(start);
        let _ = point_in(Point { x: start, y: end }, bar, (base, start));
    }

    #[test]
    fn a_tooltip_never_stands_before_its_room(at in -1e6..1e6_f64, size in 0.0..1e4_f64, start in 0.0..1e3_f64, length in 0.0..1e4_f64) {
        let place = tip_place(at, size, start, length);
        prop_assert!(place >= start);
        prop_assert!(size > length || place + size <= start + length + 1e-6);
    }

    #[test]
    fn what_is_pointed_at_is_there(plays in proptest::collection::vec((0..8_usize, 0..6_usize, 0..6_usize), 0..40)) {
        let mut now = Pointing::default();
        for (play, index, count) in plays {
            let spots: Vec<Point> = (0..count).map(|index| Point { x: index as f64, y: 1.0 }).collect();
            let spot = spots.get(index).map(|at| kangentic_charts::pointing::Spot { index, at: *at });
            now = now.then(|now| match play {
                0 => now.moved_to(spot),
                1 => now.left(),
                2 => now.clicked(spot),
                3 => now.focused(&spots),
                4 => now.blurred(),
                5 => now.escaped(),
                6 => now.pressed(ChartKey::Left, &spots),
                _ => now.pressed(if index == 0 { ChartKey::Enter } else { ChartKey::Right }, &spots),
            });
            let seen = now.seen(count);
            prop_assert!(seen.index.is_none_or(|index| index < count));
        }
    }

    #[test]
    fn a_style_of_any_text_is_no_problem(texts in proptest::collection::vec("[ -~]{0,8}(px)?|\\PC{0,6}", 11)) {
        let names = [
            "width", "height", "box-sizing", "padding-left", "padding-right", "padding-top", "padding-bottom",
            "border-left-width", "border-right-width", "border-top-width", "border-bottom-width",
        ];
        let _ = border_box(|name| names.iter().position(|known| *known == name).map(|index| texts[index].clone()).unwrap_or_default());
    }
}
