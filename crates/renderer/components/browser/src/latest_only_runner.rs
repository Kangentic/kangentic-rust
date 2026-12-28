//! Runs work for the newest value only.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_ui_stores_board::start;

type Run<Value> = Box<dyn Fn(Value) -> LocalBoxFuture<'static, ()>>;
type Spawn = Box<dyn Fn(LocalBoxFuture<'static, ()>)>;

struct Runner<Value> {
    run: Run<Value>,
    spawn: Spawn,
    busy: Cell<bool>,
    waiting: RefCell<Option<Value>>,
}

/// While one run is under way a new value waits, and a newer one takes its place.
///
/// Mark mode's outline uses it. A fast pointer asks the page one question at a time, and the outline ends where
/// the pointer stopped.
pub struct LatestOnlyRunner<Value>(Rc<Runner<Value>>);

impl<Value> Clone for LatestOnlyRunner<Value> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Value: 'static> LatestOnlyRunner<Value> {
    /// `run` deals with its own failures. `spawn` runs what is left of it after its first wait.
    #[must_use]
    pub fn new(
        run: impl Fn(Value) -> LocalBoxFuture<'static, ()> + 'static,
        spawn: impl Fn(LocalBoxFuture<'static, ()>) + 'static,
    ) -> Self {
        Self(Rc::new(Runner {
            run: Box::new(run),
            spawn: Box::new(spawn),
            busy: Cell::new(false),
            waiting: RefCell::new(None),
        }))
    }

    /// Runs for this value now, or as soon as the run under way ends.
    pub fn ask(&self, value: Value) {
        self.0.waiting.replace(Some(value));
        self.pump();
    }

    fn pump(&self) {
        if self.0.busy.get() {
            return;
        }
        let Some(value) = self.0.waiting.take() else {
            return;
        };
        self.0.busy.set(true);
        let work = (self.0.run)(value);
        let runner = self.clone();
        // Nobody waits for it: the end of one run starts the next.
        drop(start(&self.0.spawn, async move {
            work.await;
            runner.0.busy.set(false);
            runner.pump();
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_channel::oneshot;
    use futures_util::FutureExt;

    #[derive(Default)]
    struct World {
        seen: RefCell<Vec<&'static str>>,
        ends: RefCell<Vec<oneshot::Sender<()>>>,
        spawned: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    }

    impl World {
        fn runner(self: &Rc<Self>) -> LatestOnlyRunner<&'static str> {
            let (runs, spawns) = (Rc::clone(self), Rc::clone(self));
            LatestOnlyRunner::new(
                move |value| {
                    let (end, ended) = oneshot::channel();
                    runs.seen.borrow_mut().push(value);
                    runs.ends.borrow_mut().push(end);
                    // A dropped sender is a run that failed. It ends all the same.
                    ended.map(drop).boxed_local()
                },
                move |work| spawns.spawned.borrow_mut().push(work),
            )
        }

        fn end(&self, run: usize, fails: bool) {
            let end = self.ends.borrow_mut().remove(run);
            if fails {
                drop(end);
            } else {
                end.send(()).unwrap();
            }
            let work = self.spawned.take();
            let left = work
                .into_iter()
                .filter_map(|mut work| work.as_mut().now_or_never().is_none().then_some(work))
                .collect::<Vec<_>>();
            self.spawned.borrow_mut().extend(left);
        }
    }

    #[test]
    fn runs_the_first_ask_at_once_and_only_the_newest_after() {
        let world = Rc::new(World::default());
        let runner = world.runner();
        for value in ["a", "b", "c", "d"] {
            runner.ask(value);
        }
        assert_eq!(*world.seen.borrow(), ["a"]);
        world.end(0, false);
        assert_eq!(*world.seen.borrow(), ["a", "d"]);
        world.end(0, false);
        assert_eq!(*world.seen.borrow(), ["a", "d"]);
    }

    #[test]
    fn runs_a_later_ask_once_idle_and_goes_on_after_a_failure() {
        let world = Rc::new(World::default());
        let runner = world.runner();
        runner.ask("a");
        runner.ask("b");
        world.end(0, true);
        assert_eq!(*world.seen.borrow(), ["a", "b"]);
        world.end(0, false);
        runner.ask("c");
        assert_eq!(*world.seen.borrow(), ["a", "b", "c"]);
    }
}
