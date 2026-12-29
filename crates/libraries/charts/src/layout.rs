//! Where the parts of each chart stand.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `computeBarRectangles`, `computeArea`,
//! `computePieSectors` and what they stand on.

use kangentic_shared_domain::js;

use super::motion::{Change, Moves, changes};
use super::number::between;
use super::pointing::Field;
use super::shapes::{Area, Point, on_circle};
use super::ticks::{Keep, Shown, fixed_ticks, labels_that_fit, nice_ticks};

/// A value at a place along the x axis, such as a time.
pub trait Valued {
    fn x(&self) -> f64;
    fn y(&self) -> f64;
}

/// One stacked bar.
pub trait Stack<Series> {
    /// The place of its bucket along the x axis, such as a time. A motion finds it again by this.
    fn x(&self) -> f64;
    /// How much of it is of this series.
    fn value_of(&self, series: &Series) -> f64;
}

/// One entry of a ring.
pub trait Slice {
    /// Finds it again among the entries that come next.
    fn id(&self) -> &str;
    fn value(&self) -> f64;
}

/// The width the labels of the y axis have.
const Y_AXIS_WIDTH: f64 = 52.0;
/// The height the labels of the x axis have.
const X_AXIS_HEIGHT: f64 = 30.0;
/// The largest width of a bar.
const MAX_BAR_WIDTH: f64 = 28.0;
/// The gap two labels of the y axis keep.
const Y_LABEL_GAP: f64 = 5.0;

/// What a chart is as wide and as high as, in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// The part of a chart between its axes. Its height is below 0 in a chart that is too low for its x axis, which
/// stands at the lower edge all the same.
fn plot(size: Size) -> Area {
    Area {
        x: Y_AXIS_WIDTH,
        y: 6.0,
        width: (size.width - Y_AXIS_WIDTH - 8.0).max(0.0),
        height: size.height - 6.0 - X_AXIS_HEIGHT,
    }
}

/// d3's linear scale. A domain of one value gives the middle.
fn scale(domain: (f64, f64), range: (f64, f64)) -> impl Fn(f64) -> f64 {
    move |value| {
        let length = domain.1 - domain.0;
        let share = if length == 0.0 {
            0.5
        } else {
            (value - domain.0) / length
        };
        range.0 * (1.0 - share) + range.1 * share
    }
}

/// A mark of an axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub value: f64,
    pub at: f64,
}

/// The marks of the y axis, from the lowest up.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct YAxis {
    pub ticks: Vec<Tick>,
}

impl YAxis {
    fn new(values: Vec<f64>, up: impl Fn(f64) -> f64) -> Self {
        let ticks = values
            .into_iter()
            .map(|value| Tick {
                value,
                at: up(value),
            })
            .collect();
        Self { ticks }
    }

    /// The labels that show. `height_of` measures the label of a value.
    #[must_use]
    pub fn labels(&self, size: Size, height_of: impl Fn(f64) -> f64) -> Vec<Shown> {
        labels_that_fit(
            &places(&self.ticks),
            size.height,
            Y_LABEL_GAP,
            Keep::End,
            |index| height_of(self.ticks[index].value),
        )
    }

    /// The lines of the grid: one for each label that shows, and the two edges of the plot.
    #[must_use]
    pub fn lines(&self, plot: Area, labels: &[Shown]) -> Vec<f64> {
        let mut lines: Vec<f64> = labels
            .iter()
            .map(|label| self.ticks[label.index].at)
            .collect();
        for edge in [plot.y, plot.bottom()] {
            if !lines.contains(&edge) {
                lines.push(edge);
            }
        }
        lines
    }
}

fn places(ticks: &[Tick]) -> Vec<f64> {
    ticks.iter().map(|tick| tick.at).collect()
}

/// One part of a stacked bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// The bucket it is of, which is its key in a motion.
    pub bucket: f64,
    pub area: Area,
    /// Where the whole bar stands. A new one grows from there.
    pub ground: f64,
}

/// The parts of all bars that are of one series.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bars(pub Vec<Bar>);

impl Moves for Bars {
    fn on_the_way(before: Option<&Self>, next: &Self, progress: f64) -> Self {
        if progress == 1.0 {
            return next.clone();
        }
        let between = |from, to| between(from, to, progress);
        let before = before.map(|bars| bars.0.as_slice());
        let bars = changes(before, &next.0, |bar| bar.bucket.to_bits())
            .into_iter()
            .map(|change| {
                let (bar, area) = match change {
                    Change::Removed(bar) => (
                        bar,
                        Area {
                            y: between(bar.area.y, bar.area.bottom()),
                            height: between(bar.area.height, 0.0),
                            ..bar.area
                        },
                    ),
                    Change::Moved(from, to) => (
                        to,
                        Area {
                            x: between(from.area.x, to.area.x),
                            y: between(from.area.y, to.area.y),
                            width: between(from.area.width, to.area.width),
                            height: between(from.area.height, to.area.height),
                        },
                    ),
                    Change::Added(to) => (
                        to,
                        Area {
                            y: between(to.ground, to.area.y),
                            height: between(0.0, to.area.height),
                            ..to.area
                        },
                    ),
                };
                Bar {
                    area,
                    ..bar.clone()
                }
            })
            .collect();
        Self(bars)
    }
}

/// A chart of stacked bars.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BarLayout {
    pub field: Field,
    /// The room each bucket has.
    pub band: f64,
    pub y_axis: YAxis,
    /// One for each series. None where the plot has no room.
    pub bars: Vec<Bars>,
}

impl BarLayout {
    #[must_use]
    pub fn new<Series>(size: Size, series: &[Series], rows: &[impl Stack<Series>]) -> Self {
        let plot = plot(size);
        let stacks: Vec<Vec<f64>> = rows
            .iter()
            .map(|row| {
                let mut sum = 0.0;
                series
                    .iter()
                    .map(|series| {
                        sum += row.value_of(series);
                        sum
                    })
                    .collect()
            })
            .collect();
        let highest = stacks.iter().flatten().copied().fold(0.0, f64::max);
        let values = nice_ticks(highest, true);
        let up = scale(
            (0.0, values.last().copied().unwrap_or_default().max(highest)),
            (plot.bottom(), plot.y),
        );

        let count = rows.len() as f64;
        let band = if rows.is_empty() {
            0.0
        } else {
            plot.width / count
        };
        let start = |index: usize| {
            // d3's band scale leaves half of what rounding took at each side.
            let left = plot.x + (plot.width - band * count) * 0.5;
            left + band * index as f64
        };
        let (gap, width) = bar_place(band);
        let drawn = if plot.has_room() { series.len() } else { 0 };
        let bars = (0..drawn)
            .map(|position| {
                let bars = rows.iter().zip(&stacks).enumerate();
                let bars = bars.map(|(index, (row, stack))| {
                    let ground = position.checked_sub(1).map_or(0.0, |below| stack[below]);
                    let (from, to) = (up(ground), up(stack[position]));
                    Bar {
                        bucket: row.x(),
                        area: Area {
                            x: start(index) + gap,
                            y: to,
                            width,
                            height: from - to,
                        },
                        ground: up(0.0),
                    }
                });
                Bars(
                    bars.filter(|bar| bar.area.height != 0.0 && bar.area.width != 0.0)
                        .collect(),
                )
            })
            .collect();
        Self {
            field: Field {
                plot,
                buckets: (0..rows.len())
                    .map(|index| start(index) + band / 2.0)
                    .collect(),
                chart_height: size.height,
            },
            band,
            y_axis: YAxis::new(values, up),
            bars,
        }
    }

    /// The labels of the buckets that show, with at least 24 px between them.
    #[must_use]
    pub fn x_labels(&self, size: Size, width_of: impl Fn(usize) -> f64) -> Vec<Shown> {
        labels_that_fit(
            &self.field.buckets,
            size.width,
            24.0,
            Keep::StartAndEnd,
            width_of,
        )
    }
}

/// How far a bar stands from the start of its room, and how wide it is. `barCategoryGap="12%"`.
fn bar_place(band: f64) -> (f64, f64) {
    let gap = (band * 12.0) / 100.0;
    let mut room = band - 2.0 * gap;
    if room > 1.0 {
        room = js::round(room);
    }
    let width = room.min(MAX_BAR_WIDTH);
    (gap + (room - width) / 2.0, width)
}

/// A point of a line, and the bucket it is of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinePoint {
    pub bucket: f64,
    pub at: Point,
}

/// A line and the ground its area stands on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub points: Vec<LinePoint>,
    pub ground: f64,
}

impl Moves for Line {
    fn on_the_way(before: Option<&Self>, next: &Self, progress: f64) -> Self {
        // What is new is uncovered from the left instead.
        let Some(before) = before.filter(|_| progress != 1.0) else {
            return next.clone();
        };
        let points = changes(Some(&before.points), &next.points, |point| {
            point.bucket.to_bits()
        });
        let points = points.into_iter().filter_map(|change| match change {
            Change::Removed(_) => None,
            Change::Added(point) => Some(*point),
            Change::Moved(from, to) => Some(LinePoint {
                at: Point {
                    x: between(from.at.x, to.at.x, progress),
                    y: between(from.at.y, to.at.y, progress),
                },
                ..*to
            }),
        });
        Self {
            points: points.collect(),
            ground: between(before.ground, next.ground, progress),
        }
    }
}

impl Line {
    #[must_use]
    pub fn path_points(&self) -> Vec<Point> {
        self.points.iter().map(|point| point.at).collect()
    }
}

/// A chart of one line, with axes or without.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineLayout {
    pub field: Field,
    pub y_axis: YAxis,
    pub x_ticks: Vec<Tick>,
    pub line: Line,
}

fn highest(points: &[impl Valued]) -> f64 {
    points.iter().map(Valued::y).fold(0.0, f64::max)
}

/// A line in a plot. Where the plot has no room it has no points.
fn line_in(plot: Area, points: &[impl Valued], at: impl Fn((usize, f64, f64)) -> Point) -> Line {
    let points = points.iter().filter(|_| plot.has_room()).enumerate();
    let points = points.map(|(index, point)| LinePoint {
        bucket: point.x(),
        at: at((index, point.x(), point.y())),
    });
    Line {
        points: points.collect(),
        ground: plot.bottom(),
    }
}

impl LineLayout {
    /// `y_range` is a range of the y axis that the values do not change.
    #[must_use]
    pub fn new(size: Size, points: &[impl Valued], y_range: Option<(f64, f64)>) -> Self {
        let plot = plot(size);
        let field = Field {
            plot,
            chart_height: size.height,
            ..Field::default()
        };
        let (values, y_domain) = match y_range {
            Some(range) => (fixed_ticks(range.0, range.1), range),
            None if points.is_empty() => Default::default(),
            None => {
                let values = nice_ticks(highest(points), true);
                let top = values.last().copied().unwrap_or_default();
                (values, (0.0, top.max(highest(points))))
            }
        };
        let up = scale(y_domain, (plot.bottom(), plot.y));
        let first = points.iter().map(Valued::x).fold(f64::INFINITY, f64::min);
        let last = points
            .iter()
            .map(Valued::x)
            .fold(f64::NEG_INFINITY, f64::max);
        let along = scale((first, last), (plot.x, plot.right()));
        let line = line_in(plot, points, |(_, x, y)| Point {
            x: along(x),
            y: up(y),
        });
        Self {
            field: Field {
                buckets: points.iter().map(|point| along(point.x())).collect(),
                ..field
            },
            y_axis: YAxis::new(values, up),
            x_ticks: if points.is_empty() {
                Vec::new()
            } else {
                let ticks = fixed_ticks(first, last).into_iter();
                let ticks = ticks.map(|value| Tick {
                    value,
                    at: along(value),
                });
                ticks.collect()
            },
            line,
        }
    }

    /// A line with no axes. Its points stand evenly, whatever their times are, and a lone one in the middle.
    #[must_use]
    pub fn bare(size: Size, points: &[impl Valued]) -> Self {
        let plot = Area {
            x: 0.0,
            y: 2.0,
            width: size.width,
            height: (size.height - 2.0).max(0.0),
        };
        let top = nice_ticks(highest(points), false).last().copied();
        let up = scale(
            (0.0, top.unwrap_or_default().max(highest(points))),
            (plot.bottom(), plot.y),
        );
        let steps = points.len().saturating_sub(1) as f64;
        let step = plot.width / steps.max(1.0);
        // What the steps leave over stands half before the first point. It is all of the width for a lone one.
        let start = (plot.width - step * steps) / 2.0;
        let at = |index: usize| start + step * index as f64;
        let line = line_in(plot, points, |(index, _, y)| Point {
            x: at(index),
            y: up(y),
        });
        Self {
            field: Field {
                plot,
                buckets: (0..points.len()).map(at).collect(),
                chart_height: size.height,
            },
            line,
            ..Self::default()
        }
    }

    /// The labels of the x axis that show, with at least 48 px between them.
    #[must_use]
    pub fn x_labels(&self, size: Size, width_of: impl Fn(f64) -> f64) -> Vec<Shown> {
        labels_that_fit(
            &places(&self.x_ticks),
            size.width,
            48.0,
            Keep::End,
            |index| width_of(self.x_ticks[index].value),
        )
    }
}

/// One part of a ring.
#[derive(Debug, Clone, PartialEq)]
pub struct Sector {
    pub id: String,
    /// In degrees, against the clock from the right.
    pub start: f64,
    pub end: f64,
    /// The gap before it.
    pub padding: f64,
}

/// The parts of a ring, those with nothing in them too.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sectors(pub Vec<Sector>);

impl Moves for Sectors {
    fn on_the_way(before: Option<&Self>, next: &Self, progress: f64) -> Self {
        let before = before.map(|sectors| sectors.0.as_slice());
        let mut angle = next.0.first().map_or(0.0, |sector| sector.start);
        let sectors = changes(before, &next.0, |sector| sector.id.as_str());
        let sectors = sectors
            .into_iter()
            .enumerate()
            .filter_map(|(index, change)| {
                let (sector, padding, from) = match change {
                    Change::Removed(_) => return None,
                    Change::Moved(from, to) => (
                        to,
                        between(from.padding, to.padding, progress),
                        from.end - from.start,
                    ),
                    Change::Added(to) => (to, to.padding, 0.0),
                };
                let padding = if index > 0 { padding } else { 0.0 };
                let start = angle + padding;
                let end = angle + between(from, sector.end - sector.start, progress) + padding;
                angle = end;
                Some(Sector {
                    start,
                    end,
                    ..sector.clone()
                })
            });
        Self(sectors.collect())
    }
}

/// A ring.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RingLayout {
    pub center: Point,
    pub inner: f64,
    pub outer: f64,
    /// None when there is nothing to share.
    pub sectors: Sectors,
}

impl RingLayout {
    #[must_use]
    pub fn new(size: Size, slices: &[impl Slice]) -> Self {
        const GAP: f64 = 1.0;
        let radius = size.width.min(size.height) / 2.0;
        let filled = slices.iter().filter(|slice| slice.value() != 0.0).count();
        let gap = if filled <= 1 { 0.0 } else { GAP };
        let first_filled = slices.iter().position(|slice| slice.value() != 0.0);
        let sum: f64 = slices.iter().map(Slice::value).sum();
        let room = 360.0 - filled as f64 * gap;
        let mut angle = 0.0;
        let sectors = slices.iter().enumerate().map(|(index, slice)| {
            let is_first_of_filled = index > 0 && Some(index) == first_filled;
            let padding = if slice.value() != 0.0 && !is_first_of_filled {
                gap
            } else {
                0.0
            };
            let start = if index == 0 { 0.0 } else { angle + padding };
            angle = start + slice.value() / sum * room;
            Sector {
                id: slice.id().to_owned(),
                start,
                end: angle,
                padding,
            }
        });
        Self {
            center: Point {
                x: size.width / 2.0,
                y: size.height / 2.0,
            },
            inner: radius * 68.0 / 100.0,
            outer: radius * 94.0 / 100.0,
            sectors: if sum > 0.0 {
                Sectors(sectors.collect())
            } else {
                Sectors::default()
            },
        }
    }

    /// The middle of each part, where its tooltip belongs.
    #[must_use]
    pub fn spots(&self) -> Vec<Point> {
        let radius = f64::midpoint(self.inner, self.outer);
        let middle = |sector: &Sector| f64::midpoint(sector.start, sector.end);
        self.sectors
            .0
            .iter()
            .map(|sector| on_circle(self.center, radius, middle(sector)))
            .collect()
    }
}
