//! Scenes that move by themselves under `loop=1`.
use serde_json::Value;

use crate::expect::expect;
use crate::frame::Demo;
use crate::scenes::{scenes, text, value};

/// The pauses and ways of the pointer are divided by this, so that a cycle fits into a test. What the app itself needs stays as long.
pub const RATE: u32 = 8;
/// How long a player may take to begin.
pub const BEGINS: u64 = 15_000;

pub fn steps(scene: &'static Value) -> &'static [Value] {
    scene["choreography"].as_array().map_or(&[], Vec::as_slice)
}

/// Whether one of its steps is of this kind, such as `cut`.
pub fn has_step(scene: &'static Value, kind: &str) -> bool {
    steps(scene).iter().any(|step| step.get(kind).is_some())
}

/// The scenes with steps.
pub fn moving() -> impl Iterator<Item = &'static Value> {
    scenes().filter(|scene| !steps(scene).is_empty())
}

/// A scene that ends on its pose holds it. One with steps after it, or without a pose, plays them again and again.
pub fn plays_a_cycle(scene: &'static Value) -> bool {
    let pose = steps(scene)
        .iter()
        .position(|step| step.get("pose").is_some());
    !steps(scene).is_empty() && pose.is_none_or(|place| place + 1 < steps(scene).len())
}

/// How long the first cycle may take. A recorded turn of an agent has its own time, which no rate makes shorter.
pub fn first_cycle(scene: &'static Value) -> u64 {
    let turn = value("sendTurnTimeout").as_u64().expect("milliseconds");
    60_000 + if has_step(scene, "send") { turn } else { 0 }
}

/// What sets the rate, when it runs before the scripts of the frame.
pub fn rate_script(rate: f64) -> String {
    format!("window.__demoChoreographyRate = {rate};")
}

/// Has to come before the page is loaded.
#[track_caller]
pub fn set_rate(demo: &Demo, rate: f64) {
    demo.page.add_init_script(&rate_script(rate));
}

/// Opens the scene in its loop, at the rate of the tests.
#[track_caller]
pub fn open_loop(demo: &Demo, scene: &str) {
    set_rate(demo, f64::from(RATE));
    demo.goto_ready(&[("view", scene), ("embed", "1"), ("loop", "1")]);
}

#[track_caller]
pub fn is_playing(demo: &Demo) {
    expect(&demo.root())
        .timeout(BEGINS)
        .to_have_attribute("data-demo-choreography", "playing");
}

/// Waits for the end of the first cycle.
#[track_caller]
pub fn ends_first_cycle(demo: &Demo, scene: &'static Value) {
    expect(&demo.root())
        .timeout(first_cycle(scene))
        .to_have_attribute("data-demo-cycles", "1");
}

/// A cycle that ends on something else than it began with says so in the console, and stops.
#[track_caller]
pub fn has_not_stopped(demo: &Demo) {
    expect(&demo.root())
        .not()
        .to_have_attribute("data-demo-choreography", "stopped");
}

pub fn name(scene: &'static Value) -> &'static str {
    text(&scene["name"])
}
