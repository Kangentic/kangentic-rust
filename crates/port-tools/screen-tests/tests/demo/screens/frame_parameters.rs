//! What the words of an address do, and what the build gives to the site beside the frame.
use std::time::Duration;

use serde_json::{Value, json};

use super::scene_boots::board;
use crate::expect::{expect, poll};
use crate::frame::{Demo, encode_state, expect_no_errors};
use crate::locator::Find;
use crate::page::console_errors;
use crate::runner::File;
use crate::scenes::{scene, scenes};

pub const FILE: File = File::free(&[
    (
        "scenes.json is served unhashed, matches the registry, and names the build version",
        list_of_scenes,
    ),
    (
        "embed=1 hides the OS window controls; without it they render",
        window_controls,
    ),
    (
        "theme=sand adds theme-sand to <html>; theme=night leaves no theme- class",
        themes,
    ),
    (
        "both product ids resolve, and every spelling the site may have written still lands",
        old_names_of_themes,
    ),
    (
        "a scene the site embeds under its earlier name lands on the renamed one",
        old_name_of_a_scene,
    ),
    (
        "view=nope renders the error card, logs the unknown scene, and never marks ready",
        unknown_scene,
    ),
    (
        "state= alone opens the task window with no registry scene involved",
        state_alone,
    ),
    (
        "the build carries production semantics: no dev badge, no dev-only store exposure",
        nothing_for_developers,
    ),
    (
        "the emitted config-shape guard omits a block with no populated default",
        blocks_of_the_settings,
    ),
    (
        "the board scene makes no request off the serving origin",
        own_origin,
    ),
])
.lasting(Duration::from_secs(30));

#[track_caller]
fn open_still(demo: &Demo, scene: &str) {
    demo.goto_ready(&[("view", scene), ("embed", "1"), ("still", "1")]);
}

/// The site reads this list, so that it never has an old one.
fn list_of_scenes() {
    let demo = Demo::open();
    open_still(&demo, "board");
    let (served, version): (Value, String) = demo.page.read(
        "(address) => fetch(address).then((answer) => answer.json()).then((list) => [list, window.__demoVersion])",
        format!("{}scenes.json", demo.server.address()),
    );
    assert_eq!(served["frame"], json!({ "width": 1600, "height": 1000 }));
    assert_eq!(served["version"], version);
    let listed = served["scenes"].as_array().expect("the scenes");
    let of = |scene: &Value| (scene["name"].clone(), scene["reach"].clone());
    let names: Vec<(Value, Value)> = listed.iter().map(of).collect();
    assert_eq!(names, scenes().map(of).collect::<Vec<_>>());
    for scene in listed {
        let words = scene["alt"].as_str().unwrap_or_default();
        assert!(!words.trim().is_empty(), "{} has no words", scene["name"]);
    }
}

fn window_controls() {
    let demo = Demo::open();
    let controls = demo.page.get_by_test_id("window-controls");
    open_still(&demo, "board");
    expect(&controls).to_be_hidden();
    demo.goto_ready(&[("view", "board"), ("still", "1")]);
    expect(&controls).to_be_visible();
}

#[track_caller]
fn themes_with(demo: &Demo, theme: &str) -> Vec<String> {
    demo.goto_ready(&[
        ("view", "board"),
        ("theme", theme),
        ("embed", "1"),
        ("still", "1"),
    ]);
    demo.page.read(
        "() => [...document.documentElement.classList].filter((name) => name.startsWith('theme-'))",
        Value::Null,
    )
}

fn themes() {
    let demo = Demo::open();
    assert!(themes_with(&demo, "sand").contains(&"theme-sand".to_owned()));
    // The usual one has no name.
    assert_eq!(themes_with(&demo, "night"), [""; 0]);
}

/// The site has written each of these at some time, and its pages stay.
fn old_names_of_themes() {
    let demo = Demo::open();
    for (asked, wanted) in [
        ("clay", "theme-clay"),
        ("rust", "theme-rust"),
        ("kangentic", "theme-clay"),
        ("kangentic-light", "theme-clay"),
        ("kangentic-dark", "theme-rust"),
    ] {
        assert_eq!(themes_with(&demo, asked), [wanted], "{asked}");
    }
}

fn old_name_of_a_scene() {
    let demo = Demo::open();
    open_still(&demo, "settings-memory");
    expect(&demo.root()).to_have_attribute("data-demo-scene", "settings-knowledgeGraph");
    expect(&demo.error_card()).to_have_count(0);
}

fn unknown_scene() {
    let demo = Demo::open();
    demo.goto(&[("view", "nope"), ("embed", "1"), ("still", "1")]);
    expect(&demo.error_card()).to_be_visible();
    expect(&demo.error_card()).to_contain_text("Unknown scene \"nope\"");
    poll(console_errors).until(|all| all.iter().any(|error| error.contains("Unknown scene")));
    // The app behind the card starts all the same, with nothing in it.
    expect(&demo.page.locator("#root > *").first()).to_be_attached();
    for name in ["data-demo-ready", "data-demo-scene"] {
        expect(&demo.root()).not().to_have_some_attribute(name);
    }
}

fn state_alone() {
    let demo = Demo::open();
    let state = encode_state(&json!({ "config": scene("task")["config"] }));
    demo.goto_ready(&[("state", &state), ("embed", "1"), ("still", "1")]);
    expect(&demo.root()).to_have_attribute("data-demo-scene", "state");
    let name = demo.page.evaluate("() => window.__demoBoot.sceneName");
    assert_eq!(name, Value::Null);
    let title = demo.page.get_by_test_id("task-title-text");
    expect(&title).to_have_text("Extract auth middleware");
    expect_no_errors();
}

/// The page of the screen tests draws the same app, and has these names for the tests.
fn nothing_for_developers() {
    let demo = Demo::open();
    open_still(&demo, "board");
    expect(&demo.page.get_by_test_id("titlebar-dev-badge")).to_have_count(0);
    let names: Vec<String> = demo.page.read(
        "() => ['__zustandStores', '__kangenticTestModules', '__portSpecFill'].filter((name) => name in window)",
        Value::Null,
    );
    assert_eq!(names, [""; 0]);
}

/// `state=` has to name all fields of a block. This is the list of them, and a setting without fields is not in it.
fn blocks_of_the_settings() {
    let demo = Demo::open();
    open_still(&demo, "board");
    let blocks = demo.page.evaluate("() => window.__demoConfigShape");
    let fields = blocks["monitor"].as_array().expect("a block with fields");
    assert!(fields.contains(&json!("layout")), "{fields:?}");
    // An empty map, a text, and nothing.
    for name in ["workspaceByProject", "theme", "commandTerminalWorkspace"] {
        assert!(blocks.get(name).is_none(), "{name}");
    }
}

fn own_origin() {
    let demo = Demo::open();
    let asked = demo.requests();
    open_still(&demo, "board");
    board(&demo);
    let all = asked.containing("");
    assert!(!all.is_empty(), "nothing was heard");
    let origin = demo.page.evaluate("() => `${location.origin}/`");
    let origin = origin.as_str().expect("a text");
    for address in all {
        assert!(address.starts_with(origin), "{address}");
    }
}
