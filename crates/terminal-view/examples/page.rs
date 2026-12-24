//! Hands a terminal to a page's own script, to look at it or measure it beside another one.
//!
//! Build it with `cargo build -p kangentic-terminal-view --example page --release --target
//! wasm32-unknown-unknown`, then run `wasm-bindgen --target web` on the result. The page calls
//! `new Shown(parent, columns, rows, font, size, told)`.

use std::sync::LazyLock;

use js_sys::Function;
use kangentic_terminal_view::draw::color::Color;
use kangentic_terminal_view::draw::scene::{CursorShape, FindColors};
use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::web::{Error, Event, Options, Terminal};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};
use web_sys::Element;

/// The widths the app uses, as recorded from it: a character and the width from there on.
static WIDTHS: LazyLock<Vec<(u32, u8)>> = LazyLock::new(|| {
    let recording: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/widths.json")).unwrap_or_default();
    serde_json::from_value(recording["cases"][0]["output"].clone()).unwrap_or_default()
});

fn width_of(code: char) -> u8 {
    let after = WIDTHS.partition_point(|(first, _)| *first <= u32::from(code));
    after
        .checked_sub(1)
        .and_then(|at| WIDTHS.get(at))
        .map_or(1, |(_, width)| *width)
}

#[wasm_bindgen]
pub struct Shown(Terminal);

fn tell(told: &Function, name: &str, value: &JsValue) {
    // What the page's script throws is its own matter, and the browser shows it.
    told.call2(&JsValue::NULL, &name.into(), value).ok();
}

#[wasm_bindgen]
impl Shown {
    /// `told` gets each event's name and what came with it.
    #[wasm_bindgen(constructor)]
    pub fn new(
        parent: &Element,
        columns: usize,
        rows: usize,
        font: String,
        size: f64,
        told: Function,
    ) -> Result<Self, JsError> {
        let options = Options {
            font_family: font,
            font_size: size,
            cursor_blink: true,
            unfocused_cursor: CursorShape::None,
            scrollback: 5000,
            find_colors: Some(FindColors {
                found: Color(0x5A4F_1DFF),
                current: Color(0x8C7A_2BFF),
                current_edge: Color(0xD9B8_3FFF),
            }),
            ..Options::default()
        };
        let handler = move |terminal: &Terminal, event: Event| match event {
            Event::Send(text) => tell(&told, "send", &text.into()),
            Event::SendBytes(bytes) => tell(&told, "bytes", &bytes.into()),
            Event::Clipboard(data) => tell(&told, "clipboard", &data.into()),
            Event::Title(title) => tell(&told, "title", &title.into()),
            Event::Ask(ask) => terminal.answer(&ask, None),
            Event::Open(hit, _) => tell(&told, "open", &format!("{hit:?}").into()),
            Event::WebglLost => tell(&told, "webgl lost", &JsValue::UNDEFINED),
            _ => {}
        };
        let terminal = Terminal::mount(
            parent,
            (columns, rows),
            options,
            Platform::Windows,
            width_of,
            1,
            Box::new(handler),
        )?;
        Ok(Self(terminal))
    }

    pub fn write(&self, text: String, done: Option<Function>) -> Result<(), JsError> {
        let done = done.map(|done| {
            Box::new(move || {
                done.call0(&JsValue::NULL).ok();
            }) as Box<dyn FnOnce()>
        });
        Ok(self.0.write(text, done)?)
    }

    pub fn use_webgl(&self, is_wanted: bool) -> Result<(), JsError> {
        Ok(self.0.use_webgl(is_wanted)?)
    }

    pub fn is_webgl(&self) -> bool {
        self.0.is_webgl()
    }

    pub fn resize(&self, columns: usize, rows: usize) {
        self.0.resize(columns, rows);
    }

    pub fn set_font(&self, family: String, size: f64) -> Result<(), JsError> {
        Ok(self.0.configure(|options| {
            options.font_family = family;
            options.font_size = size;
        })?)
    }

    pub fn set_spacing(&self, line_height: f64, letter_spacing: f64) -> Result<(), JsError> {
        Ok(self.0.configure(|options| {
            options.line_height = line_height;
            options.letter_spacing = letter_spacing;
        })?)
    }

    pub fn focus(&self) {
        self.0.focus();
    }

    pub fn paste(&self, text: &str) {
        self.0.paste(text);
    }

    pub fn select(&self, column: i32, line: i32, length: i32) {
        self.0.select(column, line, length);
    }

    pub fn selected_text(&self) -> String {
        self.0.selected_text()
    }

    pub fn scroll_to_line(&self, line: i32) {
        self.0.scroll_to_line(line);
    }

    pub fn find(&self, term: &str, is_older: bool) {
        self.0.find(term, is_older);
    }

    pub fn close(&self) {
        self.0.close();
    }
}

/// The page starts the terminals, so nothing runs by itself.
fn main() -> Result<(), Error> {
    Ok(())
}
