//! What this crate asks of the window it runs in, besides the stores.
//!
//! Whoever starts the app gives one type that does all of it, with no decision in it. A test gives a fake.

use futures_util::future::LocalBoxFuture;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::toasts::NewToast;
pub use kangentic_ui_stores::window::Answer;

use crate::datetime::LocalTime;

/// What more than one module here needs.
pub trait HooksWindow {
    /// Runs work that nobody waits for. It must go on when the screen that started it goes away.
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
    /// The project whose board shows.
    fn current_project_id(&self) -> Option<String>;
    fn add_toast(&self, toast: NewToast);
    /// `openTaskFromNotification`
    fn open_task(&self, project_id: &str, task_id: &str);

    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }
}

/// Whether the person is in this window.
pub trait WindowFocus {
    /// Calls `run` each time the window loses the focus, until what comes back is dropped. `run` can drop it.
    fn on_blur(&self, run: Box<dyn Fn()>) -> Subscription;
    /// The same for each time the window gets the focus.
    fn on_focus(&self, run: Box<dyn Fn()>) -> Subscription;
}
