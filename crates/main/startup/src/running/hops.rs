//! Work that another thread has for the main one.
//!
//! The original has one thread, so a part that hears of something calls the program. Here such a part may be on any
//! thread, and the program never leaves the main one. A hop brings the work there, in the order it was asked for.

use std::rc::Weak;

use futures_util::future::LocalBoxFuture;
use kangentic_pty_lifecycle::main_thread::Tasks;
use tokio::sync::{mpsc, oneshot};

type Work<Target> = Box<dyn FnOnce(&Target) -> Option<LocalBoxFuture<'static, ()>> + Send>;

/// The way to a `Target` that lives on the main thread.
pub struct Hops<Target>(mpsc::UnboundedSender<Work<Target>>);

impl<Target> Clone for Hops<Target> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// The main thread's end of [`Hops`].
pub struct Landing<Target>(mpsc::UnboundedReceiver<Work<Target>>);

/// Work asked for before [`Landing::serve`] waits for it.
#[must_use]
pub fn hops<Target>() -> (Hops<Target>, Landing<Target>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    (Hops(sender), Landing(receiver))
}

impl<Target: 'static> Hops<Target> {
    /// Runs `work` on the main thread, and does not wait. Nothing happens once the target is gone.
    pub fn tell(&self, work: impl FnOnce(&Target) + Send + 'static) {
        // The main thread has ended with the app.
        let _ = self.0.send(Box::new(move |target| {
            work(target);
            None
        }));
    }

    /// Begins `work` on the main thread and waits until it is done, or until nobody is there to do it.
    pub fn wait_for<Begin>(
        &self,
        work: Begin,
    ) -> impl Future<Output = ()> + Send + use<Target, Begin>
    where
        Begin: FnOnce(&Target) -> LocalBoxFuture<'static, ()> + Send + 'static,
    {
        let (done, finished) = oneshot::channel::<()>();
        let sent = self.0.send(Box::new(move |target| {
            let begun = work(target);
            Some(Box::pin(async move {
                begun.await;
                drop(done);
            }))
        }));
        async move {
            if sent.is_ok() {
                let _ = finished.await;
            }
        }
    }
}

impl<Target: 'static> Landing<Target> {
    /// Does the work from now on, until the target is gone.
    pub fn serve(mut self, tasks: std::rc::Rc<dyn Tasks>, target: Weak<Target>) {
        let spawner = tasks.clone();
        tasks.spawn(Box::pin(async move {
            while let Some(work) = self.0.recv().await {
                let Some(target) = target.upgrade() else {
                    break;
                };
                if let Some(begun) = work(&target) {
                    // Slow work holds up nothing that comes after it.
                    spawner.spawn(begun);
                }
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::QueuedTasks;
    use futures_util::FutureExt as _;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn brings_work_of_other_threads_in_order_and_waits_only_where_asked() {
        let tasks = Rc::new(QueuedTasks::default());
        let notes = Rc::new(RefCell::new(Vec::new()));
        let (hops, landing) = hops::<RefCell<Vec<&'static str>>>();
        let (go_on, waits) = oneshot::channel::<()>();
        let slow = std::thread::spawn({
            let hops = hops.clone();
            move || {
                hops.tell(|notes| notes.borrow_mut().push("first"));
                let slow = hops.wait_for(|notes| {
                    notes.borrow_mut().push("begins");
                    Box::pin(async move {
                        let _ = waits.await;
                    })
                });
                hops.tell(|notes| notes.borrow_mut().push("last"));
                slow
            }
        });
        let mut slow = Box::pin(slow.join().unwrap());

        landing.serve(tasks.clone(), Rc::downgrade(&notes));
        tasks.run();
        assert_eq!(*notes.borrow(), ["first", "begins", "last"]);
        assert!(slow.as_mut().now_or_never().is_none());
        go_on.send(()).unwrap();
        tasks.run();
        assert!(slow.now_or_never().is_some());
    }

    #[test]
    fn nobody_waits_for_a_target_that_is_gone() {
        let tasks = Rc::new(QueuedTasks::default());
        let target = Rc::new(());
        let (hops, landing) = hops::<()>();
        landing.serve(tasks.clone(), Rc::downgrade(&target));
        drop(target);
        let asked = hops.wait_for(|()| Box::pin(async { panic!("it ran") }));
        tasks.run();
        assert!(asked.now_or_never().is_some());
        assert!(
            hops.wait_for(|()| Box::pin(async {}))
                .now_or_never()
                .is_some()
        );
    }
}
