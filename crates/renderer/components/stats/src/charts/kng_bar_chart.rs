use dioxus::prelude::*;
use kangentic_ui_common::faults::Faults;

use super::chart_tooltip::{ChartTooltipRow, TipText, draw_tip};
use super::layout::{BarLayout, Bars, Size};
use super::motion::use_motion;
use super::number::{round4, text};
use super::shapes::bar_outline;
use super::stage::{
    BarCursor, Format, Layers, Spots, Stage, Tips, axes, grid, labels, use_chart, use_room,
    use_text_sizes,
};
use super::{EDGE, FAINT};
use crate::use_stats_data::{ModelStackRow, ModelStackSeries};

/// Bars over time, each stacked from the parts in `series`. The server sends every bucket, empty ones too, so they
/// stand evenly. Bars of one part have round upper corners.
#[component]
pub fn KngBarChart(
    series: Vec<ModelStackSeries>,
    rows: Vec<ModelStackRow>,
    y_formatter: Format,
    aria_label: String,
    /// Gets the start of the bucket that is clicked.
    on_bucket_click: Option<EventHandler<f64>>,
    /// False while the window changes its size, or with motion off. A test reads it from `data-animated`.
    #[props(default = true)]
    animate: bool,
) -> Element {
    let room = use_room();
    let chart = room.draw(|size| {
        rsx! {
            BarStage { size, series, rows, y_formatter, on_bucket_click, animate }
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
fn BarStage(
    size: Size,
    series: Vec<ModelStackSeries>,
    rows: Vec<ModelStackRow>,
    y_formatter: Format,
    on_bucket_click: Option<EventHandler<f64>>,
    animate: bool,
) -> Element {
    let chart = use_chart();
    let texts = use_text_sizes();
    let layout = BarLayout::new(size, &series, &rows);
    let plot = layout.field.plot;
    let x_shown = layout.x_labels(size, |index| texts.width(&rows[index].label));
    let y_shown = layout
        .y_axis
        .labels(size, |value| texts.height(&y_formatter.write(value)));
    let x_labels = x_shown
        .iter()
        .map(|shown| (shown.at, rows[shown.index].label.clone()));
    let x_labels: Vec<_> = x_labels.collect();
    let y_labels: Vec<_> = y_shown
        .iter()
        .map(|shown| {
            (
                shown.at,
                y_formatter.write(layout.y_axis.ticks[shown.index].value),
            )
        })
        .collect();

    let is_stacked = series.len() > 1;
    let parts = layout.bars.into_iter().zip(&series).enumerate();
    let parts = parts.map(|(position, (bars, series))| {
        rsx! {
            BarPart {
                key: "{series.key}",
                id: "recharts-bar-{chart.number}-{position}",
                bars,
                color_var: series.color_var.clone(),
                is_stacked,
                animate,
            }
        }
    });
    let layers = Layers {
        grid: Some(grid(plot, &layout.y_axis.lines(plot, &y_shown), EDGE)),
        bar_cursor: Some(rsx! {
            BarCursor {
                chart: chart.clone(),
                field: layout.field.clone(),
                band: layout.band,
                fill: "var(--kng-surface-hover)",
            }
        }),
        bars: (!rows.is_empty()).then(|| rsx! { {parts} }),
        axes: Some(axes(plot, x_labels.len(), y_labels.len(), EDGE)),
        labels: Some(labels(plot, x_labels, y_labels, FAINT)),
        ..Layers::default()
    };
    let starts: Vec<f64> = rows.iter().map(|row| row.x).collect();
    let onclick = use_callback(move |index: usize| {
        if let (Some(on_bucket_click), Some(start)) = (on_bucket_click, starts.get(index)) {
            on_bucket_click.call(*start);
        }
    });
    let text_of = move |index: usize| {
        let Some(row) = rows.get(index) else {
            return TipText::default();
        };
        let filled = series.iter().filter(|series| row.value(&series.key) > 0.0);
        TipText {
            title: row.label.clone(),
            rows: filled
                .map(|series| ChartTooltipRow {
                    label: series.label.clone(),
                    value: y_formatter.write(row.value(&series.key)),
                    color_var: Some(series.color_var.clone()),
                })
                .collect(),
        }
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

/// The parts of all bars that have one color.
#[component]
fn BarPart(id: String, bars: Bars, color_var: String, is_stacked: bool, animate: bool) -> Element {
    let drawn = use_motion(bars, animate).state;
    let faults = use_hook(Faults::here);
    if drawn.0.iter().any(|bar| !bar.area.is_finite()) {
        faults.tell("charts", "bar_not_finite");
    }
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
                                        fill: "var({color_var})",
                                        stroke: "var(--kng-surface-raised)",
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use kangentic_ui_common::faults::provide_faults;

    use super::super::layout::Bar;
    use super::super::shapes::Area;
    use super::*;

    #[test]
    fn a_bar_with_no_place_says_so_and_an_empty_one_does_not() {
        #[derive(Clone, Default)]
        struct Told(Rc<RefCell<Vec<(&'static str, &'static str)>>>);

        impl PartialEq for Told {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }

        #[component]
        fn App(told: Told, heights: Vec<f64>) -> Element {
            provide_faults(Faults::new(move |part, fault| {
                told.0.borrow_mut().push((part, fault));
            }));
            let bar = |height: f64| Bar {
                bucket: height,
                area: Area {
                    x: 1.0,
                    y: 2.0,
                    width: 3.0,
                    height,
                },
                ground: 0.0,
            };
            let bars = Bars(heights.into_iter().map(bar).collect());
            rsx! {
                svg {
                    BarPart { id: "bars", bars, color_var: "--kng-a", is_stacked: false, animate: false }
                }
            }
        }

        let told_with = |heights: Vec<f64>| {
            let told = Told::default();
            let props = AppProps {
                told: told.clone(),
                heights,
            };
            VirtualDom::new_with_props(App, props).rebuild_in_place();
            told.0.take()
        };
        assert_eq!(told_with(vec![0.0, 12.0]), []);
        let told = told_with(vec![12.0, f64::NAN]);
        assert_eq!(told, [("charts", "bar_not_finite")]);
    }
}
