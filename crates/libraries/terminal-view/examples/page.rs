//! Hands a terminal to a page's own script, to look at it, to test it or to measure it beside another
//! one.
//!
//! `node scripts/port-page-tests.mjs terminal-view` builds it and plays `tests/page`.
//! `examples/original/main.ts` has the same `Shown` on xterm.js, and says what each function does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{Array, Function, Reflect};
use kangentic_page_counters as _;
use kangentic_terminal_view::draw::color::{Color, Theme};
use kangentic_terminal_view::draw::scene::{CursorShape, FindColors};
use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::links::{Ask, Link};
use kangentic_terminal_view::model::CursorStyle;
use kangentic_terminal_view::select::Point;
use kangentic_terminal_view::web::{Error, Event, Options, Terminal};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};
use web_sys::Element;

/// What a link of this page begins with.
const LINK: &str = "link-";

#[wasm_bindgen]
pub struct Shown {
    terminal: Terminal,
    /// Whether the page's own links are found only when `answer` is called.
    is_slow: Rc<Cell<bool>>,
    asked: Rc<RefCell<Vec<Ask>>>,
}

fn tell(told: &Function, name: &str, value: &JsValue) {
    // What the page's script throws is its own matter, and the browser shows it.
    told.call2(&JsValue::NULL, &name.into(), value).ok();
}

fn given(options: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(options, &name.into()).ok()?;
    (!value.is_undefined()).then_some(value)
}

fn number(options: &JsValue, name: &str, into: &mut f64) {
    if let Some(value) = given(options, name).and_then(|value| value.as_f64()) {
        *into = value;
    }
}

fn text(options: &JsValue, name: &str, into: &mut String) {
    if let Some(value) = given(options, name).and_then(|value| value.as_string()) {
        *into = value;
    }
}

fn theme(name: &str) -> Theme {
    if name != "paper" {
        return Theme::default();
    }
    Theme {
        foreground: Color(0x3040_50FF),
        background: Color(0xF0E8_E0FF),
        cursor: Color(0x00A0_40FF),
        cursor_accent: Color(0xFFFF_FFFF),
        selection: Color(0x4080_C0FF),
        selection_inactive: Some(Color(0xA0A0_A0FF)),
        selection_foreground: Some(Color(0x1020_30FF)),
        ..Theme::default()
    }
}

fn take(options: &mut Options, given_options: &JsValue) {
    text(given_options, "font", &mut options.font_family);
    text(given_options, "weight", &mut options.weight);
    text(given_options, "boldWeight", &mut options.bold_weight);
    number(given_options, "size", &mut options.font_size);
    number(given_options, "lineHeight", &mut options.line_height);
    number(given_options, "letterSpacing", &mut options.letter_spacing);
    if let Some(lines) = given(given_options, "scrollback").and_then(|value| value.as_f64()) {
        options.scrollback = lines as usize;
    }
    if let Some(blinks) = given(given_options, "blink").and_then(|value| value.as_bool()) {
        options.cursor_blink = blinks;
    }
    if let Some(name) = given(given_options, "theme").and_then(|value| value.as_string()) {
        options.theme = theme(&name);
    }
    if let Some(name) = given(given_options, "cursor").and_then(|value| value.as_string()) {
        options.cursor_style = match name.as_str() {
            "underline" => CursorStyle::Underline,
            "bar" => CursorStyle::Bar,
            _ => CursorStyle::Block,
        };
    }
    if let Some(name) = given(given_options, "resting").and_then(|value| value.as_string()) {
        options.unfocused_cursor = match name.as_str() {
            "none" => CursorShape::None,
            "block" => CursorShape::Block,
            "underline" => CursorShape::Underline,
            "bar" => CursorShape::Bar,
            _ => CursorShape::Outline,
        };
    }
}

/// The page's links on a line. All its texts are one cell a letter.
fn links_on(terminal: &Terminal, row: i32) -> Option<Vec<Link>> {
    let line = terminal.read(|content| {
        let line = content.buffer().line_at(row - 1)?;
        Some(line.text(true, 0, None))
    })?;
    let links: Vec<Link> = line
        .match_indices(LINK)
        .map(|(start, _)| {
            let rest = &line[start..];
            let text = rest.split(' ').next().unwrap_or(rest);
            Link {
                text: text.to_owned(),
                start: Point {
                    x: start as i32 + 1,
                    y: row,
                },
                end: Point {
                    x: (start + text.len()) as i32,
                    y: row,
                },
            }
        })
        .collect();
    (!links.is_empty()).then_some(links)
}

fn answer(terminal: &Terminal, ask: &Ask) {
    terminal.answer(ask, links_on(terminal, ask.row()));
}

#[wasm_bindgen]
impl Shown {
    /// `told` gets each event's name and what came with it.
    #[wasm_bindgen(constructor)]
    pub fn new(
        parent: &Element,
        columns: usize,
        rows: usize,
        given_options: &JsValue,
        told: Function,
    ) -> Result<Self, JsError> {
        let mut options = Options {
            find_colors: Some(FindColors {
                found: Color(0x5A4F_1DFF),
                current: Color(0x8C7A_2BFF),
                current_edge: Color(0xD9B8_3FFF),
            }),
            ..Options::default()
        };
        take(&mut options, given_options);
        let is_slow = Rc::new(Cell::new(false));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (waits, asks) = (Rc::clone(&is_slow), Rc::clone(&asked));
        let handler = move |terminal: &Terminal, event: Event| match event {
            Event::Send(text) => tell(&told, "send", &text.into()),
            Event::SendBytes(bytes) => {
                let bytes: Vec<String> = bytes.iter().map(u8::to_string).collect();
                tell(&told, "bytes", &bytes.join(" ").into());
            }
            Event::Bell => tell(&told, "bell", &"".into()),
            Event::Title(title) => tell(&told, "title", &title.into()),
            Event::Clipboard(data) => tell(&told, "clipboard", &data.into()),
            Event::Resized { columns, rows } => {
                tell(&told, "resized", &format!("{columns} {rows}").into());
            }
            Event::ScreenChanged => tell(&told, "screen", &"".into()),
            Event::Scrolled => tell(&told, "scrolled", &"".into()),
            Event::SelectionChanged => tell(&told, "selection", &"".into()),
            Event::Found { index, count } => {
                let index = index.map_or(-1, |index| index as i32);
                tell(&told, "found", &format!("{index} of {count}").into());
            }
            Event::Ask(ask) if waits.get() => asks.borrow_mut().push(ask),
            Event::Ask(ask) => answer(terminal, &ask),
            Event::Enter(hit, mouse) => {
                let place = format!("{} at {}", hit.link.text, mouse.client_x());
                tell(&told, "enter", &place.into());
            }
            Event::Leave(hit, _) => tell(&told, "leave", &hit.link.text.into()),
            Event::Open(hit, mouse) => {
                let place = format!("{} at {}", hit.link.text, mouse.client_x());
                tell(&told, "open", &place.into());
            }
            Event::WebglLost => tell(&told, "webgl lost", &"".into()),
            Event::Fault(fault) => tell(&told, "fault", &fault.word().into()),
        };
        let system = web_sys::window().and_then(|window| window.navigator().platform().ok());
        let platform = match system.unwrap_or_default().as_str() {
            "MacIntel" => Platform::Mac,
            name if name.starts_with("Linux") => Platform::Linux,
            _ => Platform::Windows,
        };
        let terminal = Terminal::mount(
            parent,
            (columns, rows),
            options,
            platform,
            1,
            Box::new(handler),
        )?;
        Ok(Self {
            terminal,
            is_slow,
            asked,
        })
    }

    pub fn write(&self, text: String, done: Option<Function>) -> Result<(), JsError> {
        let done = done.map(|done| {
            Box::new(move || {
                done.call0(&JsValue::NULL).ok();
            }) as Box<dyn FnOnce()>
        });
        Ok(self.terminal.write(text, done)?)
    }

    pub fn reset(&self) {
        self.terminal.reset();
    }

    pub fn resize(&self, columns: usize, rows: usize) {
        self.terminal.resize(columns, rows);
    }

    pub fn configure(&self, given_options: &JsValue) -> Result<(), JsError> {
        Ok(self
            .terminal
            .configure(|options| take(options, given_options))?)
    }

    #[wasm_bindgen(js_name = setTheme)]
    pub fn set_theme(&self, name: &str) -> Result<(), JsError> {
        Ok(self.terminal.set_theme(theme(name))?)
    }

    #[wasm_bindgen(js_name = refreshFont)]
    pub fn refresh_font(&self) -> Result<(), JsError> {
        Ok(self.terminal.refresh_font()?)
    }

    #[wasm_bindgen(js_name = useWebgl)]
    pub fn use_webgl(&self, is_wanted: bool) -> Result<(), JsError> {
        Ok(self.terminal.use_webgl(is_wanted)?)
    }

    #[wasm_bindgen(js_name = isWebgl)]
    pub fn is_webgl(&self) -> bool {
        self.terminal.is_webgl()
    }

    pub fn size(&self) -> Array {
        let (columns, rows) = self.terminal.size();
        Array::of2(&columns.into(), &rows.into())
    }

    #[wasm_bindgen(js_name = cellSize)]
    pub fn cell_size(&self) -> Option<Array> {
        let (width, height) = self.terminal.cell_size()?;
        Some(Array::of2(&width.into(), &height.into()))
    }

    pub fn line(&self, index: i32) -> Option<String> {
        self.terminal.read(|content| {
            let line = content.buffer().line_at(index)?;
            Some(line.text(true, 0, None))
        })
    }

    pub fn focus(&self) {
        self.terminal.focus();
    }

    pub fn blur(&self) {
        self.terminal.blur();
    }

    #[wasm_bindgen(js_name = isFocused)]
    pub fn is_focused(&self) -> bool {
        self.terminal.is_focused()
    }

    pub fn paste(&self, text: &str) {
        self.terminal.paste(text);
    }

    #[wasm_bindgen(js_name = leaveKey)]
    pub fn leave_key(&self, name: String) {
        self.terminal
            .set_key_filter(move |event| event.key() != name);
    }

    #[wasm_bindgen(js_name = selectedText)]
    pub fn selected_text(&self) -> String {
        self.terminal.selected_text()
    }

    #[wasm_bindgen(js_name = hasSelection)]
    pub fn has_selection(&self) -> bool {
        self.terminal.has_selection()
    }

    #[wasm_bindgen(js_name = selectAll)]
    pub fn select_all(&self) {
        self.terminal.select_all();
    }

    pub fn select(&self, column: i32, line: i32, length: i32) {
        self.terminal.select(column, line, length);
    }

    #[wasm_bindgen(js_name = clearSelection)]
    pub fn clear_selection(&self) {
        self.terminal.clear_selection();
    }

    #[wasm_bindgen(js_name = scrollLines)]
    pub fn scroll_lines(&self, count: i32) {
        self.terminal.scroll_lines(count);
    }

    #[wasm_bindgen(js_name = scrollToLine)]
    pub fn scroll_to_line(&self, line: i32) {
        self.terminal.scroll_to_line(line);
    }

    #[wasm_bindgen(js_name = scrollToBottom)]
    pub fn scroll_to_bottom(&self) {
        self.terminal.scroll_to_bottom();
    }

    #[wasm_bindgen(js_name = topLine)]
    pub fn top_line(&self) -> i32 {
        self.terminal.read(|content| content.buffer().display_top)
    }

    pub fn find(&self, term: &str, is_older: bool) {
        self.terminal.find(term, is_older);
    }

    /// As the app does it, which leaves no match selected.
    #[wasm_bindgen(js_name = closeFind)]
    pub fn close_find(&self) {
        self.terminal.close_find();
        self.terminal.clear_selection();
    }

    #[wasm_bindgen(js_name = findLinksLater)]
    pub fn find_links_later(&self) {
        self.is_slow.set(true);
    }

    pub fn answer(&self) {
        let asked = self.asked.take();
        for ask in &asked {
            answer(&self.terminal, ask);
        }
    }

    /// The elements the app reads, by what they are.
    pub fn elements(&self) -> Array {
        let terminal = &self.terminal;
        [
            JsValue::from(terminal.root()),
            JsValue::from(terminal.screen()),
            JsValue::from(terminal.viewport()),
            JsValue::from(terminal.text_box()),
        ]
        .into_iter()
        .collect()
    }

    pub fn close(&self) {
        self.terminal.close();
    }
}

/// The page starts the terminals, so nothing runs by itself.
fn main() -> Result<(), Error> {
    Ok(())
}
