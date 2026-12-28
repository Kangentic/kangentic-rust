//! The reads of a conversation's history, one at a time (`history-read-queue.ts`).
//!
//! A page of a long conversation takes hundreds of milliseconds, and a person who scrolls asks for many. A read that a
//! newer one of the same view replaced is not done, and one that would come too late says so.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt as _;
use tokio::sync::{Mutex, oneshot};
use tokio::time::Instant;

/// Why a read was not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRead {
    /// Too many wait, or this one waited too long.
    Busy,
    /// The same view asked for something newer.
    Superseded,
}

impl NotRead {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Superseded => "superseded",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HistoryReadLimits {
    /// How many may wait or run.
    pub max_depth: usize,
    /// How long one may wait before it begins.
    pub max_wait: Duration,
    /// How long one may take in all.
    pub max_total: Duration,
}

impl Default for HistoryReadLimits {
    fn default() -> Self {
        Self {
            max_depth: 8,
            max_wait: Duration::from_secs(5),
            max_total: Duration::from_secs(10),
        }
    }
}

#[derive(Default)]
struct Waiting {
    count: Cell<usize>,
    last_ticket: Cell<u64>,
    latest_by_key: RefCell<HashMap<String, u64>>,
}

/// Counts a read out, and forgets its ticket, however it ends.
struct Place {
    waiting: Rc<Waiting>,
    key: Option<String>,
    ticket: u64,
}

impl Place {
    fn is_latest(&self) -> bool {
        self.key
            .as_ref()
            .is_none_or(|key| self.waiting.latest_by_key.borrow().get(key) == Some(&self.ticket))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.waiting.count.set(self.waiting.count.get() - 1);
        if let Some(key) = self.key.as_ref().filter(|_| self.is_latest()) {
            self.waiting.latest_by_key.borrow_mut().remove(key);
        }
    }
}

/// The queue. Its reads run on the thread that asks, in a `LocalSet`.
pub struct HistoryReadQueue {
    limits: HistoryReadLimits,
    waiting: Rc<Waiting>,
    /// Held by the read that runs. The next ones get it in the order they came.
    turn: Arc<Mutex<()>>,
}

impl Default for HistoryReadQueue {
    fn default() -> Self {
        Self::new(HistoryReadLimits::default())
    }
}

impl HistoryReadQueue {
    #[must_use]
    pub fn new(limits: HistoryReadLimits) -> Self {
        Self {
            limits,
            waiting: Rc::default(),
            turn: Arc::default(),
        }
    }

    /// Reads when it is this one's turn. `key` names the view that asks. A read that began goes on when its time is up,
    /// and the next one waits for it.
    ///
    /// # Errors
    /// Why it was not read.
    ///
    /// # Panics
    /// When the read does.
    pub async fn run<Answer: 'static>(
        &self,
        key: Option<&str>,
        read: impl Future<Output = Answer> + 'static,
    ) -> Result<Answer, NotRead> {
        let HistoryReadLimits {
            max_depth,
            max_wait,
            max_total,
        } = self.limits;
        let waiting = &self.waiting;
        if waiting.count.get() >= max_depth {
            return Err(NotRead::Busy);
        }
        let place = Place {
            waiting: Rc::clone(waiting),
            key: key.filter(|key| !key.is_empty()).map(str::to_owned),
            ticket: waiting.last_ticket.get() + 1,
        };
        waiting.count.set(waiting.count.get() + 1);
        waiting.last_ticket.set(place.ticket);
        if let Some(key) = &place.key {
            waiting
                .latest_by_key
                .borrow_mut()
                .insert(key.clone(), place.ticket);
        }
        let asked_at = Instant::now();
        let (answer, answered) = oneshot::channel();
        // With nobody before it, a read begins now, so no later one can replace it.
        let free = Arc::clone(&self.turn).try_lock_owned().ok();
        let turn = Arc::clone(&self.turn);
        tokio::task::spawn_local(async move {
            let began = free.is_some();
            // Let go of after the place, so the next read finds this one counted out.
            let _turn = match free {
                Some(turn) => turn,
                None => turn.lock_owned().await,
            };
            let place = place;
            let refused = if began {
                None
            } else if answer.is_closed() {
                Some(NotRead::Busy)
            } else if !place.is_latest() {
                Some(NotRead::Superseded)
            } else {
                (asked_at.elapsed() > max_wait).then_some(NotRead::Busy)
            };
            let outcome = match refused {
                Some(why) => Err(why),
                None => Ok(AssertUnwindSafe(read).catch_unwind().await),
            };
            drop(place);
            // The one who asked may have given up.
            let _ = answer.send(outcome);
        });
        match tokio::time::timeout(max_total, answered).await {
            // A panic of the read is one of whoever asked.
            Ok(Ok(outcome)) => {
                outcome.map(|read| read.unwrap_or_else(|panic| resume_unwind(panic)))
            }
            // Its time is up.
            _ => Err(NotRead::Busy),
        }
    }
}
