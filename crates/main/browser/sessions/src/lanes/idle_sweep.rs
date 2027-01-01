//! Closes the pages nobody has looked at or used for half an hour.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_types::BrowserPaneVisibility;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use crate::drive::agent_input::AgentInputSignal;
use crate::drive::drive_queue::GuestDriveQueues;
use crate::host::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
use crate::registry::guests::Guests;
use crate::registry::{BrowserPaneEntry, PaneRegistry};
use crate::sync::{caught, lock};

pub const IDLE_BROWSER_LIMIT: Duration = Duration::from_secs(30 * 60);

const SWEEP_INTERVAL: Duration = Duration::from_secs(60);

/// Closes one page. False when it did not.
pub type IdleClose = Arc<dyn Fn(&BrowserPaneEntry) -> bool + Send + Sync>;

pub struct IdleSweepParts {
    pub guests: Arc<Guests>,
    pub registry: Arc<PaneRegistry>,
    pub queues: Arc<GuestDriveQueues>,
    pub input: Arc<AgentInputSignal>,
    pub reports: Arc<dyn Reports>,
    pub close: IdleClose,
    pub runtime: Handle,
}

pub struct IdleBrowserSweep {
    parts: IdleSweepParts,
    timer: Mutex<Option<AbortHandle>>,
}

impl IdleBrowserSweep {
    #[must_use]
    pub fn new(parts: IdleSweepParts) -> Self {
        Self {
            parts,
            timer: Mutex::default(),
        }
    }

    fn report(&self, tags: Vec<(&'static str, String)>) {
        self.parts.reports.failure(HandledFailure {
            source: FailureSource::IdleSweep,
            name: "Panic".to_owned(),
            tags,
            detail_tags: Vec::new(),
            level: FailureLevel::Warning,
        });
    }

    fn is_idle(&self, entry: &BrowserPaneEntry, now: i64) -> bool {
        let unused = u128::try_from(now - entry.last_used_at).unwrap_or(0);
        entry.visibility != BrowserPaneVisibility::Showing
            && unused >= IDLE_BROWSER_LIMIT.as_millis()
            && self.parts.queues.depth(entry.guest) == 0
            && !self.parts.input.is_driving(entry.guest)
    }

    /// One pass over the open pages. Answers how many it closed.
    pub fn sweep(&self) -> usize {
        let now = self.parts.guests.now();
        let mut closed = 0;
        for surface in self.parts.registry.list() {
            if !self.is_idle(&surface.entry, now) {
                continue;
            }
            match caught(|| (self.parts.close)(&surface.entry)) {
                Some(true) => closed += 1,
                Some(false) => {}
                // Nobody saw it fail, and the next pass tries again.
                None => self.report(vec![
                    ("stage", "close".to_owned()),
                    ("surface", surface.kind.as_str().to_owned()),
                ]),
            }
        }
        closed
    }

    /// Starts one pass a minute. `is_enabled` is asked before each. A second start does nothing.
    pub fn start_once(self: &Arc<Self>, is_enabled: impl Fn() -> bool + Send + Sync + 'static) {
        let mut timer = lock(&self.timer);
        if timer.is_some() {
            return;
        }
        let sweep = Arc::downgrade(self);
        let passes = self.parts.runtime.spawn(async move {
            let mut passes = interval_at(Instant::now() + SWEEP_INTERVAL, SWEEP_INTERVAL);
            passes.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                passes.tick().await;
                let Some(sweep) = sweep.upgrade() else {
                    return;
                };
                let pass = || {
                    if is_enabled() {
                        sweep.sweep();
                    }
                };
                if caught(pass).is_none() {
                    sweep.report(vec![("stage", "pass".to_owned())]);
                }
            }
        });
        *timer = Some(passes.abort_handle());
    }

    pub fn stop(&self) {
        if let Some(timer) = lock(&self.timer).take() {
            timer.abort();
        }
    }
}
