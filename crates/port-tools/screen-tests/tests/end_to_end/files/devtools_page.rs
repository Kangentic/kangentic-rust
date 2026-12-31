//! Each question of the inspection server that needs the app's page, and those that need nothing else. An agent that measures or clicks
//! through it would otherwise report what is not on the screen. No agent and no shell runs.
//!
//! A stand-in for the port's window gives the server its page here. It has no menu of the system.
use std::fs;

use serde_json::{Value, json};

use crate::board::create_project;
use crate::devtools::{Asked, has, list, lockfile, settings};
use crate::expect::{expect, poll};
use crate::folders::{Data, Project};
use crate::http::encoded;
use crate::locator::Find;
use crate::program::{App, is_port};
use crate::runner::File;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[(
    "each question about the page has an answer",
    answers_about_the_page,
)])
.with_tools();

const SUITE: &str = "devtools-page";
const CARD: &str = "Looked at by a tool";
const LANE: &str = "[data-swimlane-name=\"To Do\"]";
const FIELD: &str = "input[placeholder=\"Task title\"]";

/// Claims that an answer is a picture.
#[track_caller]
fn is_picture(answer: &Value) {
    let start = answer["base64"].as_str().unwrap_or_default();
    assert!(
        answer["mode"] == "inline" && start.starts_with("iVBORw0KGgo"),
        "{} {start:.40}",
        answer["mode"]
    );
}

fn answers_about_the_page() {
    set_timeout(120_000);
    let (data, project) = (Data::new(SUITE), Project::new(SUITE));
    data.write_settings(&settings());
    let app = App::start(&data);
    create_project(&app, &project);
    let page = app.page();
    let asked = Asked::of(&project);
    let has_page = || lockfile(&project).map(|file| Asked::new(&file).ask("/info").body);
    poll(|| has_page().is_some_and(|info| info["mainWindowAttached"] == true))
        .timeout(10_000)
        .to_be(true);

    let get = |route: &str| asked.ask(route).body;
    let post = |route: &str, body: Value| asked.post(route, &body).body;
    let (lane, lanes) = (encoded(LANE), encoded("[data-swimlane-name]"));

    let place = project.path().display().to_string();
    has(
        &get("/info"),
        &json!({ "sessionIds": [], "evalEnabled": true, "worktreePath": place }),
    );
    let card = json!({ "title": CARD, "description": "x", "column": "To Do" });
    has(
        &post(
            "/command",
            json!({ "command": "create_task", "params": card }),
        ),
        &json!({ "success": true, "data": { "title": CARD, "column": "To Do" } }),
    );
    expect(&page.get_by_text(CARD).first()).to_be_visible();
    has(
        &post("/command", json!({ "command": "list_tasks", "params": {} })),
        &json!({ "success": true, "data": [{ "title": CARD }] }),
    );
    let script = "[1 + 1, document.visibilityState, location.protocol.length > 0]";
    has(
        &post("/eval", json!({ "expression": script })),
        &json!({ "value": [2, "visible", true] }),
    );
    is_picture(&get("/screenshot?format=png"));
    is_picture(&get(&format!("/screenshot-element?selector={lane}")));
    let markup = get(&format!("/dom?selector={lane}"));
    let html = markup["outerHTML"].as_str().unwrap_or_default();
    assert!(
        markup["selector"] == LANE && html.contains("Add task"),
        "{markup}"
    );
    let count = page.locator("[data-swimlane-name]").count();
    let found = get(&format!("/query-all?selector={lanes}"));
    let elements = list(&found, "elements");
    assert_eq!(elements.len(), count);
    has(
        &elements[0],
        &json!({ "attributes": { "data-swimlane-name": "To Do" } }),
    );
    has(
        &get(&format!("/computed-style?selector={lane}")),
        &json!({ "computedStyle": { "display": "flex" } }),
    );
    let place = get(&format!("/bounding-box?selector={lane}"));
    assert!(
        place["height"].as_f64().is_some_and(|height| height > 0.0),
        "{place}"
    );
    let places = get(&format!("/bounding-box-all?selector={lanes}"));
    assert_eq!(list(&places, "elements").len(), count);
    assert!(!list(&get("/accessibility-tree"), "nodes").is_empty());
    get("/mutations");
    get("/react-tree?maxDepth=4");
    get("/react-recent-renders");
    let logged = "Logged for a tool";
    let script = format!("console.info('{logged}')");
    post("/eval", json!({ "expression": script }));
    // The line reaches the server on its own way, and can come after the answer.
    poll(|| {
        let lines = get("/console");
        let lines = lines.as_array();
        lines.is_some_and(|lines| lines.iter().any(|line| line["text"] == logged))
    })
    .to_be(true);
    get("/renderer-state");
    get("/store-state?store=board&path=tasks");
    get("/terminal-state");
    let lag = get("/event-loop-lag");
    assert!(
        lag["main"]["monitoring"] == true && lag["diagnostics"]["byDiagnostic"].is_array(),
        "{lag}"
    );
    get("/pty-pipeline");
    get("/memory-census");
    get("/engine-state");
    post("/wait", json!({ "selector": LANE, "timeoutMs": 2000 }));

    // Real input: the button opens the dialog, the field takes the text, and the key asks to close it.
    let mark = format!(
        "[...document.querySelectorAll('{LANE} button')].find((one) => one.textContent.includes('Add task')).setAttribute('data-asked', '1')"
    );
    post("/eval", json!({ "expression": mark }));
    post("/click", json!({ "selector": "[data-asked]" }));
    let title = page.locator(FIELD);
    expect(&title).to_be_visible();
    post(
        "/type",
        json!({ "selector": FIELD, "text": "Typed by a tool" }),
    );
    expect(&title).to_have_value("Typed by a tool");
    post(
        "/script",
        json!({ "steps": [{ "type": "wait", "selector": LANE }] }),
    );
    post("/keypress", json!({ "keys": "Escape" }));
    expect(&page.get_by_text("Discard unsaved changes?")).to_be_visible();
    post(
        "/drag",
        json!({ "fromSelector": LANE, "toSelector": LANE, "steps": 3 }),
    );
    let dropped = project.path().join("dropped.txt");
    fs::write(&dropped, "dropped").expect("a file to drop");
    has(
        &post(
            "/drop-files",
            json!({ "selector": LANE, "paths": [dropped] }),
        ),
        &json!({ "dropped": 1 }),
    );
    // It opens a menu of the system, names it and closes it again.
    let menu = if is_port() {
        json!({ "opened": false })
    } else {
        json!({ "opened": true, "kind": "edit", "closed": true })
    };
    has(
        &post("/click", json!({ "selector": LANE, "button": "right" })),
        &json!({ "nativeMenu": menu }),
    );

    // `ok` is said before it ends, so what counts is that nobody answers afterwards and that no other app came up instead.
    post("/quit", json!({}));
    asked.keep(SUITE);
    app.wait_until_closed(&page, 15_000);
    poll(|| lockfile(&project).is_none())
        .timeout(15_000)
        .to_be(true);
    pause(3_000);
    assert!(lockfile(&project).is_none());

    // The original's page has its stores for the tools under its dev server only, and the port has sessions only where it may start agents.
    let known: &[&str] = if is_port() {
        &[
            "/terminal-state",
            "/pty-pipeline",
            "/memory-census",
            "/engine-state",
        ]
    } else {
        &["/renderer-state", "/store-state"]
    };
    assert_eq!(asked.refused(), known);
}
