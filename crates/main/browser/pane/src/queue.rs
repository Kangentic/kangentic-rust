use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use crate::WindowThread;

type Work = Box<dyn FnOnce() + Send>;

/// Gives work to the window's thread in a turn of its own, in the order it was given.
///
/// Tauri runs work at once when the caller is on the window's thread already. A pane call from inside a
/// page's callback would then run in the middle of that callback, and overtake work that already waits. So
/// a thread of its own hands everything over.
pub(crate) struct Queue(Sender<Work>);

impl Queue {
    pub(crate) fn new(window: Arc<dyn WindowThread>) -> Self {
        let (sender, work) = channel::<Work>();
        // Ends when the last pane, popup and system that hold the queue are gone.
        thread::spawn(move || work.into_iter().for_each(|work| window.run(work)));
        Self(sender)
    }
}

impl WindowThread for Queue {
    fn run(&self, work: Work) {
        let _ = self.0.send(work);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Runs work at once, as Tauri does on the window's thread.
    struct AtOnce;

    impl WindowThread for AtOnce {
        fn run(&self, work: Work) {
            work();
        }
    }

    #[test]
    fn work_given_during_work_waits_for_its_turn() {
        let queue = Arc::new(Queue::new(Arc::new(AtOnce)));
        let (sender, heard) = channel();
        let (inner_queue, inner_sender) = (Arc::clone(&queue), sender.clone());
        queue.run(Box::new(move || {
            let last = inner_sender.clone();
            inner_queue.run(Box::new(move || last.send("inner").unwrap()));
            inner_sender.send("outer ends").unwrap();
        }));
        let order: Vec<_> = (0..2)
            .map(|_| heard.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        assert_eq!(order, ["outer ends", "inner"]);
    }
}
