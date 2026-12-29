//! The terminal in a page.

mod elements;
mod flat;
mod frame;
mod gl;
mod input;
mod listen;
mod pen;
mod terminal;
mod timers;
mod turn;

pub use terminal::{Event, Fault, Handler, Options, Terminal, Weight};

use wasm_bindgen::JsValue;

/// Why a terminal cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the page has no {0}")]
    Missing(&'static str),
    #[error("the graphics card's program does not build: {0}")]
    Program(String),
    #[error("too much output waits already")]
    Behind,
    #[error("the browser refused: {0}")]
    Browser(String),
}

impl From<JsValue> for Error {
    fn from(value: JsValue) -> Self {
        Self::Browser(format!("{value:?}"))
    }
}
