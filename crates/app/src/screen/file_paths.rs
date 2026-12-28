//! Where a dropped file is on this computer. `window_files.rs` of the window answers, and the original asks
//! `webUtils.getPathForFile`, which answers at once.

use std::cell::Cell;
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::future::{LocalBoxFuture, ready};
use js_sys::{Array, Function, Object, Reflect};
use kangentic_ui_common::page::Listener;
use kangentic_ui_kit::link::ask_window;
use kangentic_ui_utils_text::page::Timers;
use serde_json::json;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{EventTarget, File};

use super::given_files::path_of;

/// A window that has not answered by then never will. The file is then one that is on no disk.
const LONGEST_WAIT_MS: f64 = 2_000.0;

/// What the page asks with, and what its answer has in it.
const PATHS_FOR: &str = "pathsFor";

/// Asks the window's program, which knows the files that were dropped and copied. WebKit tells a page only their names.
fn ask_program(file: &File) -> LocalBoxFuture<'static, String> {
    let event = web_sys::window().map(|window| window.event());
    let is_pasted = event
        .and_then(|event| event.dyn_into::<web_sys::Event>().ok())
        .is_some_and(|event| event.type_() == "paste");
    let given = [
        ("name", json!(file.name())),
        ("size", json!(file.size())),
        ("modified", json!(file.last_modified())),
        ("isPasted", json!(is_pasted)),
    ];
    let (answers, answered) = oneshot::channel();
    // At once, and not when somebody waits for it: the window knows only the last drop.
    spawn_local(async move {
        let path = ask_window("file_path", &given)
            .await
            .unwrap_or_else(|error| {
                tracing::debug!(%error, "the window does not say where a file is");
                String::new()
            });
        // Nobody waits any more when the terminal has gone.
        let _ = answers.send(path);
    });
    Box::pin(async move { answered.await.unwrap_or_default() })
}

/// Empty for a file that is on no disk, and where the browser cannot tell. It asks at once, so that the page may let go
/// of the drop before the answer is there.
pub fn path_for_file(timers: &Rc<dyn Timers>, file: &File) -> LocalBoxFuture<'static, String> {
    if let Some(path) = path_of(file) {
        return Box::pin(ready(path));
    }
    let Some((answered, given_up, listener)) = ask(file) else {
        return ask_program(file);
    };
    let timers = Rc::clone(timers);
    Box::pin(async move {
        let ends = Rc::clone(&given_up);
        let give_up = Box::new(move || drop(ends.take()));
        let timer = timers.set_timeout(LONGEST_WAIT_MS, give_up);
        let path = answered.await.unwrap_or_default();
        timers.clear_timeout(timer);
        drop(listener);
        path
    })
}

type Answers = Rc<Cell<Option<oneshot::Sender<String>>>>;

/// `chrome.webview` is there in a window of WebView2 alone.
fn ask(file: &File) -> Option<(oneshot::Receiver<String>, Answers, Listener)> {
    let read = |of: &JsValue, name: &str| {
        Reflect::get(of, &name.into())
            .ok()
            .filter(JsValue::is_truthy)
    };
    let view = read(&read(&web_sys::window()?.into(), "chrome")?, "webview")?;
    let post: Function = read(&view, "postMessageWithAdditionalObjects")?
        .dyn_into()
        .ok()?;
    let view: EventTarget = view.dyn_into().ok()?;

    // Each window asks for itself, so a number that is not the same twice in two seconds is enough.
    let number = (js_sys::Math::random() * 1e9).floor();
    let (answers, answered) = oneshot::channel();
    let answers: Answers = Rc::new(Cell::new(Some(answers)));
    let waits = Rc::clone(&answers);
    let listener = Listener::bubble(&view, "message", move |event| {
        let Some(answer) = read(&event, "data") else {
            return;
        };
        if read(&answer, PATHS_FOR).and_then(|number| number.as_f64()) != Some(number) {
            return;
        }
        let path = read(&answer, "paths").and_then(|paths| Array::from(&paths).get(0).as_string());
        if let Some(waits) = waits.take() {
            // Nobody waits any more when the terminal has gone.
            let _ = waits.send(path.unwrap_or_default());
        }
    });
    let question = Object::new();
    Reflect::set(&question, &PATHS_FOR.into(), &number.into()).ok()?;
    post.call2(&view, &question, &Array::of1(file)).ok()?;
    Some((answered, answers, listener))
}
