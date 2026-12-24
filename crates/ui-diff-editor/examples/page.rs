//! Hands the viewer to a page's own script, to look at it or measure it beside monaco.
//!
//! Build it with `cargo build -p kangentic-ui-diff-editor --example page --release --target
//! wasm32-unknown-unknown`, then run `wasm-bindgen --target web` on the result. The page calls
//! `new Shown(parent, original, modified, language, options, told)`.

use js_sys::{Function, Reflect};
use kangentic_ui_diff_editor::compare::Algorithm;
use kangentic_ui_diff_editor::page::{DiffEditor, Error, Event, Options, Side};
use kangentic_ui_diff_editor::tokens::{LanguageId, Theme};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};
use web_sys::Element;

#[wasm_bindgen]
pub struct Shown(DiffEditor);

/// Reads the options from an object of the page. What it does not name stays.
fn change(options: &mut Options, given: &JsValue) {
    let read = |name: &str| Reflect::get(given, &name.into()).unwrap_or(JsValue::UNDEFINED);
    let set = |name: &str, field: &mut bool| {
        if let Some(value) = read(name).as_bool() {
            *field = value;
        }
    };
    set("sideBySide", &mut options.is_side_by_side);
    set("inlineWhenNarrow", &mut options.is_inline_when_narrow);
    set("wraps", &mut options.wraps);
    set("ignoreTrimWhitespace", &mut options.ignores_trim_whitespace);
    set("hideUnchanged", &mut options.hides_unchanged);
    set("stickyLines", &mut options.has_sticky_lines);
    if let Some(is_legacy) = read("legacy").as_bool() {
        options.algorithm = if is_legacy {
            Algorithm::Legacy
        } else {
            Algorithm::Advanced
        };
        options.max_computation_time = if is_legacy { 2000.0 } else { 5000.0 };
    }
    if let Some(is_light) = read("light").as_bool() {
        options.theme = if is_light { Theme::Light } else { Theme::Dark };
    }
    if let Some(family) = read("font").as_string() {
        options.font_family = family;
    }
}

#[wasm_bindgen]
impl Shown {
    /// `told` gets each event as text.
    #[wasm_bindgen(constructor)]
    pub fn new(
        parent: &Element,
        original: &str,
        modified: &str,
        language: &str,
        given: &JsValue,
        told: Function,
    ) -> Result<Self, JsError> {
        let mut options = Options {
            is_side_by_side: true,
            is_inline_when_narrow: true,
            wraps: false,
            ignores_trim_whitespace: false,
            hides_unchanged: false,
            has_sticky_lines: false,
            algorithm: Algorithm::Advanced,
            max_computation_time: 5000.0,
            theme: Theme::Dark,
            font_family: "Consolas".to_owned(),
        };
        change(&mut options, given);
        let handler = move |event: Event| {
            // What the page's script throws is its own matter, and the browser shows it.
            told.call1(&JsValue::NULL, &format!("{event:?}").into()).ok();
        };
        let texts = (original, modified);
        Ok(Self(DiffEditor::mount(
            parent,
            texts,
            LanguageId::new(language),
            options,
            handler,
        )?))
    }

    pub fn configure(&self, given: JsValue) {
        self.0.configure(move |options| change(options, &given));
    }

    pub fn replace(&self, original: &str, modified: &str, language: &str) {
        self.0.replace(original, modified, LanguageId::new(language));
    }

    /// How many changes there are, or nothing before the texts were compared.
    pub fn change_count(&self) -> Option<usize> {
        self.0.changes().map(|changes| changes.len())
    }

    pub fn scroll_to(&self, across: f64, down: f64) {
        #[expect(clippy::cast_possible_truncation, reason = "a page is far smaller")]
        let (across, down) = (across as i64, down as i64);
        self.0.scroll_to(Side::Modified, Some(across), Some(down));
    }
}

/// The page starts the viewers, so nothing runs by itself.
fn main() -> Result<(), Error> {
    Ok(())
}
