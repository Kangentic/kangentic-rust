//! The terminal as the demo's scripts call it, in the shape that `demo/replay-emulator.ts` has.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{JsString, Object, Promise, Reflect};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use super::{ReplayFrame, ReplayTerminal};

/// A session's start comes as one text of up to 4 million letters. The page's memory never shrinks again, so it takes
/// this many at a time.
const PART: u32 = 64 * 1024;

type Shared = Rc<RefCell<Option<ReplayTerminal>>>;

/// What the scripts wait for before their first terminal. It is here already, and they wait because a build with xterm.js
/// has to fetch it.
pub fn loader() -> JsValue {
    let load = Closure::<dyn Fn() -> Promise>::new(|| {
        let create = Closure::<dyn Fn(u32, u32) -> JsValue>::new(|columns: u32, rows: u32| {
            let terminal = ReplayTerminal::new(columns as usize, rows as usize);
            handle(Rc::new(RefCell::new(Some(terminal))))
        });
        let module = object([("createReplayEmulator", create.into_js_value())]);
        Promise::resolve(&module)
    });
    load.into_js_value()
}

/// The functions stay with the page, some bytes for each terminal. What a terminal holds goes with `dispose`.
fn handle(terminal: Shared) -> JsValue {
    let write = {
        let terminal = Rc::clone(&terminal);
        Closure::<dyn Fn(JsString) -> Promise>::new(move |text: JsString| {
            if let Some(terminal) = terminal.borrow_mut().as_mut() {
                write_in_parts(terminal, &text);
            }
            Promise::resolve(&JsValue::UNDEFINED)
        })
    };
    let frame = {
        let terminal = Rc::clone(&terminal);
        Closure::<dyn Fn(u32) -> JsValue>::new(move |rows_above: u32| {
            let mut terminal = terminal.borrow_mut();
            let frame = terminal
                .as_mut()
                .map(|terminal| terminal.frame(rows_above as usize));
            frame.map_or(JsValue::UNDEFINED, shown)
        })
    };
    let dispose = Closure::<dyn Fn()>::new(move || drop(terminal.take()));
    object([
        ("write", write.into_js_value()),
        ("frame", frame.into_js_value()),
        ("dispose", dispose.into_js_value()),
    ])
}

fn write_in_parts(terminal: &mut ReplayTerminal, text: &JsString) {
    let mut start = 0;
    while start < text.length() {
        let end = part_end(text, start);
        terminal.write(&String::from(text.slice(start, end)));
        start = end;
    }
}

/// Where a part ends: ahead of an escape code, so that none is cut in two, or else between two letters.
fn part_end(text: &JsString, start: u32) -> u32 {
    let end = start + PART;
    if end >= text.length() {
        return text.length();
    }
    let code = i32::try_from(end).map_or(-1, |end| text.last_index_of("\x1b", end));
    if let Some(code) = u32::try_from(code).ok().filter(|code| *code > start) {
        return code;
    }
    // The second half of a letter that JavaScript has as two.
    let is_half = (0xDC00..0xE000).contains(&(text.char_code_at(end) as u32));
    if is_half { end - 1 } else { end }
}

fn shown(frame: ReplayFrame) -> JsValue {
    object([
        ("frame", frame.frame.into()),
        ("cursorHidden", frame.cursor_hidden.into()),
        ("scrolledRows", (frame.scrolled_rows as f64).into()),
        ("alternate", frame.alternate.into()),
        ("historyCleared", frame.history_cleared.into()),
    ])
}

fn object<const COUNT: usize>(members: [(&str, JsValue); COUNT]) -> JsValue {
    let object = Object::new();
    for (name, value) in members {
        // A new object takes any member.
        let _ = Reflect::set(&object, &name.into(), &value);
    }
    object.into()
}
