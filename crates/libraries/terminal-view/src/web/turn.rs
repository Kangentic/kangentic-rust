//! Takes output in without keeping the page from drawing.
//!
//! xterm gives each terminal 12 ms at a time, so four that print at once hold the page for 48 ms. Here all
//! terminals of a page share one queue and one time limit for each frame, and take turns.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{MessageChannel, MessagePort};

use super::Error;
use super::timers::timers_of;

/// How long the page is kept busy for each frame, in milliseconds. The drawing has to fit beside it in 16.7.
const LONGEST: f64 = 8.0;
/// How long to wait for a frame. A window behind others gets few or none.
const FRAME_WAIT: i32 = 50;

/// Something with output that waits.
pub(super) trait Waiting {
    /// Takes one piece in. Returns whether more waits.
    fn take_piece(&self) -> bool;
}

struct Queue {
    waiting: VecDeque<Weak<dyn Waiting>>,
    /// A turn is on its way, or running.
    is_asked: bool,
    port: MessagePort,
    /// Kept so the browser can call it.
    _run: Closure<dyn FnMut()>,
    go_on: Closure<dyn FnMut()>,
    /// The frame and the timer the next turn waits for.
    holds: Option<(f64, f64)>,
}

thread_local! {
    static QUEUE: RefCell<Option<Queue>> = const { RefCell::new(None) };
}

/// Milliseconds on a clock that never goes back.
pub(super) fn now() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or_else(js_sys::Date::now, |performance| performance.now())
}

/// Puts a terminal in the queue. The page is told through a message, because the browser holds back
/// timers that start one another by 4 ms, and in a page nobody sees by a second.
pub(super) fn wait(one: Weak<dyn Waiting>) -> Result<(), Error> {
    QUEUE.with_borrow_mut(|queue| {
        let queue = match queue {
            Some(queue) => queue,
            None => queue.insert(new_queue()?),
        };
        queue.waiting.push_back(one);
        ask(queue)
    })
}

fn new_queue() -> Result<Queue, Error> {
    let channel = MessageChannel::new()?;
    let run = Closure::<dyn FnMut()>::new(run);
    channel
        .port1()
        .set_onmessage(Some(run.as_ref().unchecked_ref()));
    Ok(Queue {
        waiting: VecDeque::new(),
        is_asked: false,
        port: channel.port2(),
        _run: run,
        go_on: Closure::new(go_on),
        holds: None,
    })
}

/// Lets the browser draw before the next turn. Turns that follow one another without a pause can keep a
/// frame waiting for long.
fn hold(queue: &mut Queue) -> Result<(), Error> {
    if queue.waiting.is_empty() {
        return Ok(());
    }
    let window = web_sys::window().ok_or(Error::Missing("window"))?;
    if window.document().is_none_or(|document| document.hidden()) {
        // Nothing is drawn, and timers run once a second.
        return ask(queue);
    }
    let go_on = queue.go_on.as_ref().unchecked_ref();
    queue.holds = Some((
        timers_of(&window).request_animation_frame(go_on)?,
        timers_of(&window).set_timeout(go_on, FRAME_WAIT)?,
    ));
    Ok(())
}

/// The frame is being drawn, and the message comes after it.
fn go_on() {
    QUEUE.with_borrow_mut(|queue| {
        if let Some(queue) = queue
            && let Some((frame, timer)) = queue.holds.take()
        {
            if let Some(window) = web_sys::window() {
                timers_of(&window).cancel_animation_frame(frame);
                timers_of(&window).clear_timeout(timer);
            }
            // The page is going away when it takes no message any more.
            ask(queue).ok();
        }
    });
}

fn ask(queue: &mut Queue) -> Result<(), Error> {
    if !queue.is_asked && queue.holds.is_none() && !queue.waiting.is_empty() {
        queue.port.post_message(&JsValue::NULL)?;
        queue.is_asked = true;
    }
    Ok(())
}

fn next() -> Option<Rc<dyn Waiting>> {
    QUEUE.with_borrow_mut(|queue| {
        let queue = queue.as_mut()?;
        loop {
            if let Some(one) = queue.waiting.pop_front()?.upgrade() {
                return Some(one);
            }
        }
    })
}

fn run() {
    let start = now();
    // Nothing of the queue is held while a terminal works, because its owner may write again.
    while let Some(one) = next() {
        if one.take_piece() {
            QUEUE.with_borrow_mut(|queue| {
                if let Some(queue) = queue {
                    queue.waiting.push_back(Rc::downgrade(&one));
                }
            });
        }
        if now() - start >= LONGEST {
            break;
        }
    }
    QUEUE.with_borrow_mut(|queue| {
        if let Some(queue) = queue {
            queue.is_asked = false;
            // The page is going away when it takes neither.
            hold(queue).or_else(|_| ask(queue)).ok();
        }
    });
}
