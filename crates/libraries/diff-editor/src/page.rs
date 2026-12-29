//! The viewer in a page. It draws what [`crate::view`] works out, with the elements and class names of monaco-editor.

mod app;
mod aria;
mod banner;
mod bar;
mod diff;
mod find;
mod find_widget;
mod folds;
mod font;
mod hover;
mod keys;
mod layer;
mod links;
mod listen;
mod marks;
mod measure;
mod menu;
mod message;
mod mouse;
mod node;
mod pace;
mod pattern;
mod quick;
mod resize;
mod ruler;
mod side;
mod sticky;
mod styles;
mod target;
mod timer;
mod tip;
mod unusual;

pub use app::{LinePlace, Note, SavedView, Spot};
pub use diff::{DiffEditor, Event, Fault, Options, Side};
pub use find::FindMemory;
pub use hover::Hint;

/// Why the viewer cannot be shown.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the page has no {0}")]
    Missing(&'static str),
    #[error("the browser refused: {0}")]
    Browser(String),
}

impl From<wasm_bindgen::JsValue> for Error {
    fn from(value: wasm_bindgen::JsValue) -> Self {
        Self::Browser(format!("{value:?}"))
    }
}

fn window() -> Result<web_sys::Window, Error> {
    web_sys::window().ok_or(Error::Missing("window"))
}

fn document() -> Result<web_sys::Document, Error> {
    window()?.document().ok_or(Error::Missing("document"))
}

/// Milliseconds on a clock that never goes back.
fn now() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or_else(js_sys::Date::now, |performance| performance.now())
}
