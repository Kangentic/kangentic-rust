//! The root of the screens: the styles, and the app over the core of this window.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Promise, Reflect};
use kangentic_ui_app::index;
use kangentic_ui_kit::Styles;
use kangentic_ui_kit::link::{Core, FakeCore, WindowLink};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::first_board;
use crate::first_link::FirstLink;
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
        let _ = Reflect::set(&window, &"close".into(), close.as_ref());
    }
    close.forget();
}

#[component]
pub fn Root() -> Element {
    let gate = Rc::new(Cell::new(None));
    // In a plain browser nothing answers, and each request says so.
    let app = use_app_provider(|| match WindowLink::new() {
        Some(window) => {
            close_the_whole_window();
            let first = FirstLink::new(window, spawn_local, first_board::say_why_there_is_none);
            gate.set(Some(first.gate()));
            Core::new(first)
        }
        None => Core::new(FakeCore::default()),
    });
    // Kept by the page's root, so it lasts as long as the page.
    use_hook(|| {
        let gate = gate.take()?;
        Some(Rc::new(first_board::open_when_used(&app.board, gate)))
    });
    rsx! {
        Styles {}
        index::Root {}
    }
}
