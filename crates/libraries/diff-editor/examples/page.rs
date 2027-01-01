//! Hands the viewer to a page's own script, to play the tests of `tests/page` on it or to measure it beside monaco.
//!
//! `node scripts/port-page-tests.mjs diff-editor` builds it and plays them. `window.stage` has the same functions here and on
//! monaco's page, and `examples/original/main.ts` says what each does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{Number, Reflect};
use kangentic_diff_editor::compare::Algorithm;
use kangentic_diff_editor::page::{
    DiffEditor, Event, FindMemory, Hint, Note, Options, SavedView, Side, Spot,
};
use kangentic_diff_editor::ranges::{LineRange, Position, Range};
use kangentic_diff_editor::tokens::{LanguageId, Theme};
use kangentic_diff_editor::view::draw::overlays::{Decoration, Look};
use kangentic_page_counters as _;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsError, JsValue};
use web_sys::HtmlElement;

/// What the viewer told, and what of it is done.
#[derive(Default)]
struct Told {
    words: RefCell<Vec<String>>,
    is_compared: Cell<bool>,
    is_colored: [Cell<bool>; 2],
}

impl Told {
    fn hear(&self, event: Event) {
        let word = match event {
            Event::Compared => {
                self.is_compared.set(true);
                "compared".to_owned()
            }
            Event::Scrolled(side) => format!("scrolled {}", name_of(side)),
            Event::Resized(side) => format!("resized {}", name_of(side)),
            Event::Pressed { side, spot, .. } => {
                format!("pressed {} {}", name_of(side), words_of(spot))
            }
            // Monaco tells nobody of it.
            Event::Colored(side) => {
                self.is_colored[usize::from(side == Side::Modified)].set(true);
                return;
            }
            Event::Followed(address) => format!("followed {address}"),
            Event::Failed(error) => {
                // A test fails on an error it did not expect.
                web_sys::console::error_1(&format!("failed {error}").into());
                format!("failed {error}")
            }
            Event::Fault(fault) => {
                // As above.
                web_sys::console::error_1(&format!("fault {}", fault.word()).into());
                format!("fault {}", fault.word())
            }
        };
        self.words.borrow_mut().push(word);
    }

    fn forget_colors(&self) {
        for is_colored in &self.is_colored {
            is_colored.set(false);
        }
    }
}

struct Shown {
    editor: DiffEditor,
    parent: HtmlElement,
    told: Rc<Told>,
    saved: RefCell<Option<SavedView>>,
}

#[wasm_bindgen]
#[derive(Default)]
pub struct Stage {
    shown: RefCell<Option<Rc<Shown>>>,
    memory: FindMemory,
}

fn side_of(name: &str) -> Side {
    if name == "original" {
        Side::Original
    } else {
        Side::Modified
    }
}

fn name_of(side: Side) -> &'static str {
    match side {
        Side::Original => "original",
        Side::Modified => "modified",
    }
}

fn words_of(spot: Spot) -> String {
    match spot {
        Spot::Number(line) => format!("number {line}"),
        Spot::ZoneMargin(line) => format!("zone {line}"),
        Spot::Elsewhere => "elsewhere".to_owned(),
    }
}

/// A number of the page, which knows no other kind.
fn float(pixels: i64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a page is far smaller")]
    let pixels = pixels as f64;
    pixels
}

/// A plain list for the page, and not one of bytes.
fn pixels(list: &[i64]) -> Vec<Number> {
    list.iter().map(|number| float(*number).into()).collect()
}

fn lines(list: impl IntoIterator<Item = usize>) -> Vec<Number> {
    let whole = |line: usize| i64::try_from(line).unwrap_or(i64::MAX);
    list.into_iter()
        .map(|line| float(whole(line)).into())
        .collect()
}

fn whole(pixels: f64) -> i64 {
    #[expect(clippy::cast_possible_truncation, reason = "a page is far smaller")]
    let pixels = pixels as i64;
    pixels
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

fn app_options() -> Options {
    Options {
        is_side_by_side: true,
        is_inline_when_narrow: true,
        wraps: false,
        ignores_trim_whitespace: false,
        hides_unchanged: false,
        has_sticky_lines: true,
        algorithm: Algorithm::Advanced,
        max_computation_time: 5000.0,
        theme: Theme::Dark,
        font_family: "monospace".to_owned(),
    }
}

/// The box a viewer is in, in the same place as on monaco's page.
fn box_on_page() -> Result<HtmlElement, JsValue> {
    let document = web_sys::window().and_then(|window| window.document());
    let document = document.ok_or("there is no page")?;
    let parent: HtmlElement = document.create_element("div")?.unchecked_into();
    parent.set_id("stage");
    let styles = [
        ("position", "absolute"),
        ("left", "20px"),
        ("top", "40px"),
        ("width", "940px"),
        ("height", "560px"),
    ];
    for (name, value) in styles {
        parent.style().set_property(name, value)?;
    }
    let page = document.document_element().ok_or("there is no page")?;
    let body = page.last_element_child().ok_or("the page has no body")?;
    body.append_child(&parent)?;
    Ok(parent)
}

impl Stage {
    fn shown(&self) -> Result<Rc<Shown>, JsError> {
        let shown = self.shown.borrow();
        shown.clone().ok_or_else(|| JsError::new("no diff is open"))
    }
}

#[wasm_bindgen]
impl Stage {
    pub fn open(
        &self,
        original: &str,
        modified: &str,
        language: &str,
        given: &JsValue,
    ) -> Result<(), JsValue> {
        self.close();
        let parent = box_on_page()?;
        let mut options = app_options();
        change(&mut options, given);
        let told = Rc::new(Told::default());
        let hears = Rc::clone(&told);
        let texts = (original, modified);
        let language = LanguageId::new(language);
        let handler = move |event| hears.hear(event);
        let editor = DiffEditor::mount(&parent, texts, language, options, &self.memory, handler)
            .map_err(JsError::from)?;
        let shown = Shown {
            editor,
            parent,
            told,
            saved: RefCell::default(),
        };
        self.shown.replace(Some(Rc::new(shown)));
        Ok(())
    }

    pub fn close(&self) {
        // It can call back while it goes away, so nothing is borrowed then.
        let shown = self.shown.take();
        if let Some(shown) = shown {
            let parent = shown.parent.clone();
            drop(shown);
            parent.remove();
        }
    }

    pub fn size(&self, width: f64, height: f64) -> Result<(), JsValue> {
        let style = self.shown()?.parent.style();
        style.set_property("width", &format!("{width}px"))?;
        style.set_property("height", &format!("{height}px"))
    }

    pub fn configure(&self, given: JsValue) -> Result<(), JsError> {
        let shown = self.shown()?;
        if Reflect::has(&given, &"light".into()).unwrap_or(false) {
            shown.told.forget_colors();
        }
        shown
            .editor
            .configure(move |options| change(options, &given));
        Ok(())
    }

    pub fn replace(&self, original: &str, modified: &str, language: &str) -> Result<(), JsError> {
        let shown = self.shown()?;
        shown.told.is_compared.set(false);
        shown.told.forget_colors();
        shown
            .editor
            .replace(original, modified, LanguageId::new(language));
        Ok(())
    }

    pub fn rearm(&self) -> Result<(), JsError> {
        self.shown()?.editor.rearm_side_by_side();
        Ok(())
    }

    pub fn fit(&self) -> Result<(), JsError> {
        self.shown()?.editor.fit();
        Ok(())
    }

    #[wasm_bindgen(js_name = colorNow)]
    pub fn color_now(&self, side: &str) -> Result<(), JsError> {
        self.shown()?.editor.color_now(side_of(side));
        Ok(())
    }

    #[wasm_bindgen(js_name = alignAgain)]
    pub fn align_again(&self) -> Result<(), JsError> {
        self.shown()?.editor.align_again();
        Ok(())
    }

    #[wasm_bindgen(js_name = isReady)]
    pub fn is_ready(&self) -> Result<bool, JsError> {
        let shown = self.shown()?;
        let told = &shown.told;
        let is_compared = told.is_compared.get() && !shown.editor.is_comparing();
        Ok(is_compared && told.is_colored.iter().all(Cell::get))
    }

    pub fn events(&self) -> Result<Vec<String>, JsError> {
        Ok(self.shown()?.told.words.take())
    }

    #[wasm_bindgen(js_name = changeCount)]
    pub fn change_count(&self) -> Result<usize, JsError> {
        let changes = self.shown()?.editor.changes();
        Ok(changes.map_or(0, |changes| changes.len()))
    }

    #[wasm_bindgen(js_name = scrollTo)]
    pub fn scroll_to(&self, side: &str, across: f64, down: f64) -> Result<(), JsError> {
        let (across, down) = (whole(across), whole(down));
        let shown = self.shown()?;
        shown
            .editor
            .scroll_to(side_of(side), Some(across), Some(down));
        Ok(())
    }

    #[wasm_bindgen(js_name = showInCenter)]
    pub fn show_in_center(&self, side: &str, line: usize) -> Result<(), JsError> {
        self.shown()?.editor.show_in_center(side_of(side), line);
        Ok(())
    }

    pub fn focus(&self, side: &str) -> Result<(), JsError> {
        self.shown()?.editor.focus(side_of(side));
        Ok(())
    }

    #[wasm_bindgen(js_name = hasFocus)]
    pub fn has_focus(&self, side: &str) -> Result<bool, JsError> {
        Ok(self.shown()?.editor.has_focus(side_of(side)))
    }

    pub fn select(
        &self,
        side: &str,
        line: usize,
        column: usize,
        to_line: usize,
        to_column: usize,
    ) -> Result<(), JsError> {
        let anchor = Position::new(line, column);
        let cursor = Position::new(to_line, to_column);
        self.shown()?.editor.select(side_of(side), anchor, cursor);
        Ok(())
    }

    #[wasm_bindgen(js_name = selectAll)]
    pub fn select_all(&self, side: &str) -> Result<(), JsError> {
        let shown = self.shown()?;
        shown.editor.focus(side_of(side));
        shown.editor.select_all(side_of(side));
        Ok(())
    }

    #[wasm_bindgen(js_name = selectedText)]
    pub fn selected_text(&self, side: &str) -> Result<String, JsError> {
        Ok(self.shown()?.editor.selected_text(side_of(side)))
    }

    pub fn selection(&self, side: &str) -> Result<Vec<Number>, JsError> {
        let selection = self.shown()?.editor.selection(side_of(side));
        let (anchor, cursor) = (selection.anchor, selection.cursor);
        Ok(lines([
            anchor.line,
            anchor.column,
            cursor.line,
            cursor.column,
        ]))
    }

    pub fn text(&self, side: &str) -> Result<String, JsError> {
        Ok(self.shown()?.editor.text(side_of(side)))
    }

    #[wasm_bindgen(js_name = lineCount)]
    pub fn line_count(&self, side: &str) -> Result<usize, JsError> {
        Ok(self.shown()?.editor.line_count(side_of(side)))
    }

    pub fn mark(&self, side: &str, first: usize, last: usize) -> Result<(), JsError> {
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
        self.shown()?.editor.mark(side_of(side), marks);
        Ok(())
    }

    pub fn annotate(&self, side: &str, texts: Vec<String>, has_hints: bool) -> Result<(), JsError> {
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
        let notes = notes.collect();
        self.shown()?.editor.annotate(side_of(side), notes);
        Ok(())
    }

    pub fn save(&self) -> Result<(), JsError> {
        let shown = self.shown()?;
        shown.saved.replace(Some(shown.editor.save_view()));
        Ok(())
    }

    pub fn restore(&self) -> Result<(), JsError> {
        let shown = self.shown()?;
        let saved = shown.saved.borrow().clone();
        if let Some(saved) = saved {
            shown.editor.restore_view(saved);
        }
        Ok(())
    }

    #[wasm_bindgen(js_name = restoreFolds)]
    pub fn restore_folds(&self) -> Result<(), JsError> {
        let shown = self.shown()?;
        let saved = shown.saved.borrow().clone();
        if let Some(folds) = saved.and_then(|saved| saved.folds) {
            shown.editor.restore_folds(folds);
        }
        Ok(())
    }

    #[wasm_bindgen(js_name = isFolded)]
    pub fn is_folded(&self) -> Result<bool, JsError> {
        Ok(self.shown()?.editor.is_folded())
    }

    pub fn cursor(&self, side: &str) -> Result<Vec<Number>, JsError> {
        let place = self.shown()?.editor.cursor(side_of(side));
        Ok(lines([place.line, place.column]))
    }

    #[wasm_bindgen(js_name = fontFamily)]
    pub fn font_family(&self) -> Result<String, JsError> {
        Ok(self.shown()?.editor.font_family())
    }

    pub fn element(&self, side: &str) -> Result<HtmlElement, JsError> {
        Ok(self.shown()?.editor.element(side_of(side)))
    }

    pub fn place(&self, side: &str, line: usize) -> Result<Vec<Number>, JsError> {
        let place = self.shown()?.editor.line_place(side_of(side), line);
        Ok(pixels(&[place.top, place.height]))
    }

    #[wasm_bindgen(js_name = lineTop)]
    pub fn line_top(&self, side: &str, line: usize) -> Result<f64, JsError> {
        Ok(float(self.shown()?.editor.line_top(side_of(side), line)))
    }

    pub fn sizes(&self, side: &str) -> Result<Vec<Number>, JsError> {
        let side = side_of(side);
        let shown = self.shown()?;
        let sizes = shown.editor.sizes(side);
        let (across, down) = shown.editor.scroll_position(side);
        let all = shown.editor.scroll_height(side);
        let numbers = [sizes.width, sizes.height, sizes.margin, across, down, all];
        Ok(pixels(&numbers))
    }

    #[wasm_bindgen(js_name = visibleLines)]
    pub fn visible_lines(&self, side: &str) -> Result<Vec<Number>, JsError> {
        let ranges = self.shown()?.editor.visible_lines(side_of(side));
        let ends = |range: LineRange| [range.start, range.end - 1];
        Ok(lines(ranges.into_iter().flat_map(ends)))
    }

    pub fn spot(&self, side: &str, across: f64, down: f64) -> Result<String, JsError> {
        let spot = self.shown()?.editor.spot_at(side_of(side), across, down);
        Ok(words_of(spot))
    }
}

fn main() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("there is no page")?;
    Reflect::set(&window, &"stage".into(), &Stage::default().into())?;
    Ok(())
}
