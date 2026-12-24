//! What stands between a window and the app.
//!
//! - [`buffered_push`] keeps a push that comes before anyone listens.
//! - [`push_guard`] reports a listener that fails, and [`crash`] is the record it is reported as.
//! - [`pty_port`] is the window's end of its direct line to the terminals.
//! - [`local_fonts`] lists the fonts a terminal can use.
//! - [`guest`] is the script that runs in every web page the Browser pane opens.

pub mod buffered_push;
pub mod crash;
pub mod guest;
pub mod local_fonts;
pub mod pty_port;
pub mod push_guard;
#[cfg(target_arch = "wasm32")]
pub mod web_fonts;

/// Someone who listens. It stops when this is dropped.
#[must_use = "the listener stops when this is dropped"]
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl Subscription {
    fn new(stop: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(stop)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}
