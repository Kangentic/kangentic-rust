//! Hands the viewer to a page's own script, to look at it or measure it beside monaco.
//!
//! Build it with `cargo build -p kangentic-diff-editor --example page --release --target
//! wasm32-unknown-unknown`, then run `wasm-bindgen --target web` on the result. The page calls
//! `new Shown(parent, original, modified, language, options, told)`.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Function, Reflect};
use kangentic_diff_editor::compare::Algorithm;
use kangentic_diff_editor::page::{
    DiffEditor, Error, Event, FindMemory, Hint, Note, Options, SavedView, Side,
};
use kangentic_diff_editor::ranges::{Position, Range};
use kangentic_diff_editor::tokens::{LanguageId, Theme};
use kangentic_diff_editor::view::overlays::{Decoration, Look};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};
use web_sys::Element;

#[wasm_bindgen]
pub struct Shown(DiffEditor, RefCell<Option<SavedView>>);

fn side_of(name: &str) -> Side {
    if name == "original" {
        Side::Original
    } else {
        Side::Modified
    }
}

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
            told.call1(&JsValue::NULL, &format!("{event:?}").into())
                .ok();
        };
        let texts = (original, modified);
        let language = LanguageId::new(language);
        let memory = FindMemory::default();
        let editor = DiffEditor::mount(parent, texts, language, options, &memory, handler)?;
        Ok(Self(editor, RefCell::new(None)))
    }

    pub fn configure(&self, given: JsValue) {
        self.0.configure(move |options| change(options, &given));
    }

    pub fn replace(&self, original: &str, modified: &str, language: &str) {
        self.0
            .replace(original, modified, LanguageId::new(language));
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

    /// Marks lines as the app marks those that are picked. None without a first line.
    pub fn mark(&self, side: &str, first: usize, last: usize) {
        let look = Look {
            class: Some("line-pick-line".into()),
            number_class: Some("line-pick-number".into()),
            is_whole_line: true,
            ..Look::default()
        };
        let mark = Decoration {
            range: Range::new(Position::new(first, 1), Position::new(last, 1)),
            look: Rc::new(look),
        };
        let marks = if first == 0 { Vec::new() } else { vec![mark] };
        self.0.mark(side_of(side), marks);
    }

    /// Writes a text before each line from the first on, as blame does.
    pub fn annotate(&self, side: &str, texts: Vec<String>, has_hints: bool) {
        let hint = |text: &str| {
            let (code, rest) = text.split_at(text.len().min(8));
            Hint {
                code: code.to_owned(),
                text: format!("{} · 3 days ago", rest.trim()),
            }
        };
        let notes = texts.into_iter().enumerate().map(|(index, text)| Note {
            line: index + 1,
            hint: has_hints.then(|| hint(&text)),
            text,
            class: "blame-gutter-annotation",
        });
        self.0.annotate(side_of(side), notes.collect());
    }

    pub fn show_in_center(&self, side: &str, line: usize) {
        self.0.show_in_center(side_of(side), line);
    }

    pub fn select(&self, side: &str, line: usize, column: usize, to_line: usize, to_column: usize) {
        let (anchor, cursor) = (
            Position::new(line, column),
            Position::new(to_line, to_column),
        );
        self.0.select(side_of(side), anchor, cursor);
    }

    pub fn select_all(&self, side: &str) {
        self.0.focus(side_of(side));
        self.0.select_all(side_of(side));
    }

    pub fn selected_text(&self, side: &str) -> String {
        self.0.selected_text(side_of(side))
    }

    pub fn save(&self) {
        *self.1.borrow_mut() = Some(self.0.save_view());
    }

    pub fn restore(&self) {
        if let Some(saved) = self.1.borrow().clone() {
            self.0.restore_view(saved);
        }
    }

    /// Where a line is, how high it is, and the sizes the app reads.
    pub fn place(&self, side: &str, line: usize) -> Array {
        let side = side_of(side);
        let place = self.0.line_place(side, line);
        let sizes = self.0.sizes(side);
        let (across, down) = self.0.scroll_position(side);
        let numbers = [
            place.top,
            place.height,
            sizes.margin,
            sizes.width,
            sizes.height,
            across,
            down,
            self.0.scroll_height(side),
        ];
        #[expect(clippy::cast_precision_loss, reason = "a page is far smaller")]
        let numbers = numbers
            .iter()
            .map(|number| JsValue::from_f64(*number as f64));
        numbers.collect()
    }

    pub fn spot(&self, side: &str, across: f64, down: f64) -> String {
        format!("{:?}", self.0.spot_at(side_of(side), across, down))
    }

    pub fn rearm(&self) {
        self.0.rearm_side_by_side();
    }
}

/// The page starts the viewers, so nothing runs by itself.
fn main() -> Result<(), Error> {
    Ok(())
}
