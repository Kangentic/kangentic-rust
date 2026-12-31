//! The root of the screens: the styles, and the app over the core of this window.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Promise, Reflect};
use kangentic_ui_app::index;
use kangentic_ui_kit::Styles;
use kangentic_ui_kit::link::{FakeCore, WindowLink};
use kangentic_ui_pop_out::read_descriptor::is_pop_out_window;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::page::first_board;
use crate::page::first_link::FirstLink;
use crate::page::log::hear_panics;
use crate::screen::use_app_provider;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    fn invoke(command: &str) -> Result<Promise, JsValue>;
}

/// Makes the page's `window.close()` close the window, as it does in Electron. The browser in a Tauri window
/// takes away only the page, and leaves an empty frame.
fn close_the_whole_window() {
    let close = Closure::<dyn Fn()>::new(|| {
        // Fails only while the window is already on its way out.
        let _ = invoke("window_close");
    });
    if let Some(window) = web_sys::window() {
        // Without it the page keeps the browser's own `close`.
        let _ = Reflect::set(&window, &"close".into(), close.as_ref());
    }
    close.forget();
}

/// Draws `page` in `body` itself. A menu or a tip goes to the end of Dioxus' own root, because Dioxus listens there, and
/// in the original it goes to the end of `body`. This way both are the same element.
pub fn launch(page: fn() -> Element) {
    let body = web_sys::window().and_then(|window| window.document()?.body());
    let mut config = dioxus::web::Config::new();
    if let Some(body) = body {
        config = config.rootelement(body.into());
    }
    LaunchBuilder::new().with_cfg(config).launch(page);
}

#[component]
pub fn Root() -> Element {
    use_hook(hear_panics);
    let gate = Rc::new(Cell::new(None));
    // In a plain browser nothing answers, and each request says so.
    let app = use_app_provider(|| match WindowLink::new() {
        Some(window) => {
            close_the_whole_window();
            let first = FirstLink::new(window, spawn_local, first_board::say_why_there_is_none);
            gate.set(Some(first.gate()));
            Rc::new(first)
        }
        None => Rc::new(FakeCore::default()),
    });
    // Kept by the page's root, so it lasts as long as the page.
    use_hook(|| {
        let gate = gate.take()?;
        if is_pop_out_window(&*app.page) {
            // It never shows a board that its messages could wait for.
            gate.open();
            return None;
        }
        Some(Rc::new(first_board::open_when_used(&app.board, gate)))
    });
    rsx! {
        // The element of the original's `index.html` that React draws in.
        div { id: "root",
            Styles {}
            index::Root {}
        }
    }
}
