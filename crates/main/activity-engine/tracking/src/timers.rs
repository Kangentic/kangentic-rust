//! JavaScript's timers, for code that lives on one thread.
//!
//! The parts of this crate that wait call back into their owner while they run, and expect no other call to
//! come between, as in the original. So they are not `Send`, and one thread owns them all with one
//! [`Timers`]. That thread's loop sleeps until [`Timers::next_deadline`] or its next message, whichever is
//! first, and then calls [`Timers::run_due`]. Any call can set a timer, so it asks for the deadline again
//! before each sleep.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use jiff::Timestamp;

/// The computer's two clocks.
pub trait Clock {
    /// `Date.now()`: milliseconds since 1970. It jumps when somebody sets the computer's time.
    fn now_ms(&self) -> f64;

    /// The time since some fixed start. It never goes back, and the timers run by it.
    fn elapsed(&self) -> Duration;
}

/// The real clocks.
#[derive(Debug)]
pub struct SystemClock {
    start: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    #[expect(clippy::cast_precision_loss, reason = "a moment is within 2^53")]
    fn now_ms(&self) -> f64 {
        Timestamp::now().as_millisecond() as f64
    }

    fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }
}

/// Names one timer. It is never used again for another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(u64);

enum Task {
    Once(Box<dyn FnOnce(TimerId)>),
    Every(Duration, Rc<dyn Fn()>),
}

/// When a timer runs, and how many were set before it. Timers for one moment run in the order they were set.
type Turn = (Duration, u64);

#[derive(Default)]
struct Queue {
    set_so_far: u64,
    waiting: BTreeMap<Turn, (TimerId, Task)>,
    turns: HashMap<TimerId, Turn>,
    /// The interval whose callback runs now, unless that callback cleared it.
    running: Option<TimerId>,
}

impl Queue {
    fn next_number(&mut self) -> u64 {
        self.set_so_far += 1;
        self.set_so_far
    }

    fn insert(&mut self, id: TimerId, deadline: Duration, task: Task) {
        let turn = (deadline, self.next_number());
        self.waiting.insert(turn, (id, task));
        self.turns.insert(id, turn);
    }

    fn take_due(&mut self, now: Duration) -> Option<(TimerId, Task)> {
        let entry = self.waiting.first_entry()?;
        if entry.key().0 > now {
            return None;
        }
        let (id, task) = entry.remove();
        self.turns.remove(&id);
        Some((id, task))
    }
}

/// All the timers of one thread.
pub struct Timers {
    clock: Rc<dyn Clock>,
    queue: RefCell<Queue>,
}

impl Timers {
    #[must_use]
    pub fn new(clock: Rc<dyn Clock>) -> Self {
        Self {
            clock,
            queue: RefCell::default(),
        }
    }

    /// `Date.now()`.
    #[must_use]
    pub fn now_ms(&self) -> f64 {
        self.clock.now_ms()
    }

    /// `setTimeout`.
    pub fn after(&self, delay: Duration, callback: impl FnOnce() + 'static) -> TimerId {
        self.after_with_id(delay, |_| callback())
    }

    /// `setTimeout`, for a callback that has to know which timer it is.
    pub fn after_with_id(
        &self,
        delay: Duration,
        callback: impl FnOnce(TimerId) + 'static,
    ) -> TimerId {
        self.set(delay, Task::Once(Box::new(callback)))
    }

    /// `setInterval`.
    pub fn every(&self, period: Duration, callback: impl Fn() + 'static) -> TimerId {
        self.set(period, Task::Every(period, Rc::new(callback)))
    }

    fn set(&self, delay: Duration, task: Task) -> TimerId {
        let deadline = self.deadline(delay);
        let mut queue = self.queue.borrow_mut();
        let id = TimerId(queue.next_number());
        queue.insert(id, deadline, task);
        id
    }

    /// JavaScript waits for a millisecond at least.
    fn deadline(&self, delay: Duration) -> Duration {
        self.clock.elapsed() + delay.max(Duration::from_millis(1))
    }

    /// `clearTimeout` and `clearInterval`. A cleared timer never runs, not even when it was due.
    pub fn clear(&self, id: TimerId) {
        let mut queue = self.queue.borrow_mut();
        if queue.running == Some(id) {
            queue.running = None;
        }
        // What the callback held is dropped only after the queue is free again.
        let cleared = queue
            .turns
            .remove(&id)
            .and_then(|turn| queue.waiting.remove(&turn));
        drop(queue);
        drop(cleared);
    }

    /// When the next timer runs, on [`Clock::elapsed`]'s time.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Duration> {
        let queue = self.queue.borrow();
        queue
            .waiting
            .first_key_value()
            .map(|((deadline, _), _)| *deadline)
    }

    /// Runs every timer whose time has come. A callback may set and clear timers.
    pub fn run_due(&self) {
        let now = self.clock.elapsed();
        loop {
            let due = self.queue.borrow_mut().take_due(now);
            match due {
                None => return,
                Some((id, Task::Once(callback))) => callback(id),
                Some((id, Task::Every(period, callback))) => {
                    self.queue.borrow_mut().running = Some(id);
                    // Counted from here, so a slow callback does not move the next one, as in Node.
                    let deadline = self.deadline(period);
                    callback();
                    let mut queue = self.queue.borrow_mut();
                    if queue.running.take() == Some(id) {
                        queue.insert(id, deadline, Task::Every(period, callback));
                    }
                }
            }
        }
    }
}

/// Clocks a test moves by hand.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct ManualClock {
    elapsed: std::cell::Cell<Duration>,
    /// How far the time of day is ahead of the timers, once somebody set it.
    ahead_ms: std::cell::Cell<f64>,
}

#[cfg(test)]
impl Clock for ManualClock {
    fn now_ms(&self) -> f64 {
        let elapsed = f64::from(u32::try_from(self.elapsed.get().as_millis()).unwrap());
        elapsed + self.ahead_ms.get()
    }

    fn elapsed(&self) -> Duration {
        self.elapsed.get()
    }
}

#[cfg(test)]
impl ManualClock {
    /// Sets the time of day forward or back. No timer runs sooner or later for it.
    pub(crate) fn jump(&self, milliseconds: f64) {
        self.ahead_ms.set(self.ahead_ms.get() + milliseconds);
    }

    /// The timers and the clock they run by.
    pub(crate) fn with_timers() -> (Rc<Self>, Rc<Timers>) {
        let clock = Rc::new(Self::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        (clock, timers)
    }

    /// Lets the time pass, and stops at each timer on the way.
    pub(crate) fn advance(&self, timers: &Timers, milliseconds: u64) {
        let end = self.elapsed.get() + Duration::from_millis(milliseconds);
        while let Some(deadline) = timers.next_deadline().filter(|deadline| *deadline <= end) {
            self.elapsed.set(deadline.max(self.elapsed.get()));
            timers.run_due();
        }
        self.elapsed.set(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    /// A list the callbacks write to.
    #[derive(Clone, Default)]
    struct Log(Rc<RefCell<Vec<&'static str>>>);

    impl Log {
        fn writes(&self, line: &'static str) -> impl Fn() + 'static {
            let log = self.0.clone();
            move || log.borrow_mut().push(line)
        }

        fn take(&self) -> Vec<&'static str> {
            self.0.take()
        }
    }

    #[test]
    fn timers_run_by_deadline_and_then_in_the_order_they_were_set() {
        let (clock, timers) = ManualClock::with_timers();
        let log = Log::default();
        timers.after(ms(20), log.writes("late"));
        timers.after(ms(10), log.writes("first"));
        timers.after(ms(10), log.writes("second"));
        clock.advance(&timers, 9);
        assert!(log.take().is_empty());
        assert_eq!(timers.next_deadline(), Some(ms(10)));
        clock.advance(&timers, 100);
        assert_eq!(log.take(), ["first", "second", "late"]);
        assert_eq!(timers.next_deadline(), None);
    }

    #[test]
    fn a_timer_cleared_by_another_one_of_the_same_moment_does_not_run() {
        let (clock, timers) = ManualClock::with_timers();
        let log = Log::default();
        let second: Rc<RefCell<Option<TimerId>>> = Rc::default();
        let (weak, to_clear) = (Rc::downgrade(&timers), second.clone());
        timers.after(ms(10), move || {
            weak.upgrade().unwrap().clear(to_clear.take().unwrap());
        });
        *second.borrow_mut() = Some(timers.after(ms(10), log.writes("cleared")));
        clock.advance(&timers, 50);
        assert!(log.take().is_empty());
    }

    #[test]
    fn a_timer_set_while_the_due_ones_run_waits_for_its_own_time() {
        let (clock, timers) = ManualClock::with_timers();
        let log = Log::default();
        let (weak, writes) = (Rc::downgrade(&timers), log.writes("inner"));
        timers.after(ms(10), move || {
            weak.upgrade().unwrap().after(Duration::ZERO, writes);
        });
        clock.advance(&timers, 10);
        assert!(log.take().is_empty());
        clock.advance(&timers, 1);
        assert_eq!(log.take(), ["inner"]);
    }

    #[test]
    fn an_interval_repeats_until_it_is_cleared_even_by_itself() {
        let (clock, timers) = ManualClock::with_timers();
        let log = Log::default();
        let outside = timers.every(ms(10), log.writes("tick"));
        clock.advance(&timers, 35);
        assert_eq!(log.take(), ["tick"; 3]);
        timers.clear(outside);

        let own: Rc<RefCell<Option<TimerId>>> = Rc::default();
        let (weak, to_clear, writes) = (Rc::downgrade(&timers), own.clone(), log.writes("once"));
        let id = timers.every(ms(10), move || {
            writes();
            weak.upgrade().unwrap().clear(to_clear.take().unwrap());
        });
        *own.borrow_mut() = Some(id);
        clock.advance(&timers, 100);
        assert_eq!(log.take(), ["once"]);
        assert_eq!(timers.next_deadline(), None);
    }

    /// Node runs a 200 ms interval with a callback of 60 ms at 205, 408, 623, 839 and 1040.
    #[test]
    fn a_slow_callback_does_not_move_the_next_one() {
        let (clock, timers) = ManualClock::with_timers();
        let ran: Rc<RefCell<Vec<Duration>>> = Rc::default();
        let (time, log) = (clock.clone(), ran.clone());
        timers.every(ms(10), move || {
            log.borrow_mut().push(time.elapsed());
            time.elapsed.set(time.elapsed() + ms(4));
        });
        clock.advance(&timers, 35);
        assert_eq!(*ran.borrow(), [ms(10), ms(20), ms(30)]);
    }

    #[test]
    fn the_real_clocks_move_forward() {
        let clock = SystemClock::default();
        let before = clock.elapsed();
        assert!(clock.elapsed() >= before);
        assert!(clock.now_ms() > 1.7e12);
    }
}
