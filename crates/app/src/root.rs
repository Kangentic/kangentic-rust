//! The root of the screens. `ui-app` puts the app here.

use dioxus::prelude::*;
use js_sys::{Promise, Reflect};
use kangentic_ui_kit::Styles;
use kangentic_ui_kit::link::{Core, FakeCore, WindowLink, use_core_provider};
use wasm_bindgen::prelude::*;

use crate::screen::FirstScreen;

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
    // In a plain browser nothing answers, and each request says so.
    use_core_provider(|| match WindowLink::new() {
        Some(window) => {
            close_the_whole_window();
            Core::new(window)
        }
        None => Core::new(FakeCore::default()),
    });
    rsx! {
        Styles {}
        FirstScreen {}
    }
}
