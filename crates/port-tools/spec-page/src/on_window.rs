//! Puts the stores on `window.__zustandStores`, each with the `getState`, `setState` and `subscribe` of zustand.
//!
//! A state that did not change is the same object, and a field that did not change keeps its value, because the
//! specs compare with `===`. A name the page has nothing for throws an error that starts with `rig:`.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use js_sys::{Array, Function, JSON, Map as JsMap, Object, Promise, Proxy, Reflect, Set as JsSet};
use kangentic_devtools_screens::renderer::store_state::StateValue;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_app::app_window::AppStores;
use kangentic_ui_stores_board::screen::Screens;
use serde_json::{Map, Value};
use wasm_bindgen::prelude::*;

use crate::page_stores::{PageStores, is_absent_in_original};
use crate::store_view::{Answer, Arguments, FUNCTION, RigError, SpecFunction, StoreView};

mod editor;
mod sign_in;
mod test_modules;

pub use test_modules::attach_webgl_renderer;

/// What zustand gives a listener back, and what the page keeps for as long as it lives.
fn forever<T: ?Sized + wasm_bindgen::closure::WasmClosure>(closure: Closure<T>) -> JsValue {
    closure.into_js_value()
}

fn error(message: &str) -> JsValue {
    js_sys::Error::new(message).into()
}

fn rig_error(problem: &RigError) -> JsValue {
    error(&problem.to_string())
}

/// Throws what a listener of a spec threw, once the store has told everybody. A throw through the store would leave
/// its other listeners untold.
fn throw_later(problem: &JsValue) {
    let throws = Function::new_with_args("problem", "queueMicrotask(() => { throw problem; });");
    // Nothing in it can fail before the page hears the error.
    let _ = throws.call1(&JsValue::UNDEFINED, problem);
}

fn caught(problem: &CaughtError) -> JsValue {
    let made = js_sys::Error::new(&problem.message);
    if let Some(name) = &problem.name {
        made.set_name(name);
    }
    made.into()
}

/// A plain value: a text, a number, a yes or no, or nothing.
fn plain(value: &Value) -> JsValue {
    match value {
        Value::Null => JsValue::NULL,
        Value::Bool(is_so) => (*is_so).into(),
        Value::String(text) => text.into(),
        Value::Number(number) => number.as_f64().into(),
        Value::Array(_) | Value::Object(_) => {
            JSON::parse(&value.to_string()).unwrap_or(JsValue::NULL)
        }
    }
}

fn to_page(value: &StateValue) -> JsValue {
    match value {
        StateValue::Plain(value) => plain(value),
        StateValue::List(items) => items.iter().map(to_page).collect::<Array>().into(),
        StateValue::Set(items) => {
            let set = JsSet::new(&JsValue::UNDEFINED);
            for item in items {
                set.add(&to_page(item));
            }
            set.into()
        }
        StateValue::Object(members) => {
            let object = Object::new();
            for (name, member) in members {
                put(&object, name, &to_page(member));
            }
            object.into()
        }
        StateValue::Map(members) => {
            let map = JsMap::new();
            for (name, member) in members {
                map.set(&name.into(), &to_page(member));
            }
            map.into()
        }
    }
}

fn put(object: &Object, name: &str, value: &JsValue) {
    // It fails for a frozen object only, and these are new.
    let _ = Reflect::set(object, &name.into(), value);
}

/// Reads a value of the spec: a `Map` as an object, a `Set` as a list, and a function as its place in `functions`.
fn from_page(value: &JsValue, functions: &mut Vec<SpecFunction>) -> Option<Value> {
    if value.is_undefined() || value.is_symbol() {
        return None;
    }
    if let Some(function) = value.dyn_ref::<Function>() {
        let function = function.clone();
        functions.push(Rc::new(move |given| {
            let given: Array = given.iter().map(plain).collect();
            // What it throws is the spec's own.
            let answer = function
                .apply(&JsValue::UNDEFINED, &given)
                .unwrap_or_default();
            from_page(&answer, &mut Vec::new()).unwrap_or_default()
        }));
        return Some(serde_json::json!({ FUNCTION: functions.len() - 1 }));
    }
    if let Some(text) = value.as_string() {
        return Some(Value::String(text));
    }
    if let Some(is_so) = value.as_bool() {
        return Some(Value::Bool(is_so));
    }
    if let Some(number) = value.as_f64() {
        let written = JSON::stringify(&number.into()).ok()?;
        return serde_json::from_str(&String::from(written)).ok();
    }
    let list = match value.dyn_ref::<JsSet>() {
        Some(set) => Some(Array::from(set)),
        None => value.dyn_ref::<Array>().cloned(),
    };
    if let Some(list) = list {
        let item = |item: JsValue| from_page(&item, functions).unwrap_or_default();
        return Some(list.iter().map(item).collect());
    }
    if !value.is_object() {
        return Some(Value::Null);
    }
    let entries = match value.dyn_ref::<JsMap>() {
        Some(map) => Array::from(map),
        None => Object::entries(value.unchecked_ref::<Object>()),
    };
    let mut members = Map::new();
    for entry in entries.iter() {
        let entry: Array = entry.unchecked_into();
        if let Some(member) = from_page(&entry.get(1), functions) {
            let key = entry.get(0);
            let name = key
                .as_string()
                .or_else(|| JSON::stringify(&key).ok().map(String::from));
            members.insert(name.unwrap_or_default(), member);
        }
    }
    Some(Value::Object(members))
}

/// The state a spec read last.
#[derive(Default)]
struct Shown {
    /// The fields and actions, with nothing in front of them.
    members: Option<Object>,
    /// What the spec gets: `members` behind a proxy that names a member the page lacks.
    state: Option<JsValue>,
    changed: HashSet<&'static str>,
}

struct Page {
    view: Box<dyn StoreView>,
    screens: Screens,
    shown: RefCell<Shown>,
}

impl Page {
    fn get_state(self: &Rc<Self>) -> Result<JsValue, JsValue> {
        {
            let shown = self.shown.borrow();
            if let Some(state) = &shown.state
                && shown.changed.is_empty()
            {
                return Ok(state.clone());
            }
        }
        let StateValue::Object(fields) = self.view.read().map_err(|problem| rig_error(&problem))?
        else {
            return Err(error("rig: a state is an object"));
        };
        let (last, changed) = {
            let mut shown = self.shown.borrow_mut();
            (shown.members.take(), std::mem::take(&mut shown.changed))
        };
        let members = Object::new();
        if let Some(last) = &last {
            Object::assign(&members, last);
        } else {
            for action in self.view.actions() {
                put(&members, action, &self.action(action));
            }
        }
        for (name, value) in &fields {
            if last.is_none() || changed.contains(name.as_str()) {
                put(&members, name, &to_page(value));
            }
        }
        let state = named(self.view.name(), &members);
        let mut shown = self.shown.borrow_mut();
        shown.members = Some(members);
        shown.state = Some(state.clone());
        Ok(state)
    }

    fn action(self: &Rc<Self>, name: &'static str) -> JsValue {
        let page = Rc::clone(self);
        let call =
            Closure::<dyn Fn(Array) -> Result<JsValue, JsValue>>::new(move |given: Array| {
                page.call(name, &given)
            });
        // `call` takes one list, and an action takes its arguments one by one.
        let spread = Function::new_with_args("call", "return (...given) => call(given);");
        spread
            .call1(&JsValue::UNDEFINED, &forever(call))
            .unwrap_or(JsValue::UNDEFINED)
    }

    fn call(&self, name: &str, given: &Array) -> Result<JsValue, JsValue> {
        let mut arguments = Arguments::default();
        let store = self.view.name();
        // A default of the original counts for a missing value and for `undefined`.
        let mut count = given.length();
        while count > 0 && given.get(count - 1).is_undefined() {
            count -= 1;
        }
        let values: VecDeque<Value> = given
            .iter()
            .zip(0..count)
            .map(|(value, place)| {
                let value = filled(
                    "argument",
                    &[store.into(), name.into(), place.into(), value],
                );
                from_page(&value, &mut arguments.functions).unwrap_or_default()
            })
            .collect();
        arguments.values = values;
        let _screens = self.screens.enter();
        let answer = self
            .view
            .call(name, arguments)
            .map_err(|problem| rig_error(&problem))?;
        Ok(match answer {
            Answer::Nothing => JsValue::UNDEFINED,
            Answer::Now(value) => to_page(&value.into()),
            Answer::Later(work) => {
                let promise: Promise = wasm_bindgen_futures::future_to_promise(async move {
                    match work.await {
                        Ok(value) => {
                            Ok(value.map_or(JsValue::UNDEFINED, |value| to_page(&value.into())))
                        }
                        Err(problem) => Err(caught(&problem)),
                    }
                });
                promise.into()
            }
        })
    }

    /// `setState`, with a part of the state or a function that gives one.
    fn set_state(self: &Rc<Self>, part: &JsValue) -> Result<(), JsValue> {
        let part = match part.dyn_ref::<Function>() {
            Some(function) => function.call1(&JsValue::UNDEFINED, &self.get_state()?)?,
            None => part.clone(),
        };
        let part = self.new_members(&part)?;
        let mut functions = Vec::new();
        let Some(Value::Object(part)) = from_page(&part, &mut functions) else {
            return Ok(());
        };
        let _screens = self.screens.enter();
        self.view.write(part).map_err(|problem| rig_error(&problem))
    }

    /// The members that are another value than the page's own. A spec may give the whole state back with one field
    /// changed.
    fn new_members(self: &Rc<Self>, part: &JsValue) -> Result<JsValue, JsValue> {
        if !part.is_object() {
            return Ok(part.clone());
        }
        self.get_state()?;
        let shown = self.shown.borrow();
        let changed = Object::new();
        for entry in Object::entries(part.unchecked_ref::<Object>()).iter() {
            let entry: Array = entry.unchecked_into();
            let (name, value) = (entry.get(0), entry.get(1));
            let known = shown
                .members
                .as_ref()
                .filter(|members| Reflect::has(members, &name).unwrap_or(false))
                .map(|members| Reflect::get(members, &name));
            if !matches!(known, Some(Ok(known)) if Object::is(&known, &value)) {
                // JSON has no `undefined`, and the port has one empty value.
                let value = if value.is_undefined() {
                    JsValue::NULL
                } else {
                    value
                };
                let value = filled("field", &[self.view.name().into(), name.clone(), value]);
                Reflect::set(&changed, &name, &value)?;
            }
        }
        Ok(changed.into())
    }

    fn subscribe(self: &Rc<Self>, listener: Function) -> Result<JsValue, JsValue> {
        let page = Rc::clone(self);
        let last = RefCell::new(self.get_state()?);
        let hearing = self.view.subscribe(Box::new(move |_| {
            let told = page.get_state().and_then(|state| {
                let before = last.replace(state.clone());
                listener.call2(&JsValue::UNDEFINED, &state, &before)
            });
            if let Err(problem) = told {
                throw_later(&problem);
            }
        }));
        let hearing = Rc::new(RefCell::new(Some(hearing)));
        // A spec that never stops listening throws the function away, and the browser then frees what it holds.
        std::mem::forget(Rc::clone(&hearing));
        Ok(forever(Closure::<dyn Fn()>::new(move || {
            drop(hearing.take())
        })))
    }
}

/// The last argument, with the members a spec left out. `scripts/port-spec/page-core.mjs` puts them in.
fn filled(way: &str, given: &[JsValue]) -> JsValue {
    let value = given.last().cloned().unwrap_or(JsValue::UNDEFINED);
    let member =
        |of: &JsValue, name: &str| Reflect::get(of, &name.into()).unwrap_or(JsValue::UNDEFINED);
    let ways = member(&js_sys::global(), "__portSpecFill");
    if ways.is_undefined() {
        return value;
    }
    match member(&ways, way).dyn_ref::<Function>() {
        Some(fill) => fill
            .apply(&JsValue::UNDEFINED, &given.iter().collect::<Array>())
            .unwrap_or(value),
        None => value,
    }
}

/// The members behind a proxy that throws for a name the page lacks, so the case is filed under the rig.
fn named(store: &'static str, members: &Object) -> JsValue {
    let handler = Object::new();
    let get = Closure::<dyn Fn(Object, JsValue) -> Result<JsValue, JsValue>>::new(
        move |members: Object, key: JsValue| {
            let is_there = Reflect::has(&members, &key)?;
            match key.as_string() {
                // What a promise and `JSON.stringify` look for in any object.
                Some(name)
                    if !is_there
                        && name != "then"
                        && name != "toJSON"
                        && !is_absent_in_original(store, &name) =>
                {
                    Err(rig_error(&RigError::NoMember {
                        store,
                        member: name,
                    }))
                }
                _ => Reflect::get(&members, &key),
            }
        },
    );
    put(&handler, "get", &forever(get));
    Proxy::new(members, &handler).into()
}

fn store_object(page: &Rc<Page>) -> Object {
    let object = Object::new();
    let reads = Rc::clone(page);
    let get_state = Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(move || reads.get_state());
    put(&object, "getState", &forever(get_state));
    let writes = Rc::clone(page);
    let set_state = Closure::<dyn Fn(JsValue) -> Result<(), JsValue>>::new(move |part: JsValue| {
        writes.set_state(&part)
    });
    put(&object, "setState", &forever(set_state));
    let hears = Rc::clone(page);
    let subscribe =
        Closure::<dyn Fn(Function) -> Result<JsValue, JsValue>>::new(move |listener: Function| {
            hears.subscribe(listener)
        });
    put(&object, "subscribe", &forever(subscribe));
    object
}

/// Shows the stores on the window, and `modules` with the ones of `test_modules.rs`. Call it once, where the screens run.
pub fn show(stores: &PageStores, modules: &Object, page: &AppStores) {
    let screens = Screens::here();
    let all = Object::new();
    for view in stores.views() {
        let name = view.name();
        let page = Rc::new(Page {
            view,
            screens: screens.clone(),
            shown: RefCell::default(),
        });
        let marks = Rc::clone(&page);
        let marking = page.view.subscribe(Box::new(move |changed| {
            marks.shown.borrow_mut().changed.extend(changed);
        }));
        // For as long as the page lives.
        std::mem::forget(marking);
        put(&all, name, &store_object(&page));
    }
    if let Some(window) = web_sys::window() {
        put(&window, "__zustandStores", &all);
        test_modules::show(&window, modules, page);
        editor::show(&window, &screens);
    }
}
