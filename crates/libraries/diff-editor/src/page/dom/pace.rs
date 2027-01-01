//! Work in pieces, so that the page draws and answers in between.

use std::cell::Cell;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use js_sys::Promise;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{MessageChannel, Performance};

use crate::compare::Pace;
use crate::page::{Error, document, now, window};

/// How long to wait for a frame. A window behind others gets few or none.
const FRAME_WAIT: i32 = 50;
/// How long one piece of work may keep the page, in milliseconds.
pub(in crate::page) const PIECE: f64 = 8.0;
/// Every how many steps a comparison looks at the clock. A step takes some microseconds, and a look one of them.
const STEPS: u32 = 16;

/// Counts from the last time the page could draw.
pub(in crate::page) struct PagePace {
    clock: Option<Performance>,
    steps: Cell<u32>,
    /// When it last looked at the clock.
    seen: Cell<f64>,
    since: Cell<f64>,
    /// How long it has waited for the page so far.
    rested: Cell<f64>,
}

impl PagePace {
    pub(in crate::page) fn new() -> Self {
        let start = now();
        Self {
            clock: window().ok().and_then(|window| window.performance()),
            steps: Cell::new(0),
            seen: Cell::new(start),
            since: Cell::new(start),
            rested: Cell::new(0.0),
        }
    }

    fn look(&self) -> f64 {
        let time = self.clock.as_ref().map_or_else(now, Performance::now);
        self.seen.set(time);
        time
    }
}

impl Pace for PagePace {
    /// The time that was worked. The original has a limit for that alone, because its worker never waits for the page.
    fn now(&self) -> f64 {
        self.seen.get() - self.rested.get()
    }

    async fn breathe(&self) {
        self.steps.set(self.steps.get().wrapping_add(1));
        if !self.steps.get().is_multiple_of(STEPS) {
            return;
        }
        let before = self.look();
        if before - self.since.get() >= PIECE {
            take_turns().await;
            self.since.set(self.look());
            self.rested
                .set(self.rested.get() + self.since.get() - before);
        }
    }
}

/// Does work until it is done or nobody waits for it any more, which it finds out after each rest.
pub(in crate::page) async fn while_wanted<T>(
    work: impl Future<Output = T>,
    is_wanted: impl Fn() -> bool,
) -> Option<T> {
    let mut work = pin!(work);
    poll_fn(|context| {
        if is_wanted() {
            work.as_mut().poll(context).map(Some)
        } else {
            Poll::Ready(None)
        }
    })
    .await
}

/// Comes back after the page had the chance to draw.
pub(in crate::page) async fn breathe() {
    let is_hidden = document().is_ok_and(|document| document.hidden());
    if !is_hidden && let Ok(frame) = frame() {
        // Neither of the two ever fails, and then the message below is enough.
        JsFuture::from(frame).await.ok();
    }
    // The frame is drawn after its callbacks, and a message comes after that.
    take_turns().await;
}

/// Lets the page do what is waiting: a key, a scroll, or a frame when it is time for one. Without any of those it comes
/// back at once, where [`breathe`] would let half of the time go by.
pub(in crate::page) async fn take_turns() {
    // It never fails, and then the work goes on at once.
    turn().await.ok();
}

async fn turn() -> Result<(), Error> {
    JsFuture::from(message()?).await?;
    Ok(())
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
            // Resolving a promise does not throw.
            resolve.call0(&wasm_bindgen::JsValue::NULL).ok();
        });
        port.set_onmessage(Some(heard.unchecked_ref()));
        // `null` can always be sent.
        channel
            .port2()
            .post_message(&wasm_bindgen::JsValue::NULL)
            .ok();
    }))
}
