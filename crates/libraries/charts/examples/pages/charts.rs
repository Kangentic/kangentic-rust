//! One chart of each kind, put together from the parts of this crate as the app does it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_charts::layout::{
    BarLayout, Bars, Line, LineLayout, RingLayout, Sectors, Size, YAxis,
};
use kangentic_charts::motion::{use_motion, use_ring_motion};
use kangentic_charts::number::{round4, text};
use kangentic_charts::pointing::Spot;
use kangentic_charts::shapes::{Area, Point, area_under, bar_outline, line, sector};
use kangentic_charts::stage::{
    BarCursor, Chart, Format, Label, Layers, LineCursor, Spots, Stage, TextSizes, Tips, axes, grid,
    labels, use_chart, use_room, use_text_sizes,
};

use super::cases::{Case, Kind, Row, time, write};

const COLORS: [&str; 5] = ["teal", "orange", "purple", "olive", "navy"];

/// What every chart gets.
#[derive(Clone, PartialEq, Props)]
pub struct ChartProps {
    pub case: Rc<Case>,
    pub rows: Rc<Vec<Row>>,
    pub moves: bool,
    pub lit: bool,
    pub on_open: EventHandler<usize>,
}

/// What the tooltip says.
#[derive(Debug, Clone, PartialEq, Default)]
struct Tip {
    title: String,
    lines: Vec<String>,
}

fn draw_tip(Tip { title, lines }: Tip) -> Element {
    if lines.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "tip",
            div { "{title}" }
            for (index, line) in lines.into_iter().enumerate() {
                div { key: "{index}", "{line}" }
            }
        }
    }
}

/// A chart in its room.
#[component]
pub fn AnyChart(props: ChartProps) -> Element {
    let room = use_room();
    room.draw(|size| {
        let props = StageProps { size, props };
        match props.props.case.chart {
            Kind::Bars => rsx! { BarsStage { ..props } },
            Kind::Line => rsx! { LineStage { ..props } },
            Kind::Bare => rsx! { BareStage { ..props } },
            Kind::Ring => rsx! { RingStage { ..props } },
        }
    })
}

#[derive(Clone, PartialEq, Props)]
struct StageProps {
    size: Size,
    props: ChartProps,
}

/// The labels of the y axis that show, and the lines they stand at.
fn y_side(
    axis: &YAxis,
    size: Size,
    plot: Area,
    texts: &TextSizes,
    format: &Format,
) -> (Vec<Label>, Vec<f64>) {
    let shown = axis.labels(size, |value| texts.height(&format.write(value)));
    let lines = axis.lines(plot, &shown);
    let labels = shown
        .iter()
        .map(|shown| (shown.at, format.write(axis.ticks[shown.index].value)));
    (labels.collect(), lines)
}

fn format_of(case: &Case) -> Format {
    let kind = case.write;
    Format::new(move |value| write(kind, value))
}

#[component]
fn BarsStage(props: StageProps) -> Element {
    let StageProps { size, props } = props;
    let ChartProps { case, rows, .. } = props;
    let chart = use_chart();
    let texts = use_text_sizes();
    let format = use_hook(|| format_of(&case));
    let series: Vec<usize> = (0..case.series.unwrap_or(1)).collect();
    let is_stacked = series.len() > 1;
    let layout = BarLayout::new(size, &series, &rows);
    let plot = layout.field.plot;
    let x_labels: Vec<Label> = layout
        .x_labels(size, |index| texts.width(&rows[index].label))
        .iter()
        .map(|shown| (shown.at, rows[shown.index].label.clone()))
        .collect();
    let (y_labels, lines) = y_side(&layout.y_axis, size, plot, &texts, &format);
    let parts = layout.bars.into_iter().enumerate();
    let parts = parts.map(|(part, bars)| {
        rsx! {
            BarPart {
                key: "{part}",
                id: "recharts-bar-{chart.number}-{part}",
                bars,
                fill: COLORS[part],
                is_stacked,
                moves: props.moves,
            }
        }
    });
    let layers = Layers {
        grid: Some(grid(plot, &lines, "silver")),
        bar_cursor: Some(rsx! {
            BarCursor {
                chart: chart.clone(),
                field: layout.field.clone(),
                band: layout.band,
                fill: "silver",
            }
        }),
        bars: (!rows.is_empty()).then(|| rsx! { {parts} }),
        axes: Some(axes(plot, x_labels.len(), y_labels.len(), "silver")),
        labels: Some(labels(plot, x_labels, y_labels, "gray")),
        ..Layers::default()
    };
    let text_of = move |index: usize| {
        rows.get(index).map_or_else(Tip::default, |row| Tip {
            title: row.label.clone(),
            lines: row
                .values
                .iter()
                .filter(|value| **value > 0.0)
                .map(|value| format.write(*value))
                .collect(),
        })
    };
    Stage {
        size,
        plot,
        spots: Spots::Buckets(layout.field),
        tips: Some(Tips::new(text_of, draw_tip)),
        onclick: Some(props.on_open),
        layers,
    }
    .draw(&chart)
}

/// The parts of all bars that have one color.
#[component]
fn BarPart(id: String, bars: Bars, fill: &'static str, is_stacked: bool, moves: bool) -> Element {
    let drawn = use_motion(bars, moves).state;
    rsx! {
        g { id, class: "recharts-layer recharts-bar",
            g { class: "recharts-layer recharts-bar-rectangles",
                g { class: "recharts-layer",
                    for (index, bar) in drawn.0.iter().enumerate() {
                        g { key: "{index}", class: "recharts-layer recharts-bar-rectangle",
                            g { class: "recharts-layer recharts-inactive-bar",
                                if let Some(outline) = bar_outline(bar.area, is_stacked) {
                                    path {
                                        class: "recharts-rectangle",
                                        fill,
                                        stroke: "white",
                                        stroke_width: if is_stacked { "1" } else { "0" },
                                        "x": text(round4(bar.area.x)),
                                        "y": text(round4(bar.area.y)),
                                        "width": text(round4(bar.area.width)),
                                        "height": text(round4(bar.area.height)),
                                        "radius": is_stacked.then_some("0"),
                                        d: outline,
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn LineStage(props: StageProps) -> Element {
    let StageProps { size, props } = props;
    let ChartProps { case, rows, .. } = props;
    let chart = use_chart();
    let texts = use_text_sizes();
    let format = use_hook(|| format_of(&case));
    let layout = LineLayout::new(size, &rows, case.range);
    let plot = layout.field.plot;
    let written = |value| time(value, &case.step);
    let x_labels: Vec<Label> = layout
        .x_labels(size, |value| texts.width(&written(value)))
        .iter()
        .map(|shown| (shown.at, written(layout.x_ticks[shown.index].value)))
        .collect();
    let (y_labels, lines) = y_side(&layout.y_axis, size, plot, &texts, &format);
    let look = LineLook {
        width: "2",
        opacity: "0.14",
        dot: ("3", "white"),
        is_clipped: case.range.is_some(),
    };
    let layers = Layers {
        grid: Some(grid(plot, &lines, "silver")),
        axes: Some(axes(plot, x_labels.len(), y_labels.len(), "silver")),
        line_cursor: Some(rsx! {
            LineCursor { chart: chart.clone(), field: layout.field.clone(), stroke: "gray" }
        }),
        labels: Some(labels(plot, x_labels, y_labels, "gray")),
        ..line_parts(&chart, &layout, look, props.moves)
    };
    let text_of = move |index: usize| {
        rows.get(index).map_or_else(Tip::default, |row| Tip {
            title: time(row.x, &case.step),
            lines: vec![format.write(row.values[0])],
        })
    };
    Stage {
        size,
        plot,
        spots: Spots::Buckets(layout.field),
        tips: Some(Tips::new(text_of, draw_tip)),
        onclick: Some(props.on_open),
        layers,
    }
    .draw(&chart)
}

#[component]
fn BareStage(props: StageProps) -> Element {
    let StageProps { size, props } = props;
    let chart = use_chart();
    let layout = LineLayout::bare(size, &props.rows);
    let look = LineLook {
        width: "1.5",
        opacity: "0.12",
        // What Recharts draws when nobody asks for another.
        dot: ("4", "#fff"),
        is_clipped: false,
    };
    let layers = line_parts(&chart, &layout, look, props.moves);
    Stage::<()> {
        size,
        plot: layout.field.plot,
        spots: Spots::Buckets(layout.field),
        tips: None,
        onclick: None,
        layers,
    }
    .draw(&chart)
}

/// How a line looks.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LineLook {
    width: &'static str,
    opacity: &'static str,
    /// The radius and the edge of the dot at the point that is pointed at.
    dot: (&'static str, &'static str),
    /// The values may lie outside the axis, so what sticks out is cut off.
    is_clipped: bool,
}

fn line_parts(chart: &Chart, layout: &LineLayout, look: LineLook, moves: bool) -> Layers {
    let (line, plot) = (&layout.line, layout.field.plot);
    let id = format!("recharts-area-{}", chart.number);
    let clip = look.is_clipped.then(|| format!("url(#clipPath-{id})"));
    Layers {
        shape: (!line.points.is_empty()).then(|| {
            rsx! {
                LineShape { id, line: line.clone(), plot, look, moves }
            }
        }),
        dots: (line.points.len() == 1).then(|| {
            rsx! {
                g { class: "recharts-layer recharts-area-dots" }
            }
        }),
        active_dot: Some(rsx! {
            ActiveDot { chart: chart.clone(), line: line.clone(), clip, look }
        }),
        ..Layers::default()
    }
}

#[component]
fn LineShape(id: String, line: Line, plot: Area, look: LineLook, moves: bool) -> Element {
    let drawn = use_motion(line, moves);
    let points = drawn.state.path_points();
    if points.len() < 2 {
        return rsx! {
            g { class: "recharts-layer recharts-area" }
        };
    }
    // What is new is uncovered from the left. The app draws that, and this example names how far it is.
    let uncovered = (drawn.is_entrance && drawn.progress < 1.0).then(|| text(drawn.progress));
    rsx! {
        g { class: "recharts-layer recharts-area", "data-uncovered": uncovered,
            if look.is_clipped {
                defs {
                    clipPath { id: "clipPath-{id}",
                        rect {
                            x: text(plot.x - plot.width / 2.0),
                            y: text(plot.y),
                            width: text(plot.width * 2.0),
                            height: text(plot.height),
                        }
                    }
                }
            }
            g { class: "recharts-layer", clip_path: look.is_clipped.then(|| format!("url(#clipPath-{id})")),
                g { class: "recharts-layer recharts-shape",
                    path {
                        id: "{id}",
                        class: "recharts-curve recharts-area-area",
                        stroke_width: look.width,
                        fill: "teal",
                        fill_opacity: look.opacity,
                        "width": text(plot.width),
                        "height": text(plot.height),
                        stroke: "none",
                        d: area_under(&points, drawn.state.ground),
                    }
                    path {
                        class: "recharts-curve recharts-area-curve",
                        stroke_width: look.width,
                        fill: "none",
                        fill_opacity: look.opacity,
                        "width": text(plot.width),
                        "height": text(plot.height),
                        stroke: "teal",
                        d: self::line(&points),
                    }
                }
            }
        }
    }
}

#[component]
fn ActiveDot(chart: Chart, line: Line, clip: Option<String>, look: LineLook) -> Element {
    let index = chart.seen(line.points.len()).index;
    let Some(point) = index.and_then(|index| line.points.get(index)) else {
        return rsx! {};
    };
    rsx! {
        g { class: "recharts-layer recharts-active-dot", clip_path: clip,
            circle {
                class: "recharts-dot",
                cx: text(point.at.x),
                cy: text(point.at.y),
                r: look.dot.0,
                fill: "teal",
                stroke_width: "2",
                stroke: look.dot.1,
            }
        }
    }
}

#[component]
fn RingStage(props: StageProps) -> Element {
    let StageProps { size, props } = props;
    let ChartProps {
        rows, moves, lit, ..
    } = props;
    let chart = use_chart();
    let layout = RingLayout::new(size, &rows);
    let spots = layout.spots();
    let is_empty = layout.sectors.0.is_empty();
    let layers = Layers {
        loose: is_empty.then(|| {
            rsx! {
                g { class: "recharts-layer recharts-pie", tabindex: "0" }
            }
        }),
        shape: (!is_empty).then(|| {
            rsx! {
                Ring {
                    chart: chart.clone(),
                    layout,
                    spots: spots.clone(),
                    rows: Rc::clone(&rows),
                    moves,
                    lit,
                }
            }
        }),
        ..Layers::default()
    };
    let text_of = move |index: usize| {
        rows.get(index).map_or_else(Tip::default, |row| Tip {
            title: row.id.clone(),
            lines: vec![text(row.values[0])],
        })
    };
    Stage {
        size,
        plot: Area {
            width: size.width,
            height: size.height,
            ..Area::default()
        },
        spots: Spots::Parts(spots),
        tips: Some(Tips::new(text_of, draw_tip)),
        onclick: None,
        layers,
    }
    .draw(&chart)
}

#[component]
fn Ring(
    chart: Chart,
    layout: RingLayout,
    spots: Vec<Point>,
    rows: Rc<Vec<Row>>,
    moves: bool,
    lit: bool,
) -> Element {
    let RingLayout {
        center,
        inner,
        outer,
        sectors,
    } = layout;
    let look = (Rc::clone(&rows), lit, moves);
    let Sectors(drawn) = use_ring_motion(sectors, moves, look).state;
    let active = chart.seen(rows.len()).index;
    let count = drawn.len();
    let id = chart.number;
    let parts = drawn.into_iter().zip(spots).enumerate();
    let parts = parts.filter(|(_, (part, _))| part.start != 0.0 || part.end != 0.0 || count == 1);
    let parts = parts.map(|(index, (part, at))| {
        let (entered, left, clicked) = (chart.clone(), chart.clone(), chart.clone());
        rsx! {
            g {
                key: "{index}",
                class: "recharts-layer recharts-pie-sector",
                tabindex: "-1",
                onmouseenter: move |_| entered.enter(Spot { index, at }),
                onmouseleave: move |_| left.exit(),
                onclick: move |_| clicked.click(Spot { index, at }),
                g { class: if active == Some(index) { "recharts-layer recharts-active-shape" } else { "recharts-layer recharts-shape" },
                    if part.start != part.end {
                        path {
                            class: "recharts-sector",
                            stroke: "white",
                            stroke_width: "2",
                            fill: COLORS[index],
                            fill_opacity: if lit && index != 1 { "0.35" } else { "1" },
                            "cx": text(center.x),
                            "cy": text(center.y),
                            "name": "{rows[index].id}",
                            tabindex: "-1",
                            "data-recharts-item-index": "{index}",
                            "data-recharts-item-id": "recharts-pie-{id}",
                            d: sector(center, inner, outer, part.start, part.end),
                        }
                    }
                }
            }
        }
    });
    rsx! {
        g { class: "recharts-layer recharts-pie", tabindex: "0",
            g { class: "recharts-layer", {parts} }
        }
    }
}
