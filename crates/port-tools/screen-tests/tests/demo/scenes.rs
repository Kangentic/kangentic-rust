//! What the demo's scenes and its sample install are, from `tests/demo/data.ts`.
use std::fs;
use std::sync::OnceLock;

use serde_json::Value;

use crate::steps::{from_script, root};

fn data() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let text = fs::read_to_string(from_script("DEMO_TEST_DATA")).expect("the scenes are there");
        serde_json::from_str(&text).expect("they are JSON")
    })
}

/// One part of it, such as `plan`.
pub fn value(name: &str) -> &'static Value {
    data()
        .get(name)
        .unwrap_or_else(|| panic!("tests/demo/data.ts hands over no {name}"))
}

/// One of the lists, such as `sessions`.
pub fn list(name: &str) -> &'static [Value] {
    value(name)
        .as_array()
        .unwrap_or_else(|| panic!("{name} is no list"))
}

/// The id with this name in the sample install, such as `TASK_MIDDLEWARE`.
pub fn id(name: &str) -> &'static str {
    text(&data()["ids"][name])
}

pub fn text(value: &'static Value) -> &'static str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{value} is no text"))
}

pub fn scene(name: &str) -> &'static Value {
    let scene = &data()["scenes"][name];
    assert!(scene.is_object(), "there is no scene {name}");
    scene
}

/// All of them, in their order.
pub fn scenes() -> impl Iterator<Item = &'static Value> {
    let all = data()["scenes"].as_object().expect("the scenes");
    all.values()
}

/// A file of `tests/captures/fixtures/demo/`.
pub fn fixture(name: &str) -> Value {
    let file = root().join("tests/captures/fixtures/demo").join(name);
    let text = fs::read_to_string(&file)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", file.display()));
    serde_json::from_str(&text).expect("it is JSON")
}
