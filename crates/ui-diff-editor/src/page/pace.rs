//! Work in pieces, so that the page draws and answers in between.

use std::cell::Cell;

use js_sys::Promise;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::MessageChannel;

use super::{Error, document, now, window};
use crate::compare::Pace;

/// How long to wait for a frame. A window behind others gets few or none.
const FRAME_WAIT: i32 = 50;
/// How long one piece of work may keep the page, in milliseconds.
pub(super) const PIECE: f64 = 8.0;

/// Counts from the last time the page could draw.
pub(super) struct PagePace(Cell<f64>);

impl PagePace {
    pub(super) fn new() -> Self {
        Self(Cell::new(now()))
    }
}

impl Pace for PagePace {
    fn now(&self) -> f64 {
        now()
    }

    async fn breathe(&self) {
        if now() - self.0.get() >= PIECE {
            breathe().await;
            self.0.set(now());
        }
    }
}

/// Comes back after the page had the chance to draw.
pub(super) async fn breathe() {
    let is_hidden = document().is_ok_and(|document| document.hidden());
    if !is_hidden && let Ok(frame) = frame() {
        // Neither of the two ever fails, and then the message below is enough.
        JsFuture::from(frame).await.ok();
    }
    // The frame is drawn after its callbacks, and a message comes after that.
    if let Ok(message) = message() {
        JsFuture::from(message).await.ok();
    }
}

fn frame() -> Result<Promise, Error> {
    let window = window()?;
    Ok(Promise::new(&mut |resolve, _| {
        window.request_animation_frame(&resolve).ok();
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, FRAME_WAIT)
            .ok();
    }))
}

fn message() -> Result<Promise, Error> {
    let channel = MessageChannel::new()?;
    Ok(Promise::new(&mut |resolve, _| {
        let port = channel.port1();
        let own = port.clone();
        let heard = Closure::once_into_js(move || {
            own.close();
            resolve.call0(&wasm_bindgen::JsValue::NULL).ok();
        });
        port.set_onmessage(Some(heard.unchecked_ref()));
        channel.port2().post_message(&wasm_bindgen::JsValue::NULL).ok();
    }))
}
