//! What the stateful helpers ask of the page they run in.
//!
//! The screens' framework is not settled yet, so there is no implementation on a real page here. Whoever
//! starts the app gives one, with no decision in it: each function is one call into the page. `Clock` and
//! `Spawn` are those of `kangentic_ui_helpers_board::page`.

/// Names a timer that has not run yet.
pub type TimerId = u32;

/// The window's clock and timers.
pub trait Timers {
    /// Milliseconds since the page opened (`performance.now()`).
    fn now(&self) -> f64;
    /// Runs `run` once, on a later turn of the event loop and never inside this call.
    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId;
    /// Stops a timer. One that ran already, or never was, is no error.
    fn clear_timeout(&self, timer: TimerId);
}

/// Work for when the window has nothing to do (`requestIdleCallback`). Not every browser engine has it.
pub trait IdleCallbacks {
    fn request_idle_callback(&self, run: Box<dyn FnOnce()>);
}

/// The window's frames.
pub trait Frames {
    /// Runs `run` once, just before the window draws its next frame, with that frame's time. A frame asked for
    /// inside `run` is the one after it. A window that is out of sight draws none.
    fn request_frame(&self, run: Box<dyn FnOnce(f64)>);
}

/// Work for right after the code that runs now.
pub trait Microtasks {
    /// Runs `run` before the page does anything else, and never inside this call.
    fn queue_microtask(&self, run: Box<dyn FnOnce()>);
}
