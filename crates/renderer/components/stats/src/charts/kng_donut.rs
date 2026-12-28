use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;

use super::chart_tooltip::{ChartTooltipRow, TipText, draw_tip};
use super::layout::{RingLayout, Sectors, Size};
use super::motion::use_ring_motion;
use super::number::text;
use super::pointing::Spot;
use super::shapes::{Area, Point, sector};
use super::stage::{Chart, Format, Layers, Spots, Stage, Tips, use_chart, use_room};
use crate::use_stats_data::DonutSlice;

/// A ring with a value in the middle.
#[component]
pub fn KngDonut(
    slices: Vec<DonutSlice>,
    center_value: String,
    center_label: String,
    value_formatter: Format,
    /// What the tooltip calls the value, "tokens" unless it is given.
    value_label: Option<String>,
    aria_label: String,
    /// The slice the pointer is on, here or in the list beside the ring. The others fade.
    #[props(!optional)]
    highlighted_slice_id: Option<String>,
    /// Hears of the pointer on a slice.
    on_slice_hover: Option<EventHandler<Option<String>>>,
    /// False while the window changes its size.
    #[props(default = true)]
    animate: bool,
) -> Element {
    let room = use_room();
    let value_label = value_label.unwrap_or_else(|| t!("tokens").to_string());
    let chart = room.draw(|size| {
        rsx! {
            RingStage {
                size,
                slices,
                value_formatter,
                value_label,
                highlighted_slice_id,
                on_slice_hover,
                animate,
            }
        }
    });
    rsx! {
        div { class: "relative h-full w-full", role: "img", aria_label,
            {chart}
            div { class: "absolute inset-0 flex flex-col items-center justify-center pointer-events-none",
                span { class: "text-fg font-semibold text-sm tabular-nums", "{center_value}" }
                Tooltip {
                    label: center_label.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "text-fg-faint text-[11px] max-w-[70%] truncate pointer-events-auto",
                            ..tip,
                            "{center_label}"
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn RingStage(
    size: Size,
    slices: Vec<DonutSlice>,
    value_formatter: Format,
    value_label: String,
    #[props(!optional)] highlighted_slice_id: Option<String>,
    on_slice_hover: Option<EventHandler<Option<String>>>,
    animate: bool,
) -> Element {
    let chart = use_chart();
    let layout = RingLayout::new(size, &slices);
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
                    slices: slices.clone(),
                    highlighted_slice_id,
                    on_slice_hover,
                    animate,
                }
            }
        }),
        ..Layers::default()
    };
    let text_of = move |index: usize| {
        slices
            .get(index)
            .map_or_else(TipText::default, |slice| TipText {
                title: slice.label.clone(),
                rows: vec![ChartTooltipRow {
                    label: value_label.clone(),
                    value: value_formatter.write(slice.value),
                    color_var: Some(slice.color_var.clone()),
                }],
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
    slices: Vec<DonutSlice>,
    #[props(!optional)] highlighted_slice_id: Option<String>,
    on_slice_hover: Option<EventHandler<Option<String>>>,
    animate: bool,
) -> Element {
    let RingLayout {
        center,
        inner,
        outer,
        sectors,
    } = layout;
    let look = (slices.clone(), highlighted_slice_id.clone(), animate);
    let Sectors(drawn) = use_ring_motion(sectors, animate, look).state;
    let active = chart.seen(slices.len()).index;
    let count = drawn.len();
    let id = chart.number;
    // The original asks the sector for its `id`, which a sector does not have. So the list beside the ring never
    // hears which slice the pointer is on.
    let hear = move |_| {
        if let Some(on_slice_hover) = on_slice_hover {
            on_slice_hover.call(None);
        }
    };
    let parts = drawn.into_iter().zip(slices).zip(spots).enumerate();
    let parts =
        parts.filter(|(_, ((part, _), _))| part.start != 0.0 || part.end != 0.0 || count == 1);
    let parts = parts.map(|(index, ((part, slice), at))| {
        let is_faded = highlighted_slice_id
            .as_ref()
            .is_some_and(|highlighted| *highlighted != slice.id);
        let (entered, left, clicked) = (chart.clone(), chart.clone(), chart.clone());
        rsx! {
            g {
                key: "{index}",
                class: "recharts-layer recharts-pie-sector",
                tabindex: "-1",
                onmouseenter: move |_| {
                    entered.enter(Spot { index, at });
                    hear(());
                },
                onmouseleave: move |_| {
                    left.exit();
                    hear(());
                },
                onclick: move |_| clicked.click(Spot { index, at }),
                g { class: if active == Some(index) { "recharts-layer recharts-active-shape" } else { "recharts-layer recharts-shape" },
                    if part.start != part.end {
                        path {
                            class: "recharts-sector",
                            stroke: "var(--kng-surface-raised)",
                            stroke_width: "2",
                            fill: "var({slice.color_var})",
                            fill_opacity: if is_faded { "0.35" } else { "1" },
                            "cx": text(center.x),
                            "cy": text(center.y),
                            "name": "{slice.label}",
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
