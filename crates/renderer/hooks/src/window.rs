//! What this crate asks of the window it runs in, besides the stores.
//!
//! Whoever starts the app gives one type that does all of it, with no decision in it. A test gives a fake.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::toasts::NewToast;
pub use kangentic_ui_stores::window::Answer;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::page::Timers;

use crate::format::datetime::LocalTime;

/// What more than one module here needs. What it spawns must go on when the screen that started it goes away.
pub trait HooksWindow: Spawn {
    /// The project whose board shows.
    fn current_project_id(&self) -> Option<String>;
    fn add_toast(&self, toast: NewToast);
    /// `openTaskFromNotification`
    fn open_task(&self, project_id: &str, task_id: &str);

    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }
}

/// Ends the wait for an answer when the second one is dropped.
pub(crate) fn until_dropped() -> (Rc<Cell<bool>>, Subscription) {
    let is_over = Rc::new(Cell::new(false));
    let ends = Rc::clone(&is_over);
    (is_over, Subscription::new(move || ends.set(true)))
}

/// Runs `run` later, unless what comes back is dropped first.
pub(crate) fn later(
    timers: &Rc<dyn Timers>,
    delay_ms: f64,
    run: impl FnOnce() + 'static,
) -> Subscription {
    let timer = timers.set_timeout(delay_ms, Box::new(run));
    let timers = Rc::clone(timers);
    Subscription::new(move || timers.clear_timeout(timer))
}

/// Whether the person is in this window.
pub trait WindowFocus {
    /// Calls `run` each time the window loses the focus, until what comes back is dropped. `run` can drop it.
    fn on_blur(&self, run: Box<dyn Fn()>) -> Subscription;
    /// The same for each time the window gets the focus.
    fn on_focus(&self, run: Box<dyn Fn()>) -> Subscription;
}
