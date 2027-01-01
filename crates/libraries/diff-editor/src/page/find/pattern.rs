//! The browser's own regular expressions, so that a search means here what it means in the original.

use std::rc::Rc;

use js_sys::{Array, Function, JsString, Reflect};
use wasm_bindgen::{JsCast, JsValue};

use crate::view::find::search::{Finder, Pattern};

struct PagePattern {
    pattern: JsValue,
    exec: Function,
}

/// `RegExp::new` of `js-sys` does not hand on what the browser says about a source that is none.
fn made(source: &str, flags: &str) -> Result<JsValue, JsValue> {
    let constructor: Function = Reflect::get(&js_sys::global(), &"RegExp".into())?.dyn_into()?;
    Reflect::construct(&constructor, &Array::of2(&source.into(), &flags.into()))
}

/// What is wrong with a source, in the words of the browser.
pub(in crate::page) fn problem(source: &str) -> Option<String> {
    let error = made(source, "gu").err()?;
    let message = Reflect::get(&error, &"message".into()).ok();
    Some(
        message
            .and_then(|message| message.as_string())
            .unwrap_or_default(),
    )
}

pub(in crate::page) fn compile(
    source: &str,
    matches_case: bool,
    goes_over_lines: bool,
) -> Option<Rc<dyn Pattern>> {
    let case = if matches_case { "" } else { "i" };
    let lines = if goes_over_lines { "m" } else { "" };
    let pattern = made(source, &format!("g{case}{lines}u")).ok()?;
    let exec = Reflect::get(&pattern, &"exec".into())
        .ok()?
        .dyn_into()
        .ok()?;
    Some(Rc::new(PagePattern { pattern, exec }))
}

impl Pattern for PagePattern {
    fn finder<'text>(&'text self, text: &'text [u16]) -> Finder<'text> {
        let text = JsString::from(String::from_utf16_lossy(text));
        let read = |of: &JsValue, name: &str| Reflect::get(of, &name.into()).ok();
        Box::new(move |from| {
            let from = u32::try_from(from).ok()?;
            Reflect::set(&self.pattern, &"lastIndex".into(), &from.into()).ok()?;
            let found = self.exec.call1(&self.pattern, &text).ok()?;
            if found.is_null() {
                return None;
            }
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "it is the index of a character"
            )]
            let start = read(&found, "index")?.as_f64()? as usize;
            let words: JsString = read(&found, "0")?.dyn_into().ok()?;
            Some(start..start + usize::try_from(words.length()).ok()?)
        })
    }
}
