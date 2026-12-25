//! Asks something of a value that lives on one thread, from any thread.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::thread::{self, ThreadId};

use futures_util::FutureExt;
use kangentic_workflow_core::agent_app::Background;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

type Question<T> = Box<dyn FnOnce(&T) + Send>;

thread_local! {
    /// The values whose home is this thread.
    static VALUES: RefCell<HashMap<u64, Weak<dyn Any>>> = RefCell::default();
    static VALUES_SO_FAR: Cell<u64> = const { Cell::new(0) };
}

/// A handle to a value on its own thread. Any thread may hold it.
///
/// The value's own thread is answered at once. Another thread waits for the answer, so the value's thread must
/// never wait for a thread that asks.
pub struct Home<T> {
    thread: ThreadId,
    number: u64,
    questions: UnboundedSender<Question<T>>,
}

impl<T: 'static> Home<T> {
    /// Call it on the thread the value lives on, which is also the one `background` runs its work on. The
    /// handle does not keep the value alive.
    #[must_use]
    pub fn new(value: &Rc<T>, background: &dyn Background) -> Self {
        let number = VALUES_SO_FAR.get() + 1;
        VALUES_SO_FAR.set(number);
        let value = Rc::downgrade(value);
        VALUES.with_borrow_mut(|values| values.insert(number, value.clone()));
        let (questions, mut asked) = unbounded_channel::<Question<T>>();
        background.spawn(
            async move {
                while let Some(question) = asked.recv().await {
                    // Dropping the question tells the thread that waits that there is no answer.
                    if let Some(value) = value.upgrade() {
                        question(&value);
                    }
                }
                VALUES.with_borrow_mut(|values| values.remove(&number));
            }
            .boxed_local(),
        );
        Self {
            thread: thread::current().id(),
            number,
            questions,
        }
    }

    /// The value's answer. `None` once the value or its thread is gone.
    pub fn ask<Answer: Send + 'static>(
        &self,
        question: impl FnOnce(&T) -> Answer + Send + 'static,
    ) -> Option<Answer> {
        if thread::current().id() == self.thread {
            let value = VALUES
                .try_with(|values| values.borrow().get(&self.number).and_then(Weak::upgrade))
                .ok()??;
            return Some(question(&*value.downcast::<T>().ok()?));
        }
        let (answer, answered) = mpsc::sync_channel(1);
        let question: Question<T> = Box::new(move |value| {
            // The thread that asked waits below, so there is somebody to answer.
            let _ = answer.send(question(value));
        });
        self.questions.send(question).ok()?;
        answered.recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures_util::future::LocalBoxFuture;
    use tokio::task::{LocalSet, spawn_blocking, spawn_local};

    use super::*;

    struct Local;

    impl Background for Local {
        fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
            spawn_local(work);
        }
    }

    #[tokio::test]
    async fn answers_its_own_thread_at_once_and_another_when_it_comes_round() {
        LocalSet::new()
            .run_until(async {
                let value = Rc::new(Cell::new(1));
                let home = Arc::new(Home::new(&value, &Local));
                assert_eq!(home.ask(|value| value.replace(2)), Some(1));

                let elsewhere = Arc::clone(&home);
                let answer = spawn_blocking(move || elsewhere.ask(|value| value.replace(3)));
                assert_eq!(answer.await.unwrap(), Some(2));
                assert_eq!(value.get(), 3);
            })
            .await;
    }

    #[tokio::test]
    async fn a_value_that_is_gone_answers_nobody() {
        LocalSet::new()
            .run_until(async {
                let value = Rc::new(5);
                let home = Arc::new(Home::new(&value, &Local));
                drop(value);
                assert_eq!(home.ask(|value| *value), None);

                let elsewhere = Arc::clone(&home);
                let answer = spawn_blocking(move || elsewhere.ask(|value| *value));
                assert_eq!(answer.await.unwrap(), None);
            })
            .await;
    }

    #[tokio::test]
    async fn a_question_may_ask_again() {
        LocalSet::new()
            .run_until(async {
                let value = Rc::new(5);
                let home = Arc::new(Home::new(&value, &Local));
                let inner = Arc::clone(&home);
                let answer = home.ask(move |value| inner.ask(|value| *value).map(|again| again + value));
                assert_eq!(answer, Some(Some(10)));
            })
            .await;
    }
}
