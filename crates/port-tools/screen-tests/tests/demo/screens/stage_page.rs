//! Opened directly, the demo shows its frame on a stage of its own, which makes it fit into the window.
use std::time::Duration;

use serde_json::Value;

use crate::expect::{expect, poll};
use crate::frame::{Demo, SITE_FRAME, USUAL, expect_no_errors};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Open;
use crate::runner::File;
use crate::server::Gate;

pub const FILE: File = File::free(&[
    (
        "opened directly, the page hosts the frame at the site size and scales it to the window",
        fits_the_window,
    ),
    (
        "opened directly, the page says that it is loading until the frame is ready",
        says_that_it_loads,
    ),
    (
        "opened directly on a light theme, the page is toned light for the stage",
        light_theme,
    ),
])
.lasting(Duration::from_secs(30));

/// Goes there as somebody with a link does.
#[track_caller]
fn open_directly(words: &str) -> Demo {
    let demo = Demo::open_with(&Open {
        size: Some((1280, 720)),
        ..USUAL
    });
    demo.page
        .goto(&format!("{}?{words}", demo.server.address()));
    demo
}

fn frame(demo: &Demo) -> Locator {
    demo.page.frame_locator("iframe#stage").locator("html")
}

#[track_caller]
fn is_ready(demo: &Demo) {
    expect(&frame(demo))
        .timeout(20_000)
        .to_have_attribute("data-demo-ready", "1");
}

#[track_caller]
fn address(demo: &Demo) -> String {
    demo.page.read("() => location.href", Value::Null)
}

fn fits_the_window() {
    let demo = open_directly("view=board");
    poll(|| address(&demo)).until(|address| address.ends_with("stage.html?view=board"));
    let stage = demo.page.locator("iframe#stage");
    expect(&stage).to_have_attribute("src", pattern("[?&]stage=0", ""));
    is_ready(&demo);
    let size: (u32, u32) = serde_json::from_value(
        stage.evaluate("(frame) => [frame.offsetWidth, frame.offsetHeight]"),
    )
    .expect("two sides");
    assert_eq!(size, SITE_FRAME);
    let shown = || -> f64 {
        demo.page.read(
            "() => Number(document.documentElement.getAttribute('data-stage-scale'))",
            Value::Null,
        )
    };
    // The page writes it with three digits, and tells the frame all of them.
    let told = || -> f64 {
        let scale = frame(&demo)
            .evaluate("(root) => Number(root.style.getPropertyValue('--demo-pointer-scale'))");
        scale.as_f64().unwrap_or(f64::NAN)
    };
    let scale = shown();
    assert!((scale - 0.72).abs() < 0.005, "{scale}");
    poll(told).until(|told| (told - scale).abs() < 0.001);
    demo.page.set_viewport_size(800, 900);
    poll(shown).to_be(0.5);
    poll(told).until(|told| (told - 0.5).abs() < 0.0005);
    expect_no_errors();
}

fn says_that_it_loads() {
    let demo = Demo::open();
    let gate = Gate::default();
    let held = gate.clone();
    demo.server.answer(move |path| {
        if path.ends_with(".wasm") {
            held.wait();
        }
        None
    });
    // The held file belongs to the frame. The page would wait for it before it counts as loaded.
    demo.start_address(&format!("{}?view=board", demo.server.address()));
    let loading = demo.page.get_by_role(&Role::of("status"));
    let loading = loading.having_text("Loading the demo");
    expect(&loading).to_be_visible();
    gate.open();
    is_ready(&demo);
    expect(&loading).to_have_count(0);
}

/// Around the frame there is an edge, which would look like a hole if it were dark.
fn light_theme() {
    let demo = open_directly("view=board&theme=clay");
    poll(|| address(&demo)).until(|address| address.contains("stage.html?"));
    expect(&demo.root()).to_have_attribute("data-tone", "light");
    is_ready(&demo);
    expect_no_errors();
}
