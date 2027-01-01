//! The page that shows a canvas, served as the app's own server serves it, and what the app asks of it. The files of
//! `screens/` that begin with `artifact_viewer_` share it. `scripts/port-spec.mjs` builds that page for them.
use std::path::PathBuf;

use kangentic_browser_page::Route;
use serde_json::{Map, Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator};
use crate::page::{Open, Page};
use crate::steps::from_script;

pub const ORIGIN: &str = "http://artifact-host.invalid";
/// How far the app's floating controls reach into the canvas.
pub const INSETS_TOP: f64 = 38.0;
pub const INSETS_BOTTOM: f64 = 52.0;

/// The script the app's server puts into each board, put together as `board_script.rs` of the artifacts crate does.
pub fn board_script() -> String {
    let reporter = include_str!("../../../main/artifacts/src/scripts/board-height-reporter.js");
    let gestures = include_str!("../../../main/artifacts/src/scripts/board-gestures.js");
    let script: String = reporter.lines().chain(gestures.lines()).collect();
    format!(
        "<script>(()=>{{{}}})();</script>",
        script.replace("__TARGET__", "\"*\"")
    )
}

pub fn token() -> String {
    "a".repeat(48)
}

/// Answers for the server: the page's own files, and for every other path what `artifact` says, or nothing.
#[track_caller]
pub fn serve(
    page: &Page,
    artifact: impl Fn(&str) -> Option<(&'static str, Vec<u8>)> + Send + Sync + 'static,
) {
    let folder = PathBuf::from(from_script("PORT_SPEC_VIEWER"));
    page.route(
        |request| request.url.starts_with(ORIGIN),
        move |route: Route| {
            let path = route.request.url.trim_start_matches(ORIGIN);
            let path = path.split('?').next().unwrap_or_default();
            let found = if let Some(name) = path.strip_prefix("/viewer/") {
                let kind = match name.rsplit('.').next() {
                    Some("html") => "text/html; charset=utf-8",
                    Some("js") => "text/javascript; charset=utf-8",
                    Some("css") => "text/css; charset=utf-8",
                    _ => "application/octet-stream",
                };
                std::fs::read(folder.join(name))
                    .ok()
                    .map(|body| (kind, body))
            } else {
                artifact(path)
            };
            let (status, kind, body) = match found {
                Some((kind, body)) => (200, kind, body),
                None => (404, "text/plain", Vec::new()),
            };
            // It only fails when the page is gone, and then the case tells it.
            let _ = route.fulfill(status, kind, &body);
        },
    );
}

/// Loads the page, which has shown nothing yet, with `query` behind its token.
#[track_caller]
pub fn load_viewer(page: &Page, query: &str) {
    let token = token();
    page.goto(&format!("{ORIGIN}/viewer/index.html?a={token}{query}"));
}

/// Asks the page something, as the app does.
#[track_caller]
pub fn call(page: &Page, method: &str, arguments: &Value) -> Value {
    page.evaluate_with(
        "([method, given]) => window.__kngViewer[method](...given)",
        json!([method, arguments]),
    )
}

/// What the app's long poll reads now. It answers at once when any are queued, and else waits for the next one.
#[track_caller]
pub fn events(page: &Page) -> Vec<Value> {
    let events = call(page, "next", &json!([]));
    events.as_array().cloned().unwrap_or_default()
}

pub fn kind(event: &Value) -> &str {
    event["type"].as_str().unwrap_or_default()
}

pub fn kinds(events: &[Value]) -> Vec<String> {
    events.iter().map(|event| kind(event).to_owned()).collect()
}

#[track_caller]
pub fn view(page: &Page) -> Value {
    call(page, "getView", &json!([]))
}

/// A number of a view.
#[track_caller]
pub fn number(view: &Value, name: &str) -> f64 {
    let number = view[name].as_f64();
    number.unwrap_or_else(|| panic!("{view} has no number `{name}`"))
}

/// A board of a canvas that a test serves.
#[derive(Clone)]
pub struct Board {
    pub file: String,
    title: String,
    width: u32,
    pub body: String,
    options: Option<Value>,
}

impl Board {
    pub fn new(file: &str, title: &str, width: u32) -> Self {
        Self {
            file: file.to_owned(),
            title: title.to_owned(),
            width,
            body: format!("<div style=\"height:100px\">{title}</div>"),
            options: None,
        }
    }

    /// A page that is a block this tall.
    pub fn tall(mut self, height: u32) -> Self {
        self.body = format!("<div style=\"height:{height}px\">{}</div>", self.title);
        self
    }

    pub fn body(mut self, body: &str) -> Self {
        body.clone_into(&mut self.body);
        self
    }

    pub fn options(mut self, options: Value) -> Self {
        self.options = Some(options);
        self
    }

    fn listed(&self) -> Value {
        let mut listed = Map::new();
        listed.insert("file".to_owned(), json!(self.file));
        listed.insert("title".to_owned(), json!(self.title));
        listed.insert("width".to_owned(), json!(self.width));
        if let Some(options) = &self.options {
            listed.insert("options".to_owned(), options.clone());
        }
        Value::Object(listed)
    }
}

/// The page of a board as the server answers it.
pub fn board_page(body: &str) -> Vec<u8> {
    let script = board_script();
    format!("<!doctype html><html><body style=\"margin:0\">{body}{script}</body></html>")
        .into_bytes()
}

/// Opens version 1 of a canvas at 100%, in a view 1000 by 700.
#[track_caller]
pub fn open_canvas(how: &Open, versions: Vec<(u32, Vec<Board>)>) -> Page {
    let page = Page::open(how);
    page.set_viewport_size(1000, 700);
    let start = format!("/a/{}/v", token());
    serve(&page, move |path| {
        let (version, file) = path.strip_prefix(&start)?.split_once('/')?;
        let version: u32 = version.parse().ok()?;
        let (_, boards) = versions.iter().find(|(number, _)| *number == version)?;
        if file == "canvas.json" {
            let listed: Vec<Value> = boards.iter().map(Board::listed).collect();
            let manifest = json!({ "boards": listed }).to_string();
            return Some(("application/json", manifest.into_bytes()));
        }
        // A file that the canvas does not list has a plain page, as in the original.
        let board = boards.iter().find(|board| board.file == file);
        let body = board.map_or("<div style=\"height:100px\"></div>", |board| &board.body);
        Some(("text/html; charset=utf-8", board_page(body)))
    });
    load_viewer(&page, "");
    show(&page, 1, None);
    call(&page, "reset", &json!([true]));
    events(&page);
    page
}

/// Shows a version and waits until its boards are the only ones drawn, at the heights they report.
#[track_caller]
pub fn show(page: &Page, version: u32, view: Option<&Value>) {
    let shown = call(page, "show", &json!([request(version, view)]));
    assert_eq!(shown["ok"], true, "{shown}");
    expect(&page.locator("html")).to_have_attribute("data-viewer-state", "laid-out");
    expect(&page.locator("section.board[data-leaving]")).to_have_count(0);
}

/// What the app sends to show a version of a canvas.
pub fn request(version: u32, view: Option<&Value>) -> Value {
    let mut request = json!({
        "version": version,
        "kind": "canvas",
        "insets": { "top": INSETS_TOP, "bottom": INSETS_BOTTOM },
    });
    if let Some(view) = view {
        request["view"] = view.clone();
    }
    request
}

pub fn board_named(page: &Page, title: &str) -> Locator {
    let title = page.locator(".board-title").having_text(title);
    page.locator("section.board").having(&title)
}

#[track_caller]
pub fn box_of(locator: &Locator) -> Area {
    locator.bounding_box()
}

/// Pans until the board's frame starts `top` pixels down the view.
#[track_caller]
pub fn bring_to(page: &Page, board: &Locator, top: f64) {
    let now = view(page);
    let frame = board.locator(".board-frame");
    let down = number(&now, "y") + top - box_of(&frame).y;
    let wanted = json!([{ "x": now["x"], "y": down, "zoom": now["zoom"] }]);
    call(page, "setView", &wanted);
    poll(|| (box_of(&frame).y - top).abs()).until(|off| *off < 2.0);
}
