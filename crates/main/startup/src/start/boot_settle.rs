//! When the start of the app has calmed down, so that work which can wait does not slow it (`boot-settle.ts`).

use std::cell::RefCell;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_agent_core::agent_list;
use tokio::sync::{oneshot, watch};

/// The least time after the window loaded.
pub const BOOT_SETTLE_FLOOR: Duration = Duration::from_millis(15_000);
/// The quiet time after the last agent started.
pub const BOOT_SETTLE_QUIET: Duration = Duration::from_millis(10_000);
/// The start counts as calm after this, whatever still goes on.
pub const BOOT_SETTLE_CAP: Duration = Duration::from_millis(90_000);

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

struct Boot {
    started_at: f64,
    window_loaded_at: Option<f64>,
    last_agent_start_at: Option<f64>,
    pending_work: usize,
    /// Whether some tracked work is over.
    has_done_work: bool,
    quiet_timer: Option<TimerId>,
    cap_timer: Option<TimerId>,
    settled: bool,
    disposed: bool,
    waiters: Vec<oneshot::Sender<()>>,
    /// Who waits for the first tracked work to end.
    work_waiters: Vec<oneshot::Sender<()>>,
}

/// The one start of this app. It has settled from the first moment where nobody called [`begin`](Self::begin).
pub struct BootSettle {
    timers: Rc<Timers>,
    boot: RefCell<Option<Boot>>,
    /// The answer of [`is_settled`](Self::is_settled), for other threads.
    settled: watch::Sender<bool>,
}

/// The start of the app, asked from any thread.
#[derive(Debug, Clone)]
pub struct SettledAnywhere(watch::Receiver<bool>);

impl SettledAnywhere {
    #[must_use]
    pub fn is_settled(&self) -> bool {
        *self.0.borrow()
    }

    /// Never ends when the app quits first.
    pub async fn wait(mut self) {
        if self.0.wait_for(|&settled| settled).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// For the list of agents, which asks from any thread.
impl agent_list::BootSettle for SettledAnywhere {
    fn is_settled(&self) -> bool {
        self.is_settled()
    }

    fn when_settled(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(self.clone().wait())
    }
}

/// Work the start waits for. It counts until this is dropped, however it ends.
pub struct BootWork(Option<Rc<BootSettle>>);

impl Drop for BootWork {
    fn drop(&mut self) {
        if let Some(settle) = self.0.take() {
            let waiters = settle.boot.borrow_mut().as_mut().map(|boot| {
                boot.pending_work -= 1;
                boot.has_done_work = true;
                std::mem::take(&mut boot.work_waiters)
            });
            for waiter in waiters.into_iter().flatten() {
                // One that no longer waits needs no answer.
                let _ = waiter.send(());
            }
            settle.evaluate();
        }
    }
}

impl BootSettle {
    #[must_use]
    pub fn new(timers: Rc<Timers>) -> Rc<Self> {
        Rc::new(Self {
            timers,
            boot: RefCell::new(None),
            settled: watch::Sender::new(true),
        })
    }

    /// `beginBoot()`. A second call changes nothing.
    pub fn begin(self: &Rc<Self>) {
        if self.boot.borrow().is_some() {
            return;
        }
        let settle = Rc::downgrade(self);
        let cap_timer = self.timers.after(BOOT_SETTLE_CAP, move || {
            if let Some(settle) = settle.upgrade() {
                settle.settle("cap");
            }
        });
        *self.boot.borrow_mut() = Some(Boot {
            started_at: self.timers.now_ms(),
            window_loaded_at: None,
            last_agent_start_at: None,
            pending_work: 0,
            has_done_work: false,
            quiet_timer: None,
            cap_timer: Some(cap_timer),
            settled: false,
            disposed: false,
            waiters: Vec::new(),
            work_waiters: Vec::new(),
        });
        self.settled.send_replace(false);
    }

    fn settle(&self, reason: &str) {
        let waiters = {
            let mut boot = self.boot.borrow_mut();
            let Some(boot) = boot.as_mut().filter(|boot| !boot.settled) else {
                return;
            };
            boot.settled = true;
            for timer in [boot.quiet_timer.take(), boot.cap_timer.take()]
                .into_iter()
                .flatten()
            {
                self.timers.clear(timer);
            }
            let took = self.timers.now_ms() - boot.started_at;
            tracing::info!("[BOOT] settled after {took} ms ({reason})");
            std::mem::take(&mut boot.waiters)
        };
        self.settled.send_replace(true);
        for waiter in waiters {
            // One that no longer waits needs no answer.
            let _ = waiter.send(());
        }
    }

    fn evaluate(self: &Rc<Self>) {
        let remaining = {
            let mut boot = self.boot.borrow_mut();
            let Some(boot) = boot.as_mut().filter(|boot| !boot.settled && !boot.disposed) else {
                return;
            };
            if let Some(timer) = boot.quiet_timer.take() {
                self.timers.clear(timer);
            }
            let Some(window_loaded_at) = boot.window_loaded_at.filter(|_| boot.pending_work == 0)
            else {
                return;
            };
            let floor_at = window_loaded_at + milliseconds(BOOT_SETTLE_FLOOR);
            let quiet_at = boot.last_agent_start_at.map_or(0.0, |started_at| {
                started_at + milliseconds(BOOT_SETTLE_QUIET)
            });
            floor_at.max(quiet_at) - self.timers.now_ms()
        };
        if remaining <= 0.0 {
            self.settle("quiet");
            return;
        }
        let settle = Rc::downgrade(self);
        let timer = self
            .timers
            .after(Duration::from_secs_f64(remaining / 1000.0), move || {
                if let Some(settle) = settle.upgrade() {
                    settle.evaluate();
                }
            });
        if let Some(boot) = self.boot.borrow_mut().as_mut() {
            boot.quiet_timer = Some(timer);
        }
    }

    /// Changes a start that has not settled, and answers whether there is one.
    fn change(&self, change: impl FnOnce(&mut Boot, f64)) -> bool {
        let mut boot = self.boot.borrow_mut();
        let Some(boot) = boot.as_mut().filter(|boot| !boot.settled) else {
            return false;
        };
        change(boot, self.timers.now_ms());
        true
    }

    /// `noteWindowLoaded()`. Only the first window counts.
    pub fn note_window_loaded(self: &Rc<Self>) {
        let is_first = {
            let boot = self.boot.borrow();
            boot.as_ref()
                .is_some_and(|boot| boot.window_loaded_at.is_none())
        };
        if is_first && self.change(|boot, now| boot.window_loaded_at = Some(now)) {
            self.evaluate();
        }
    }

    /// `trackBootWork(work)`: hold the answer until the work is over.
    #[must_use = "the work is over when this is dropped"]
    pub fn track_work(self: &Rc<Self>) -> BootWork {
        let is_tracked = self.change(|boot, _| boot.pending_work += 1);
        BootWork(is_tracked.then(|| self.clone()))
    }

    /// Ends as soon as any work that [`track_work`](Self::track_work) counted is over. That is mostly the opening of the
    /// first project, and it can be that of a folder which a person adds meanwhile. It never ends when none is counted, or
    /// once the app quits.
    pub fn first_work_done(&self) -> impl Future<Output = ()> + 'static + use<> {
        let mut boot = self.boot.borrow_mut();
        let (done, wait) = oneshot::channel();
        if let Some(boot) = boot.as_mut().filter(|boot| !boot.disposed) {
            if boot.has_done_work {
                let _ = done.send(());
            } else {
                boot.work_waiters.push(done);
            }
        }
        async move {
            if wait.await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    /// `noteAgentStarting()`
    pub fn note_agent_starting(self: &Rc<Self>) {
        if self.change(|boot, now| boot.last_agent_start_at = Some(now)) {
            self.evaluate();
        }
    }

    /// `isBootSettled()`
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.boot.borrow().as_ref().is_none_or(|boot| boot.settled)
    }

    /// `whenBootSettled()`. It never answers once the app quits, so nothing that waited starts then.
    pub fn when_settled(&self) -> LocalBoxFuture<'static, ()> {
        let mut boot = self.boot.borrow_mut();
        let Some(boot) = boot.as_mut().filter(|boot| !boot.settled) else {
            return Box::pin(std::future::ready(()));
        };
        let (settled, wait) = oneshot::channel();
        if !boot.disposed {
            boot.waiters.push(settled);
        }
        Box::pin(async move {
            if wait.await.is_err() {
                std::future::pending::<()>().await;
            }
        })
    }

    /// The same start, for other threads.
    #[must_use]
    pub fn anywhere(&self) -> SettledAnywhere {
        SettledAnywhere(self.settled.subscribe())
    }

    /// `disposeBootSettle()`: the app quits.
    pub fn dispose(&self) {
        if let Some(boot) = self.boot.borrow_mut().as_mut() {
            boot.disposed = true;
            for timer in [boot.quiet_timer.take(), boot.cap_timer.take()]
                .into_iter()
                .flatten()
            {
                self.timers.clear(timer);
            }
            boot.waiters.clear();
            boot.work_waiters.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt as _;
    use kangentic_activity_tracking::Clock;
    use kangentic_port_fixtures::load;
    use serde_json::json;
    use std::cell::Cell;

    struct TestClock(Cell<u64>);

    impl Clock for TestClock {
        fn now_ms(&self) -> f64 {
            Duration::from_millis(self.0.get()).as_secs_f64() * 1000.0
        }

        fn elapsed(&self) -> Duration {
            Duration::from_millis(self.0.get())
        }
    }

    #[test]
    fn settles_when_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "boot-settle") {
            let clock = Rc::new(TestClock(Cell::new(0)));
            let timers = Rc::new(Timers::new(clock.clone()));
            let settle = BootSettle::new(timers.clone());
            let mut work = Vec::new();
            let mut waits = Vec::new();
            let mut elsewhere = Vec::new();
            let mut seen = Vec::new();
            for (action, time) in case.argument::<Vec<(String, u64)>>(0) {
                match action.as_str() {
                    "begin" => settle.begin(),
                    "load" => settle.note_window_loaded(),
                    "agent" => settle.note_agent_starting(),
                    "work" => work.push(settle.track_work()),
                    "done" => drop(work.remove(0)),
                    "wait" => {
                        waits.push((settle.when_settled(), false));
                        let anywhere = settle.anywhere();
                        elsewhere.push((agent_list::BootSettle::when_settled(&anywhere), false));
                    }
                    "dispose" => settle.dispose(),
                    "pass" => {
                        let end = clock.0.get() + time;
                        while let Some(next) = timers.next_deadline() {
                            let next = u64::try_from(next.as_millis()).unwrap();
                            if next > end {
                                break;
                            }
                            clock.0.set(next.max(clock.0.get()));
                            timers.run_due();
                        }
                        clock.0.set(end);
                    }
                    other => panic!("the recording has a step {other}"),
                }
                for (wait, answered) in &mut waits {
                    *answered = *answered || wait.now_or_never().is_some();
                }
                for (wait, answered) in &mut elsewhere {
                    *answered = *answered || wait.now_or_never().is_some();
                }
                let answered: Vec<bool> = waits.iter().map(|(_, answered)| *answered).collect();
                let there: Vec<bool> = elsewhere.iter().map(|(_, answered)| *answered).collect();
                assert_eq!(there, answered);
                assert_eq!(settle.anywhere().is_settled(), settle.is_settled());
                seen.push(json!([settle.is_settled(), answered]));
            }
            case.assert_returns(&seen);
        }
    }

    /// A quit drops what would settle, and nothing that waits for it goes on.
    #[test]
    fn a_wait_never_ends_when_the_boot_is_gone() {
        let settle = BootSettle::new(Rc::new(Timers::new(Rc::new(TestClock(Cell::new(0))))));
        settle.begin();
        let mut first_work = Box::pin(settle.first_work_done());
        let anywhere = settle.anywhere();
        let mut settled = agent_list::BootSettle::when_settled(&anywhere);
        drop(settle);
        assert!((&mut first_work).now_or_never().is_none());
        assert!((&mut settled).now_or_never().is_none());
    }
}
