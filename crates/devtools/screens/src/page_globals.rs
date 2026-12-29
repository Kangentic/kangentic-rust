//! Functions on `window` that the inspection server calls from outside the page.

use js_sys::{JSON, Object, Reflect};
use serde::Serialize;
use wasm_bindgen::prelude::*;

/// What a function on `window` returns or throws.
pub(crate) type Answer = Result<JsValue, JsValue>;
type Call = dyn Fn(JsValue, JsValue) -> Answer;

/// The functions one part of the developer tools has put on `window`. They go when this is dropped.
pub(crate) struct PageGlobals {
    window: web_sys::Window,
    names: Vec<&'static str>,
    calls: Vec<Closure<Call>>,
}

impl PageGlobals {
    /// `None` where there is no page.
    pub fn new() -> Option<Self> {
        Some(Self {
            window: kangentic_ui_common::page::window()?,
            names: Vec::new(),
            calls: Vec::new(),
        })
    }

    fn function(&mut self, call: impl Fn(JsValue, JsValue) -> Answer + 'static) -> JsValue {
        let call = Closure::<Call>::new(call);
        let function = call.as_ref().clone();
        self.calls.push(call);
        function
    }

    pub fn put(&mut self, name: &'static str, value: &JsValue) {
        // It fails only on a frozen object, and `window` is none.
        let _ = Reflect::set(&self.window, &name.into(), value);
        self.names.push(name);
    }

    /// Puts one function there. It gets the first two arguments, `undefined` for one that is missing.
    pub fn call(
        &mut self,
        name: &'static str,
        call: impl Fn(JsValue, JsValue) -> Answer + 'static,
    ) {
        let function = self.function(call);
        self.put(name, &function);
    }

    /// Puts an object with several functions there.
    pub fn methods<const COUNT: usize>(
        &mut self,
        name: &'static str,
        methods: [(&str, Box<Call>); COUNT],
    ) {
        let object = Object::new();
        for (method, call) in methods {
            let function = self.function(call);
            // A new object takes every property.
            let _ = Reflect::set(&object, &method.into(), &function);
        }
        self.put(name, &object);
    }
}

impl Drop for PageGlobals {
    fn drop(&mut self) {
        for name in &self.names {
            // `put` made them, and they can go again.
            let _ = Reflect::delete_property(&self.window, &(*name).into());
        }
    }
}

/// The value as a plain object of the page, so the server gets all of it.
pub(crate) fn answer(value: &impl Serialize) -> Answer {
    let text = serde_json::to_string(value).map_err(|error| JsError::new(&error.to_string()))?;
    JSON::parse(&text)
}
