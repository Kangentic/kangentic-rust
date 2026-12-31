//! Listens in a browser window for what nobody caught, and makes [`crash`](super::crash) records of it.

use std::rc::Rc;

use js_sys::{Date, Error, Function, Reflect};
use kangentic_shared_types::{CrashRecord, Number};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{ErrorEvent, PromiseRejectionEvent, window};

use super::crash::{
    Thrown, WindowError, WindowNow, unhandled_rejection, window_error, window_versions,
};

/// A member of an object. `undefined` for one that is not there or cannot be read. The getters of `js-sys` and
/// `web-sys` throw where a member is not of its usual type, and a page can throw any value.
fn member(value: &JsValue, name: &str) -> JsValue {
    Reflect::get(value, &name.into()).unwrap_or(JsValue::UNDEFINED)
}

/// `String(value)`. `None` for a value that cannot be made text, where JavaScript throws.
pub(super) fn text_of(value: &JsValue) -> Option<String> {
    let string: Function = member(&js_sys::global(), "String").dyn_into().ok()?;
    string.call1(&JsValue::UNDEFINED, value).ok()?.as_string()
}

fn stack_of(value: &JsValue) -> Option<String> {
    // A function is no object here, and its stack is left out.
    value
        .is_object()
        .then(|| member(value, "stack").as_string())
        .flatten()
}

/// What JavaScript threw. `None` for a value that cannot be made text.
#[must_use]
pub fn thrown(value: &JsValue) -> Option<Thrown> {
    if value.is_null() {
        return Some(Thrown::Null);
    }
    if value.is_undefined() {
        return Some(Thrown::Undefined);
    }
    let stack = stack_of(value);
    if value.is_instance_of::<Error>() {
        let message = member(value, "message");
        return Some(Thrown::Error {
            name: member(value, "name")
                .as_string()
                .unwrap_or_else(|| "Error".to_owned()),
            message: text_of(&message).unwrap_or_default(),
            stack,
        });
    }
    let text = text_of(value)?;
    Some(Thrown::Other { text, stack })
}

/// The window now.
#[must_use]
pub fn window_now() -> WindowNow {
    let href = window().and_then(|window| window.location().href().ok());
    WindowNow {
        time: Date::new_0().to_iso_string().into(),
        href: href.unwrap_or_default(),
        versions: window_versions(None, None, None),
    }
}

/// Listens for as long as the window lives. Call it once, before any screen.
pub fn listen_for_uncaught(send: impl Fn(CrashRecord) + 'static) {
    let Some(window) = window() else { return };
    let send = Rc::new(send);

    let send_error = Rc::clone(&send);
    let on_error = Closure::<dyn Fn(ErrorEvent)>::new(move |event: ErrorEvent| {
        let error = member(&event, "error");
        // `String(event.error)` stands in for a missing message, whatever kind of error it is.
        let error_text = || {
            let is_there = !error.is_null() && !error.is_undefined();
            is_there.then(|| text_of(&error)).flatten()
        };
        let text = |name: &str| member(&event, name).as_string();
        let number = |name: &str| Number::new(member(&event, name).as_f64().unwrap_or(f64::NAN));
        let failed = WindowError {
            message: text("message").or_else(error_text),
            filename: text("filename"),
            line: number("lineno"),
            column: number("colno"),
        };
        // With a message, an error that cannot be made text still gives a record.
        let without_text = || {
            failed.message.is_some().then(|| Thrown::Other {
                text: String::new(),
                stack: stack_of(&error),
            })
        };
        if let Some(error) = thrown(&error).or_else(without_text) {
            send_error(window_error(&failed, &error, window_now()));
        }
    });
    let on_rejection =
        Closure::<dyn Fn(PromiseRejectionEvent)>::new(move |event: PromiseRejectionEvent| {
            // The original's listener fails on a reason that cannot be made text, and sends nothing.
            if let Some(reason) = thrown(&event.reason()) {
                send(unhandled_rejection(&reason, window_now()));
            }
        });
    // Neither can fail on a window, and there is nobody to tell yet.
    let _ = window.add_event_listener_with_callback("error", on_error.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback(
        "unhandledrejection",
        on_rejection.as_ref().unchecked_ref(),
    );
    on_error.forget();
    on_rejection.forget();
}
