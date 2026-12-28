//! The work of the app's main thread, in its order.
//!
//! Chromium and the app share that thread here. A page that asks the app something holds the thread until the answer
//! is there, and the answer comes from work that waits for the same thread. So the one that waits does that work.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kangentic_browser_pane::WindowThread;

type Work = Box<dyn FnOnce() + Send>;

/// The work the desk gave the main thread and that has not run yet.
#[derive(Default)]
pub(crate) struct Turns {
    waiting: Mutex<VecDeque<Work>>,
    /// Told when there is work, and when an answer is there.
    news: Condvar,
}

impl Turns {
    fn lock(&self) -> MutexGuard<'_, VecDeque<Work>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, work: Work) {
        self.lock().push_back(work);
        self.news.notify_all();
    }

    /// Run the oldest piece of work. There is none when a page that waited has run it already.
    fn run_one(&self) {
        let work = self.lock().pop_front();
        // The lock is free again, because the work may add more.
        if let Some(work) = work {
            work();
        }
    }

    /// An answer is there for [`Self::wait_for`].
    pub(crate) fn wake(&self) {
        // Under the lock, so it cannot fall between the last look for an answer and the wait.
        let _waiting = self.lock();
        self.news.notify_all();
    }

    /// Wait on the main thread for an answer, and do the thread's work meanwhile.
    pub(crate) fn wait_for<T>(&self, answer: &Receiver<T>, limit: Duration) -> Option<T> {
        let end = Instant::now() + limit;
        loop {
            let mut waiting = self.lock();
            match answer.try_recv() {
                Ok(answer) => return Some(answer),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            let left = end.checked_duration_since(Instant::now())?;
            if let Some(work) = waiting.pop_front() {
                drop(waiting);
                work();
                continue;
            }
            drop(self.news.wait_timeout(waiting, left));
        }
    }
}

/// The app's window thread with [`Turns`] before it.
pub(crate) struct InTurns {
    pub(crate) turns: Arc<Turns>,
    pub(crate) thread: Arc<dyn WindowThread>,
}

impl WindowThread for InTurns {
    fn run(&self, work: Work) {
        self.turns.push(work);
        let turns = Arc::clone(&self.turns);
        // One for each piece, so none is left over. One that finds nothing does nothing.
        self.thread.run(Box::new(move || turns.run_one()));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};
    use std::thread;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    /// The app's main thread. It takes work only where the test lets it.
    struct Main(Mutex<Sender<Work>>);

    impl WindowThread for Main {
        fn run(&self, work: Work) {
            self.0.lock().unwrap().send(work).unwrap();
        }
    }

    fn rig() -> (Arc<Turns>, InTurns, Receiver<Work>) {
        let (sender, main) = channel();
        let turns = Arc::<Turns>::default();
        let thread = InTurns {
            turns: Arc::clone(&turns),
            thread: Arc::new(Main(Mutex::new(sender))),
        };
        (turns, thread, main)
    }

    fn noting(notes: &Arc<Mutex<Vec<u32>>>, number: u32) -> Work {
        let notes = Arc::clone(notes);
        Box::new(move || notes.lock().unwrap().push(number))
    }

    #[test]
    fn work_runs_in_the_order_it_came() {
        let (_, thread, main) = rig();
        let notes = Arc::default();
        (1..=3).for_each(|number| thread.run(noting(&notes, number)));
        main.try_iter().for_each(|work| work());
        assert_eq!(*notes.lock().unwrap(), [1, 2, 3]);
    }

    #[test]
    fn a_page_that_waits_does_the_work_its_answer_comes_from() {
        let (turns, thread, main) = rig();
        let notes = Arc::default();
        let (answers, answer) = channel();
        thread.run(noting(&notes, 1));
        let after = Arc::clone(&turns);
        // As the desk does: the app's answer is work of the main thread, and comes back from another one.
        thread.run(Box::new(move || {
            thread::spawn(move || {
                answers.send("yes").unwrap();
                after.wake();
            });
        }));
        assert_eq!(turns.wait_for(&answer, LIMIT), Some("yes"));
        thread.run(noting(&notes, 2));
        // What the app's thread was asked for meanwhile finds its work done, and the new one still runs once.
        main.try_iter().for_each(|work| work());
        assert_eq!(*notes.lock().unwrap(), [1, 2]);
    }

    #[test]
    fn work_that_comes_while_a_page_waits_runs_too() {
        let (turns, thread, _main) = rig();
        let (answers, answer) = channel();
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            thread.run(Box::new(move || answers.send(7).unwrap()));
        });
        assert_eq!(turns.wait_for(&answer, LIMIT), Some(7));
        other.join().unwrap();
    }

    #[test]
    fn a_question_can_come_while_another_one_waits() {
        let (turns, thread, _main) = rig();
        let (outer_answers, outer) = channel();
        let (inner_answers, inner) = channel();
        let within = Arc::clone(&turns);
        thread.run(Box::new(move || {
            outer_answers.send(within.wait_for(&inner, LIMIT)).unwrap();
        }));
        thread.run(Box::new(move || inner_answers.send(3).unwrap()));
        assert_eq!(turns.wait_for(&outer, LIMIT), Some(Some(3)));
    }

    #[test]
    fn nobody_waits_longer_than_the_limit_or_for_one_who_is_gone() {
        let (turns, ..) = rig();
        let (answers, answer) = channel::<()>();
        let started = Instant::now();
        assert_eq!(turns.wait_for(&answer, Duration::from_millis(40)), None);
        assert!(started.elapsed() >= Duration::from_millis(40));
        drop(answers);
        assert_eq!(turns.wait_for(&answer, LIMIT), None);
        assert!(started.elapsed() < LIMIT);
    }
}
