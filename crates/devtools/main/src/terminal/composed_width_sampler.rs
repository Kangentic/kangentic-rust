//! Measures the width an agent draws at, a second after its terminal was resized.
//!
//! The reading goes back into the trace of the terminals beside the resize, so a log of a terminal that went
//! wrong says whether the agent followed.

use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_shared_types::Number;
use serde::Serialize;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::composed_width::{composed_matches_pty, measure_composed_cols};
use super::trace::TerminalTraceEvent;
use crate::{blocking, lock};

/// Long enough for an agent to draw again after the last resize of a drag.
pub const COMPOSED_SAMPLE_DELAY: Duration = Duration::from_secs(1);

/// The sizes of a session, from `getTerminalDimensions()` of the session manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedSampleDimensions {
    pub session_id: String,
    pub pty_cols: Option<u32>,
    pub pty_rows: Option<u32>,
    pub last_cols: Option<u32>,
    pub last_rows: Option<u32>,
    pub in_alt_screen: bool,
}

/// The session manager, as far as a sample needs it.
#[async_trait]
pub trait ComposedSampleSource: Send + Sync {
    /// `getTerminalDimensions()`
    async fn terminal_dimensions(
        &self,
    ) -> Result<Vec<ComposedSampleDimensions>, Box<dyn Error + Send + Sync>>;

    /// `getRawScrollback(sessionId)`
    async fn raw_scrollback(
        &self,
        session_id: &str,
    ) -> Result<String, Box<dyn Error + Send + Sync>>;
}

/// The detail of a `composed-sample` in the trace.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposedSample {
    pub composed_cols: Option<Number>,
    pub sample_count: u64,
    pub pty_cols: Option<u32>,
    pub pty_rows: Option<u32>,
    pub host_cols: Option<u32>,
    pub host_rows: Option<u32>,
    pub matches_pty: Option<bool>,
}

/// The session manager, or `None` while there is none.
pub type SampleSource = Arc<dyn Fn() -> Option<Arc<dyn ComposedSampleSource>> + Send + Sync>;
/// Puts a sample of a session into the trace, as the event `composed-sample`.
pub type RecordSample = Arc<dyn Fn(&str, ComposedSample) + Send + Sync>;

struct Waiting {
    resize: u64,
    timer: AbortHandle,
}

#[derive(Default)]
struct Timers {
    resizes: u64,
    waiting: HashMap<String, Waiting>,
}

/// `createComposedWidthSampler(options)`
pub struct ComposedWidthSampler {
    source: SampleSource,
    record: RecordSample,
    delay: Duration,
    runtime: Handle,
    timers: Arc<Mutex<Timers>>,
}

impl ComposedWidthSampler {
    #[must_use]
    pub fn new(
        source: SampleSource,
        record: RecordSample,
        delay: Duration,
        runtime: Handle,
    ) -> Self {
        Self {
            source,
            record,
            delay,
            runtime,
            timers: Arc::default(),
        }
    }

    /// The listener of the trace. A resize starts the wait of its session over. A sample that already began
    /// goes on.
    pub fn traced(&self, entry: &TerminalTraceEvent) {
        if entry.event != "pty-resize" {
            return;
        }
        let session_id = entry.session_id.clone();
        let mut timers = lock(&self.timers);
        timers.resizes += 1;
        let resize = timers.resizes;
        let (source, record) = (Arc::clone(&self.source), Arc::clone(&self.record));
        let (all_timers, delay) = (Arc::clone(&self.timers), self.delay);
        let task = self.runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            {
                let mut timers = lock(&all_timers);
                if (timers.waiting.get(&session_id)).is_none_or(|waiting| waiting.resize != resize)
                {
                    return;
                }
                // From here on nothing can stop it.
                timers.waiting.remove(&session_id);
            }
            if let Some(source) = source()
                && let Some(sample) = sample(&*source, &session_id).await
            {
                record(&session_id, sample);
            }
        });
        let timer = task.abort_handle();
        let earlier = (timers.waiting).insert(entry.session_id.clone(), Waiting { resize, timer });
        if let Some(earlier) = earlier {
            earlier.timer.abort();
        }
    }

    /// `dispose()`: drops the samples that wait.
    pub fn dispose(&self) {
        for (_, waiting) in lock(&self.timers).waiting.drain() {
            waiting.timer.abort();
        }
    }
}

/// `None` for a session that is gone, one outside the alternate screen, where the length of a run says
/// nothing about the width, and one that could not be read.
async fn sample(source: &dyn ComposedSampleSource, session_id: &str) -> Option<ComposedSample> {
    let dimensions = (source.terminal_dimensions().await.ok()?.into_iter())
        .find(|dimensions| dimensions.session_id == session_id)
        .filter(|dimensions| dimensions.in_alt_screen)?;
    let pty_cols = dimensions.pty_cols.map(f64::from);
    let scrollback = source.raw_scrollback(session_id).await.ok()?;
    let measured = blocking(move || measure_composed_cols(&scrollback, pty_cols)).await;
    Some(ComposedSample {
        composed_cols: measured.composed_cols,
        sample_count: measured.sample_count,
        pty_cols: dimensions.pty_cols,
        pty_rows: dimensions.pty_rows,
        host_cols: dimensions.last_cols,
        host_rows: dimensions.last_rows,
        matches_pty: composed_matches_pty(measured.composed_cols.map(Number::get), pty_cols),
    })
}

/// The cases of `tests/unit/composed-width-sampler.test.ts`.
#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;

    use super::*;
    use crate::terminal::trace::{TerminalTraceProcess, TerminalTraceSource};

    const PANEL: ComposedSampleDimensions = ComposedSampleDimensions {
        session_id: String::new(),
        pty_cols: Some(210),
        pty_rows: Some(48),
        last_cols: Some(210),
        last_rows: Some(48),
        in_alt_screen: true,
    };

    fn rows(columns: usize, count: usize) -> String {
        format!(
            "\u{1b}[?1049h{}",
            format!("{}\r\n", "─".repeat(columns)).repeat(count)
        )
    }

    #[derive(Default)]
    struct Fake {
        sessions: Vec<(ComposedSampleDimensions, Option<String>)>,
        raw_reads: Mutex<Vec<String>>,
        /// How many of them gave a text, so how many samples there will be.
        answered: AtomicUsize,
        /// Holds a read until it is told to go on.
        gate: Option<Notify>,
        has_no_dimensions: bool,
    }

    impl Fake {
        fn with(
            mut self,
            session_id: &str,
            dimensions: ComposedSampleDimensions,
            raw: Option<String>,
        ) -> Self {
            let session_id = session_id.to_owned();
            (self.sessions).push((
                ComposedSampleDimensions {
                    session_id,
                    ..dimensions
                },
                raw,
            ));
            self
        }
    }

    #[async_trait]
    impl ComposedSampleSource for Fake {
        async fn terminal_dimensions(
            &self,
        ) -> Result<Vec<ComposedSampleDimensions>, Box<dyn Error + Send + Sync>> {
            if self.has_no_dimensions {
                return Err("pty host restarting".into());
            }
            Ok(self
                .sessions
                .iter()
                .map(|(dimensions, _)| dimensions.clone())
                .collect())
        }

        async fn raw_scrollback(
            &self,
            session_id: &str,
        ) -> Result<String, Box<dyn Error + Send + Sync>> {
            lock(&self.raw_reads).push(session_id.to_owned());
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            let session =
                (self.sessions.iter()).find(|(dimensions, _)| dimensions.session_id == session_id);
            let raw = session.and_then(|(_, raw)| raw.clone());
            if raw.is_some() {
                self.answered.fetch_add(1, Ordering::Relaxed);
            }
            raw.ok_or_else(|| "pty host restarting".into())
        }
    }

    struct Run {
        sampler: ComposedWidthSampler,
        source: Arc<Fake>,
        recorded: Arc<Mutex<Vec<(String, ComposedSample)>>>,
    }

    impl Run {
        fn new(source: Fake) -> Self {
            let source = Arc::new(source);
            let recorded: Arc<Mutex<Vec<(String, ComposedSample)>>> = Arc::default();
            let (given, kept) = (Arc::clone(&source), Arc::clone(&recorded));
            let sampler = ComposedWidthSampler::new(
                Arc::new(move || Some(Arc::clone(&given) as Arc<dyn ComposedSampleSource>)),
                Arc::new(move |session_id, sample| {
                    lock(&kept).push((session_id.to_owned(), sample))
                }),
                COMPOSED_SAMPLE_DELAY,
                Handle::current(),
            );
            Self {
                sampler,
                source,
                recorded,
            }
        }

        fn traced(&self, session_id: &str, event: &str) {
            self.sampler.traced(&TerminalTraceEvent {
                ts: 0,
                source: TerminalTraceSource::Main,
                process: TerminalTraceProcess::PtyHost,
                session_id: session_id.to_owned(),
                event: event.to_owned(),
                detail: None,
            });
        }

        fn recorded(&self) -> Vec<(String, ComposedSample)> {
            lock(&self.recorded).clone()
        }

        /// Lets the timers run whose time has come, and what they started. Nothing really waits, because the
        /// clock is stopped.
        async fn wait(&self, milliseconds: u64) {
            tokio::time::sleep(Duration::from_millis(milliseconds)).await;
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            // The measuring has a thread of its own.
            while lock(&self.recorded).len() < self.source.answered.load(Ordering::Relaxed) {
                tokio::task::yield_now().await;
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn records_all_three_grids_and_whether_the_agent_followed() {
        let glued = ComposedSampleDimensions {
            pty_cols: Some(306),
            last_cols: Some(306),
            ..PANEL
        };
        let unknown = ComposedSampleDimensions {
            pty_cols: None,
            ..PANEL
        };
        let source = Fake::default()
            .with("behind", PANEL, Some(rows(306, 6)))
            .with("glued", glued, Some(rows(612, 9)))
            .with("followed", PANEL, Some(rows(210, 6)))
            .with("unknown", unknown, Some(rows(306, 6)));
        let run = Run::new(source);
        for session_id in ["behind", "glued", "followed", "unknown"] {
            run.traced(session_id, "pty-resize");
            run.wait(1000).await;
        }
        let recorded = run.recorded();
        let read = |index: usize| {
            let (session_id, sample) = &recorded[index];
            (
                session_id.as_str(),
                sample.composed_cols.map(Number::get),
                sample.matches_pty,
            )
        };
        // Nothing but 306 wide rows: 306 and its half explain them alike, and the half is nearer to 210.
        assert_eq!(read(0), ("behind", Some(153.0), Some(false)));
        assert_eq!(read(1), ("glued", Some(306.0), Some(true)));
        assert_eq!(read(2), ("followed", Some(210.0), Some(true)));
        assert_eq!(read(3), ("unknown", Some(306.0), None));
        let sample = recorded[0].1;
        let grids = (
            sample.pty_cols,
            sample.pty_rows,
            sample.host_cols,
            sample.host_rows,
        );
        assert_eq!(grids, (Some(210), Some(48), Some(210), Some(48)));
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_the_last_resize_of_each_session() {
        let source = Fake::default().with("a", PANEL, Some(rows(306, 6))).with(
            "b",
            PANEL,
            Some(rows(210, 6)),
        );
        let run = Run::new(source);
        run.traced("a", "pty-resize");
        run.wait(999).await;
        run.traced("a", "pty-resize");
        run.wait(500).await;
        run.traced("b", "pty-resize");
        run.wait(499).await;
        assert_eq!(run.recorded(), []);
        run.wait(1).await;
        assert_eq!(run.recorded().len(), 1);
        run.wait(500).await;
        assert_eq!(run.recorded().len(), 2);
        assert_eq!(*lock(&run.source.raw_reads), ["a", "b"]);
    }

    #[tokio::test(start_paused = true)]
    async fn takes_no_sample_where_there_is_nothing_to_read() {
        let shell = ComposedSampleDimensions {
            in_alt_screen: false,
            ..PANEL
        };
        let source = Fake::default()
            .with("shell", shell, Some(rows(306, 6)))
            .with("unreadable", PANEL, None)
            .with("traced", PANEL, Some(rows(306, 6)));
        let run = Run::new(source);
        run.traced("shell", "pty-resize");
        run.traced("gone", "pty-resize");
        run.traced("traced", "settle");
        run.traced("traced", "composed-sample");
        run.wait(2000).await;
        assert_eq!(*lock(&run.source.raw_reads), Vec::<String>::new());
        run.traced("unreadable", "pty-resize");
        run.wait(1000).await;
        assert_eq!(*lock(&run.source.raw_reads), ["unreadable"]);
        run.traced("traced", "pty-resize");
        run.sampler.dispose();
        run.wait(2000).await;
        assert_eq!(run.recorded(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_sample_that_began_is_recorded_whatever_comes_after() {
        let source = Fake {
            gate: Some(Notify::new()),
            ..Fake::default()
        };
        let run = Run::new(source.with("a", PANEL, Some(rows(210, 6))));
        run.traced("a", "pty-resize");
        run.wait(1000).await;
        assert_eq!(*lock(&run.source.raw_reads), ["a"]);
        run.traced("a", "pty-resize");
        run.sampler.dispose();
        run.source.gate.as_ref().unwrap().notify_one();
        run.wait(2000).await;
        assert_eq!(run.recorded().len(), 1);
        assert_eq!(*lock(&run.source.raw_reads), ["a"]);
    }

    #[tokio::test(start_paused = true)]
    async fn takes_the_next_sample_after_one_that_had_no_dimensions() {
        let source = Fake {
            has_no_dimensions: true,
            ..Fake::default()
        };
        let run = Run::new(source.with("a", PANEL, Some(rows(210, 6))));
        run.traced("a", "pty-resize");
        run.wait(1000).await;
        assert_eq!(*lock(&run.source.raw_reads), Vec::<String>::new());
        assert_eq!(run.recorded(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn is_quiet_while_there_is_no_session_manager() {
        let asked = Arc::new(Mutex::new(0));
        let count = Arc::clone(&asked);
        let sampler = ComposedWidthSampler::new(
            Arc::new(move || {
                *lock(&count) += 1;
                None
            }),
            Arc::new(|_, _| panic!("there is nothing to record")),
            COMPOSED_SAMPLE_DELAY,
            Handle::current(),
        );
        let run = Run {
            sampler,
            source: Arc::default(),
            recorded: Arc::default(),
        };
        run.traced("a", "pty-resize");
        run.wait(1000).await;
        assert_eq!(*lock(&asked), 1);
    }
}
