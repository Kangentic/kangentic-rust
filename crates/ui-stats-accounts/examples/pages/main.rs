//! The usage dashboard, the settings and the accounts, each on its own with made-up data.

mod charts;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};
use serde::Deserialize;

use charts::{CaseChart, Drawing, Input};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![Page {
        name: "charts",
        show: Charts,
    }];
    rsx! {
        Pages { pages }
    }
}

fn cases() -> Vec<Input> {
    #[derive(Deserialize)]
    struct Recorded {
        input: Input,
    }
    let recorded: Vec<Recorded> =
        serde_json::from_str(include_str!("../../fixtures/drawn/charts.json")).unwrap_or_default();
    recorded.into_iter().map(|recorded| recorded.input).collect()
}

/// The same chart a while later: what was first is gone, and the values are others.
fn later(mut input: Input) -> Input {
    match &mut input.drawing {
        Drawing::Bar { rows, .. } => {
            rows.reverse();
            let times: Vec<f64> = rows.iter().rev().map(|row| row.x).collect();
            for (row, x) in rows.iter_mut().zip(times) {
                row.x = x;
            }
            rows.pop();
        }
        Drawing::Area { points, .. } | Drawing::Spark { points } => {
            let values: Vec<f64> = points.iter().rev().map(|point| point.y).collect();
            for (point, y) in points.iter_mut().zip(values) {
                point.y = y;
            }
        }
        Drawing::Donut { slices, .. } => slices.reverse(),
    }
    input
}

/// The page of `examples/original/charts.html`, and a button that changes the numbers. The bucket that was
/// clicked last shows in `data-clicked`.
#[component]
fn Charts() -> Element {
    let mut is_later = use_signal(|| false);
    let mut clicked = use_signal(String::new);
    let cases = use_hook(cases);
    rsx! {
        button {
            class: "fixed right-2 bottom-2 z-20 text-xs text-fg-muted",
            onclick: move |_| is_later.toggle(),
            "Other numbers"
        }
        div {
            class: "flex flex-wrap gap-4 p-4 h-screen overflow-y-auto",
            "data-clicked": "{clicked}",
            for input in cases {
                div {
                    key: "{input.name}",
                    style: "width: {input.width}px; height: {input.height}px;",
                    "data-case": "{input.name}",
                    CaseChart {
                        input: if is_later() { later(input.clone()) } else { input.clone() },
                        animate: true,
                        onclicked: move |bucket: f64| clicked.set(bucket.to_string()),
                    }
                }
            }
        }
    }
}
