//! Connects the journal to the running app: what the monitor, the stall profiler and the start of the app say
//! goes in as it happens, and what the window recorded is fetched every 30 seconds.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_browser_cdp::{EvaluateOptions, PageDriver};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::logs::append_queue::AppendQueue;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};

use super::journal::{
    LagJournal, LagJournalLaunchFacts, LagJournalOptions, RendererLagRecords, StartupMark,
};
use super::reader::{KEEP_LAUNCHES, LagJournals};
use super::stall_profiler::StallProfiler;
use crate::{MainPage, lock};

const RENDERER_POLL_INTERVAL: Duration = Duration::from_secs(30);
const PRUNE_DELAY: Duration = Duration::from_secs(60);

const TAKE_RENDERER_RECORDS: &str = "(() => {
  const take = window.__kangenticTakeLagRecords;
  return typeof take === 'function' ? take() : null;
})()";

/// Told of each finished timeline of the start of the app.
pub type StartupTimelineSink = Arc<dyn Fn(&[StartupMark]) + Send + Sync>;

/// `setStartupTimelineSink` of `startup-timer.ts`.
pub trait StartupTimeline: Send + Sync {
    fn set_sink(&self, sink: Option<StartupTimelineSink>);
}

/// What the journal hears from, and where it writes.
#[derive(Clone)]
pub struct LagJournalHostParts {
    pub monitor: Arc<LagMonitor>,
    pub stall_profiler: Arc<StallProfiler>,
    pub startup: Arc<dyn StartupTimeline>,
    pub page: MainPage,
    pub queue: AppendQueue,
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
}

struct Running {
    journal: Arc<LagJournal>,
    location: LagJournals,
    timers: [JoinHandle<()>; 2],
}

/// The journal of the app.
pub struct LagJournalHost {
    parts: LagJournalHostParts,
    running: Mutex<Option<Running>>,
}

impl LagJournalHost {
    #[must_use]
    pub fn new(parts: LagJournalHostParts) -> Self {
        Self {
            parts,
            running: Mutex::default(),
        }
    }

    /// `getLagJournalLocation()`: the journals, and the id of this launch. `None` before the start and after
    /// the end.
    #[must_use]
    pub fn location(&self) -> Option<(LagJournals, String)> {
        let running = lock(&self.running);
        let running = running.as_ref()?;
        Some((
            running.location.clone(),
            running.journal.launch_id().to_owned(),
        ))
    }

    /// `startLagJournal(options)`. Call it inside a tokio runtime. Does nothing when it runs.
    pub fn start(&self, options: LagJournalOptions, facts: &LagJournalLaunchFacts) {
        let mut running = lock(&self.running);
        if running.is_some() {
            return;
        }
        let LagJournalHostParts { monitor, .. } = &self.parts;
        let location = LagJournals {
            files: Arc::clone(&self.parts.files),
            platform: options.platform,
            directory: options.directory.clone(),
        };
        let journal = Arc::new(LagJournal::new(
            options,
            self.parts.queue.clone(),
            Arc::clone(monitor),
            Arc::clone(&self.parts.clock),
        ));
        journal.record_launch(facts);
        journal.backfill(&monitor.report());
        let target = Arc::clone(&journal);
        monitor.set_record_sink(Some(Arc::new(move |record, relayed_from| {
            target.record_lag(record, relayed_from);
            Ok(())
        })));
        let target = Arc::clone(&journal);
        (self.parts.stall_profiler)
            .set_listener(Some(Arc::new(move |summary| target.record_stall(summary))));
        let target = Arc::clone(&journal);
        (self.parts.startup).set_sink(Some(Arc::new(move |marks| target.record_startup(marks))));
        let timers = [
            tokio::spawn(poll_renderer(
                Arc::clone(&journal),
                Arc::clone(&self.parts.page),
            )),
            tokio::spawn(prune_later(location.clone())),
        ];
        *running = Some(Running {
            journal,
            location,
            timers,
        });
    }

    /// `stopLagJournal(reason)`. The last line waits in the queue, which the app drains when it ends.
    pub fn stop(&self, reason: &str) {
        let Some(running) = lock(&self.running).take() else {
            return;
        };
        for timer in running.timers {
            timer.abort();
        }
        self.parts.monitor.set_record_sink(None);
        self.parts.stall_profiler.set_listener(None);
        self.parts.startup.set_sink(None);
        running.journal.record_exit(reason);
    }
}

async fn poll_renderer(journal: Arc<LagJournal>, page: MainPage) {
    let mut timer = interval_at(
        Instant::now() + RENDERER_POLL_INTERVAL,
        RENDERER_POLL_INTERVAL,
    );
    timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        timer.tick().await;
        if let Some(driver) = page().filter(PageDriver::is_attached) {
            // On its own: a page that never answers holds up no later poll, and one that answers after the
            // stop is still written down.
            tokio::spawn(take_renderer_records(Arc::clone(&journal), driver));
        }
    }
}

async fn take_renderer_records(journal: Arc<LagJournal>, driver: PageDriver) {
    let answer = driver.evaluate(TAKE_RENDERER_RECORDS, EvaluateOptions::default());
    // A page that threw or that has no recorder yet.
    let Ok(records) = answer.await else { return };
    if !records["spikes"].is_array() || !records["longFrames"].is_array() {
        return;
    }
    // On purpose an answer with an entry of a wrong shape is not written down, and the log says so. 0.74.0
    // writes such an entry as it came.
    match serde_json::from_value::<RendererLagRecords>(records) {
        Ok(records) => journal.record_renderer(&records),
        Err(error) => tracing::warn!("[lag-journal] could not read the renderer records: {error}"),
    }
}

async fn prune_later(journals: LagJournals) {
    sleep(PRUNE_DELAY).await;
    let pruned = tokio::task::spawn_blocking(move || journals.prune(KEEP_LAUNCHES)).await;
    if let Ok(Err(error)) = pruned {
        tracing::warn!("[lag-journal] could not prune old launches: {error}");
    }
}
