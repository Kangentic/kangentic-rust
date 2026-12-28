//! The way from another thread to what lives on the app's own.
//!
//! The messages are not `Send`, and some of the crates they work with ask from a thread of their own. The original has
//! one thread, so there the same question is a plain call.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, ThreadId};

use kangentic_config::databases::debug_assert_none_held;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

type Job<App> = Box<dyn FnOnce(&Rc<App>) + Send>;

thread_local! {
    /// What the handles of this thread lead to, by the number of the handle.
    static SERVED: RefCell<HashMap<u64, Box<dyn Any>>> = RefCell::default();
}

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Asks something of the app's thread, from any thread.
pub struct AppThread<App> {
    number: u64,
    thread: ThreadId,
    jobs: UnboundedSender<Job<App>>,
}

impl<App> Clone for AppThread<App> {
    fn clone(&self) -> Self {
        Self {
            number: self.number,
            thread: self.thread,
            jobs: self.jobs.clone(),
        }
    }
}

/// The other end of an [`AppThread`].
pub struct AppThreadJobs<App> {
    number: u64,
    jobs: UnboundedReceiver<Job<App>>,
}

/// A handle that leads to the thread that calls this, once the app is there and
/// [`serve`](AppThreadJobs::serve) has it.
#[must_use]
pub fn app_thread<App: 'static>() -> (AppThread<App>, AppThreadJobs<App>) {
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = unbounded_channel();
    let handle = AppThread {
        number,
        thread: thread::current().id(),
        jobs: sender,
    };
    let jobs = AppThreadJobs {
        number,
        jobs: receiver,
    };
    (handle, jobs)
}

impl<App: 'static> AppThread<App> {
    fn here(&self) -> Option<Rc<App>> {
        SERVED.with_borrow(|served| {
            let app = served.get(&self.number)?.downcast_ref::<Weak<App>>()?;
            app.upgrade()
        })
    }

    /// Waits for the answer. `None` when the app is no longer there.
    ///
    /// Before the app is served, another thread waits until it is. The app's own thread cannot, and gets `None`.
    ///
    /// Never ask while you have a database: the app's thread may be waiting for it.
    pub fn ask<Answer: Send + 'static>(
        &self,
        work: impl FnOnce(&Rc<App>) -> Answer + Send + 'static,
    ) -> Option<Answer> {
        if thread::current().id() == self.thread {
            return self.here().map(|app| work(&app));
        }
        debug_assert_none_held();
        let (tell, told) = mpsc::sync_channel(1);
        let job: Job<App> = Box::new(move |app| {
            // Whoever asked waits, unless its thread ended.
            let _ = tell.send(work(app));
        });
        self.jobs.send(job).ok()?;
        told.recv().ok()
    }

    /// Does not wait. What is told comes in the order it was told in. Before the app is served, what its own thread
    /// tells is lost.
    pub fn tell(&self, work: impl FnOnce(&Rc<App>) + Send + 'static) {
        if thread::current().id() == self.thread {
            if let Some(app) = self.here() {
                work(&app);
            }
            return;
        }
        // The app is on its way out when nobody listens any more.
        let _ = self.jobs.send(Box::new(work));
    }
}

impl<App: 'static> AppThreadJobs<App> {
    /// Leads the handles to this app from here on. The answer does the work other threads ask for, and ends with
    /// the app. It belongs to the app's thread.
    pub fn serve(mut self, app: &Rc<App>) -> impl Future<Output = ()> + 'static {
        let app = Rc::downgrade(app);
        SERVED.with_borrow_mut(|served| served.insert(self.number, Box::new(app.clone())));
        async move {
            while let Some(job) = self.jobs.recv().await {
                let Some(app) = app.upgrade() else {
                    break;
                };
                job(&app);
            }
            SERVED.with_borrow_mut(|served| served.remove(&self.number));
        }
    }
}

impl<App> fmt::Debug for AppThread<App> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppThread").finish_non_exhaustive()
    }
}

impl<App> fmt::Debug for AppThreadJobs<App> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppThreadJobs")
            .finish_non_exhaustive()
    }
}
