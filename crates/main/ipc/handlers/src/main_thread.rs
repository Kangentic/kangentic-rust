//! Reaches what lives on the app's own thread from any other.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use kangentic_config::databases::debug_assert_none_held;
use tokio::sync::mpsc;

use crate::app::Background;

/// How long a thread waits for the app's own. It is longer than anything that keeps the app busy. An app that quits
/// may never answer, and it waits for its threads.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

thread_local! {
    /// The parts of the app on the thread they belong to, by their type.
    static HERE: RefCell<HashMap<TypeId, Weak<dyn Any>>> = RefCell::default();
}

type Job<App> = Box<dyn FnOnce(&Rc<App>) + Send>;

/// Asks an `App`, which belongs to one thread. On that thread it is asked directly.
#[derive(Debug)]
pub struct MainThread<App>(mpsc::UnboundedSender<Job<App>>);

impl<App> Clone for MainThread<App> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<App: 'static> MainThread<App> {
    /// Must be called on the thread of `app`. There is one of each type.
    pub fn of(app: &Rc<App>, background: &dyn Background) -> Self {
        Self::of_weak(Rc::downgrade(app), background)
    }

    /// The same for an `app` that is still being made. It has to be made before anybody is asked.
    pub fn of_weak(app: Weak<App>, background: &dyn Background) -> Self {
        HERE.with_borrow_mut(|here| here.insert(TypeId::of::<App>(), app.clone()));
        let (sender, mut jobs) = mpsc::unbounded_channel::<Job<App>>();
        background.spawn(Box::pin(async move {
            while let Some(job) = jobs.recv().await {
                let Some(app) = app.upgrade() else {
                    break;
                };
                job(&app);
            }
        }));
        Self(sender)
    }

    /// `None` on another thread, and when the app is gone.
    fn here() -> Option<Rc<App>> {
        let app =
            HERE.with_borrow(|here| here.get(&TypeId::of::<App>()).and_then(Weak::upgrade))?;
        app.downcast().ok()
    }

    /// Waits for the answer, which is `gone` when the app is. Never ask while you have a database: the app's thread
    /// may be waiting for it.
    pub fn ask<Answer: Send + 'static>(
        &self,
        gone: Answer,
        question: impl FnOnce(&Rc<App>) -> Answer + Send + 'static,
    ) -> Answer {
        if let Some(app) = Self::here() {
            return question(&app);
        }
        debug_assert_none_held();
        let (answer, answered) = sync_channel(1);
        let job: Job<App> = Box::new(move |app| {
            // Whoever asked can have given up.
            let _ = answer.send(question(app));
        });
        if self.0.send(job).is_err() {
            return gone;
        }
        answered.recv_timeout(ANSWER_LIMIT).unwrap_or(gone)
    }

    /// Does not wait.
    pub fn tell(&self, note: impl FnOnce(&Rc<App>) + Send + 'static) {
        match Self::here() {
            Some(app) => note(&app),
            // An app that is gone needs to hear nothing.
            None => drop(self.0.send(Box::new(note))),
        }
    }

    /// Does not wait, and on the app's own thread it is told after what others told before.
    pub fn tell_in_turn(&self, note: impl FnOnce(&Rc<App>) + Send + 'static) {
        // An app that is gone needs to hear nothing.
        drop(self.0.send(Box::new(note)));
    }
}
