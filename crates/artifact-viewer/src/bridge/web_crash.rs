//! Listens in a browser window for what nobody caught, and makes [`crash`](super::crash) records of it.

use std::rc::Rc;

use js_sys::{Date, Error, JsString, Object, Reflect};
use kangentic_shared_types::{CrashRecord, Number};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{ErrorEvent, PromiseRejectionEvent, window};

use super::crash::{Thrown, WindowError, WindowNow, unhandled_rejection, window_error, window_versions};

/// What JavaScript threw.
#[must_use]
pub fn thrown(value: &JsValue) -> Thrown {
    if value.is_null() {
        return Thrown::Null;
    }
    if value.is_undefined() {
        return Thrown::Undefined;
    }
    let stack = Reflect::get(value, &"stack".into())
        .ok()
        .and_then(|stack| stack.as_string());
    if let Some(error) = value.dyn_ref::<Error>() {
        return Thrown::Error {
            name: error.name().into(),
            message: error.message().into(),
            stack,
        };
    }
    let text: JsString = value.unchecked_ref::<Object>().to_string();
    Thrown::Other {
        text: text.into(),
        stack,
    }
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
        let failed = WindowError {
            message: Reflect::get(&event, &"message".into())
                .ok()
                .and_then(|message| message.as_string()),
            filename: Some(event.filename()),
            line: Number::new(event.lineno().into()),
            column: Number::new(event.colno().into()),
        };
        send_error(window_error(&failed, &thrown(&event.error()), window_now()));
    });
    let on_rejection = Closure::<dyn Fn(PromiseRejectionEvent)>::new(move |event: PromiseRejectionEvent| {
        send(unhandled_rejection(&thrown(&event.reason()), window_now()));
    });
    // Neither can fail on a window, and there is nobody to tell yet.
    let _ = window.add_event_listener_with_callback("error", on_error.as_ref().unchecked_ref());
    let _ =
        window.add_event_listener_with_callback("unhandledrejection", on_rejection.as_ref().unchecked_ref());
    on_error.forget();
    on_rejection.forget();
}
