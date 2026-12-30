//! The parts that belong to the app's own program, from the outside.
#![cfg(not(target_family = "wasm"))]
#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

#[path = "../../examples/pages/fake_app.rs"]
mod fake_app;
mod install;
mod machinery;
mod page;
#[path = "../../../../renderer/components/settings/panel/tests/drawn/pieces.rs"]
mod pieces;
mod preload;
mod screens;
mod tools;
mod worker;

/// What the original returned in each case of a recording, for a test that looks at a part of it.
fn outputs(name: &str) -> Vec<serde_json::Value> {
    let file = format!("{}/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let recording = std::fs::read_to_string(file).unwrap();
    let recording: serde_json::Value = serde_json::from_str(&recording).unwrap();
    let cases = recording["cases"].as_array().unwrap().iter();
    cases.map(|case| case["output"].clone()).collect()
}
