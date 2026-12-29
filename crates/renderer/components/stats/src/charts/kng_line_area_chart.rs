use dioxus::prelude::*;

use super::chart_tooltip::{ChartTooltipRow, TipText, draw_tip};
use super::layout::{Line, LineLayout, Size};
use super::motion::use_motion;
use super::number::text;
use super::shapes::{Area, area_under, line};
use super::stage::{
    Chart, Format, Layers, LineCursor, Spots, Stage, Tips, axes, grid, labels, use_chart, use_room,
    use_text_sizes,
};
use super::{EDGE, FAINT};
use crate::use_stats_data::TimePoint;

/// One line over time with the area under it.
#[component]
pub fn KngLineAreaChart(
    points: Vec<TimePoint>,
    /// The name of the CSS property with its color.
    color_var: String,
    y_formatter: Format,
    x_formatter: Format,
    /// What the tooltip calls the value.
    series_label: String,
    aria_label: String,
    /// Gets the start of the bucket that is clicked.
    on_bucket_click: Option<EventHandler<f64>>,
    /// False while the window changes its size, or with motion off. A test reads it from `data-animated`.
    #[props(default = true)]
    animate: bool,
    /// A range of the y axis with ticks between whole numbers, for a share. Without it the axis starts at 0 and
    /// has whole ticks.
    y_domain: Option<(f64, f64)>,
) -> Element {
    let room = use_room();
    let chart = room.draw(|size| {
        rsx! {
            LineStage {
                size,
                points,
                color_var,
                y_formatter,
                x_formatter,
                series_label,
                on_bucket_click,
                animate,
                y_domain,
            }
        }
    });
    rsx! {
        div {
            class: if on_bucket_click.is_some() { "h-full w-full cursor-pointer" } else { "h-full w-full" },
            role: "img",
            aria_label,
            "data-animated": if animate { "true" } else { "false" },
            {chart}
        }
    }
}

#[component]
fn LineStage(
    size: Size,
    points: Vec<TimePoint>,
    color_var: String,
    y_formatter: Format,
    x_formatter: Format,
    series_label: String,
    on_bucket_click: Option<EventHandler<f64>>,
    animate: bool,
    y_domain: Option<(f64, f64)>,
) -> Element {
    let chart = use_chart();
    let texts = use_text_sizes();
    let layout = LineLayout::new(size, &points, y_domain);
    let plot = layout.field.plot;
    let x_shown = layout.x_labels(size, |value| texts.width(&x_formatter.write(value)));
    let y_shown = layout
        .y_axis
        .labels(size, |value| texts.height(&y_formatter.write(value)));
    let x_labels: Vec<_> = x_shown
        .iter()
        .map(|shown| {
            (
                shown.at,
                x_formatter.write(layout.x_ticks[shown.index].value),
            )
        })
        .collect();
    let y_labels: Vec<_> = y_shown
        .iter()
        .map(|shown| {
            (
                shown.at,
                y_formatter.write(layout.y_axis.ticks[shown.index].value),
            )
        })
        .collect();

    let look = LineLook {
        color_var: color_var.clone(),
        width: "2",
        opacity: "0.14",
        dot: DotLook {
            radius: "3",
            stroke: "var(--kng-surface-raised)",
        },
        is_clipped: y_domain.is_some(),
    };
    let parts = line_parts(&chart, &layout, &points, look, animate);
    let layers = Layers {
        grid: Some(grid(plot, &layout.y_axis.lines(plot, &y_shown), EDGE)),
        axes: Some(axes(plot, x_labels.len(), y_labels.len(), EDGE)),
        line_cursor: Some(rsx! {
            LineCursor { chart: chart.clone(), field: layout.field.clone(), stroke: FAINT }
        }),
        labels: Some(labels(plot, x_labels, y_labels, FAINT)),
        ..parts
    };
    let starts: Vec<f64> = points.iter().map(|point| point.x).collect();
    let onclick = use_callback(move |index: usize| {
        if let (Some(on_bucket_click), Some(start)) = (on_bucket_click, starts.get(index)) {
            on_bucket_click.call(*start);
        }
    });
    let text_of = move |index: usize| {
        points
            .get(index)
            .map_or_else(TipText::default, |point| TipText {
                title: x_formatter.write(point.x),
                rows: vec![ChartTooltipRow {
                    label: series_label.clone(),
                    value: y_formatter.write(point.y),
                    color_var: Some(color_var.clone()),
                }],
            })
    };
    Stage {
        size,
        plot,
        spots: Spots::Buckets(layout.field),
        tips: Some(Tips::new(text_of, draw_tip)),
        onclick: on_bucket_click.map(|_| onclick),
        layers,
    }
    .draw(&chart)
}

/// How a line looks.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LineLook {
    pub color_var: String,
    pub width: &'static str,
    pub opacity: &'static str,
    pub dot: DotLook,
    /// The values may lie outside the axis, so what sticks out is cut off.
    pub is_clipped: bool,
}

/// How the dot at the point that is pointed at looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DotLook {
    pub radius: &'static str,
    pub stroke: &'static str,
}

/// The line, the dot that stands for a line of one point, and the dot that is pointed at.
pub(super) fn line_parts(
    chart: &Chart,
    layout: &LineLayout,
    points: &[TimePoint],
    look: LineLook,
    animate: bool,
) -> Layers {
    let id = format!("recharts-area-{}", chart.number);
    let plot = layout.field.plot;
    // A plot with no room has no line, however many points there are.
    let shown = layout.line.points.len();
    let alone = points.first().copied().filter(|_| shown == 1);
    let line = layout.line.clone();
    Layers {
        shape: (shown > 0).then(|| {
            rsx! {
                LineShape { id: "{id}", line: line.clone(), plot, look: look.clone(), animate }
            }
        }),
        dots: alone.map(|point| {
            rsx! {
                LoneDot { id: "{id}", line: line.clone(), point, plot, look: look.clone(), animate }
            }
        }),
        active_dot: Some(rsx! {
            ActiveDot { chart: chart.clone(), id: "{id}", line: line.clone(), look: look.clone() }
        }),
        ..Layers::default()
    }
}

fn clip_of(id: &str, look: &LineLook) -> Option<String> {
    look.is_clipped.then(|| format!("url(#clipPath-{id})"))
}

#[component]
fn LineShape(id: String, line: Line, plot: Area, look: LineLook, animate: bool) -> Element {
    let drawn = use_motion(line, animate);
    let points = drawn.state.path_points();
    let clip = clip_of(&id, &look);
    let paths = rsx! {
        path {
            id: "{id}",
            class: "recharts-curve recharts-area-area",
            stroke_width: look.width,
            fill: "var({look.color_var})",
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
            stroke: "var({look.color_var})",
            d: self::line(&points),
        }
    };
    // What is new is uncovered from the left.
    let uncovered = (drawn.is_entrance && drawn.progress < 1.0)
        .then(|| uncovered(&drawn.state, look.width, drawn.progress))
        .flatten();
    rsx! {
        g { class: "recharts-layer recharts-area",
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
            if points.len() > 1 {
                g { class: "recharts-layer", clip_path: clip,
                    g { class: "recharts-layer recharts-shape",
                        if let Some(area) = uncovered {
                            g { class: "recharts-layer",
                                defs {
                                    clipPath { id: "animationClipPath-{id}",
                                        rect {
                                            x: text(area.x),
                                            y: "0",
                                            width: text(area.width),
                                            height: text(area.height),
                                        }
                                    }
                                }
                                g { class: "recharts-layer", clip_path: "url(#animationClipPath-{id})", {paths} }
                            }
                        } else {
                            {paths}
                        }
                    }
                }
            }
        }
    }
}

/// The part of a new line that shows.
#[must_use]
pub fn uncovered(line: &Line, stroke_width: &str, progress: f64) -> Option<Area> {
    let (first, last) = (line.points.first()?.at, line.points.last()?.at);
    let lowest = line
        .points
        .iter()
        .map(|point| point.at.y)
        .fold(line.ground, f64::max);
    // The original reads the width of the line as a whole number, so 1.5 is 1.
    let below = stroke_width.parse().map_or(1.0, f64::trunc);
    Some(Area {
        x: first.x,
        y: 0.0,
        width: progress * (first.x - last.x).abs(),
        height: (lowest + below).floor(),
    })
}

#[component]
fn LoneDot(
    id: String,
    line: Line,
    point: TimePoint,
    plot: Area,
    look: LineLook,
    animate: bool,
) -> Element {
    let drawn = use_motion(line, animate).state;
    let clip = clip_of(&id, &look);
    rsx! {
        g { class: "recharts-layer recharts-area-dots", clip_path: clip,
            for (index, at) in drawn.path_points().into_iter().enumerate() {
                circle {
                    key: "{index}",
                    class: "recharts-dot recharts-area-dot",
                    r: "3",
                    stroke_width: look.width,
                    fill: "var({look.color_var})",
                    fill_opacity: "1",
                    "width": text(plot.width),
                    "height": text(plot.height),
                    stroke: "var({look.color_var})",
                    // The value itself, which the original leaves here too.
                    "x": text(point.x),
                    "y": text(point.y),
                    cx: text(at.x),
                    cy: text(at.y),
                }
            }
        }
    }
}

#[component]
fn ActiveDot(chart: Chart, id: String, line: Line, look: LineLook) -> Element {
    let index = chart.seen(line.points.len()).index;
    let Some(point) = index.and_then(|index| line.points.get(index)) else {
        return rsx! {};
    };
    rsx! {
        g { class: "recharts-layer recharts-active-dot", clip_path: clip_of(&id, &look),
            circle {
                class: "recharts-dot",
                cx: text(point.at.x),
                cy: text(point.at.y),
                r: look.dot.radius,
                fill: "var({look.color_var})",
                stroke_width: "2",
                stroke: look.dot.stroke,
            }
        }
    }
}
