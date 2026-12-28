//! Notices when the page stood still, and which scripts held it up.
//!
//! A timer that comes late says when. The browser's own long frames say what ran. The page behind other
//! windows runs its timers rarely, so what comes late there is counted by itself.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use jiff::Timestamp;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize, Serializer};

const SAMPLE_INTERVAL_MS: i32 = 100;
const SPIKE_THRESHOLD_MS: i32 = 75;
const RING_SIZE: usize = 120;
const LONG_FRAME_RING_SIZE: usize = 60;
const LONG_FRAME_SCRIPT_FLOOR_MS: f64 = 5.0;
const LONG_FRAME_SCRIPTS_PER_FRAME: usize = 5;
/// How many of each wait for the journal when nobody takes them.
const UNCOLLECTED_LIMIT: usize = 200;

/// Ends what it stands for when it is dropped.
pub type Held = Box<dyn Any>;

/// What the recorder asks of its page.
pub trait LagPage {
    /// Milliseconds since the page opened: `performance.now()`.
    fn elapsed(&self) -> f64;
    /// The time since 1970 that [`Self::elapsed`] counts from.
    fn time_origin(&self) -> f64;
    /// Milliseconds since 1970: `Date.now()`.
    fn now(&self) -> f64;
    /// `document.hidden`
    fn is_hidden(&self) -> bool;
    /// `setInterval`. `None` where there is no page.
    fn every(&self, milliseconds: i32, call: Box<dyn FnMut()>) -> Option<Held>;
    /// Hears of each `long-animation-frame`, with `buffered` of those before now too. `None` where the browser
    /// does not tell of them.
    fn observe_long_frames(
        &self,
        buffered: bool,
        seen: Box<dyn FnMut(Vec<LongAnimationFrameTiming>)>,
    ) -> Option<Held>;
}

/// A script in a [`LongAnimationFrameTiming`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LongAnimationFrameScript {
    pub duration: f64,
    #[serde(rename = "sourceURL")]
    pub source_url: Option<String>,
    pub source_function_name: Option<String>,
    pub invoker_type: Option<String>,
    pub invoker: Option<String>,
    pub forced_style_and_layout_duration: Option<f64>,
}

/// A frame that took long, as the browser tells it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LongAnimationFrameTiming {
    pub start_time: f64,
    pub duration: f64,
    pub blocking_duration: Option<f64>,
    pub render_start: Option<f64>,
    pub style_and_layout_start: Option<f64>,
    pub scripts: Option<Vec<LongAnimationFrameScript>>,
}

/// A time the page stood still.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLagSpike {
    pub at: String,
    pub lag_ms: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLongFrameScript {
    #[serde(rename = "sourceURL")]
    pub source_url: String,
    pub source_function_name: String,
    pub invoker_type: String,
    pub invoker: String,
    pub duration_ms: Number,
    pub forced_layout_ms: Number,
}

/// A frame that took long, with the scripts that took most of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLongFrame {
    pub at: String,
    pub duration_ms: Number,
    pub blocking_ms: Number,
    pub render_ms: Number,
    pub style_layout_ms: Number,
    pub scripts: Vec<RendererLongFrameScript>,
}

/// The long frames of a report. An empty list says that nothing was slow, so a browser that does not tell of
/// them has a word of its own.
#[derive(Debug, Clone, PartialEq)]
pub enum LongFrames {
    Recorded(Vec<RendererLongFrame>),
    Unavailable,
}

impl Serialize for LongFrames {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Recorded(frames) => frames.serialize(serializer),
            Self::Unavailable => serializer.serialize_str("unavailable"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLagReport {
    pub monitoring: bool,
    pub monitoring_for_ms: Option<Number>,
    pub sample_interval_ms: Number,
    pub spike_threshold_ms: Number,
    pub samples: u64,
    pub max_lag_ms: Number,
    pub spike_count: u64,
    pub recent_spikes: Vec<RendererLagSpike>,
    pub document_hidden: bool,
    pub hidden_spike_count: u64,
    pub max_hidden_lag_ms: Number,
    pub recent_long_frames: LongFrames,
}

/// What came since somebody last took it. The lag journal of the app's own program does.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLagRecords {
    pub spikes: Vec<RendererLagSpike>,
    pub long_frames: Vec<RendererLongFrame>,
}

#[derive(Default)]
struct Recorded {
    timer: Option<Held>,
    observer: Option<Held>,
    started_at: Option<f64>,
    last_fire: f64,
    samples: u64,
    max_lag: f64,
    spike_count: u64,
    recent_spikes: VecDeque<RendererLagSpike>,
    hidden_spike_count: u64,
    max_hidden_lag: f64,
    was_hidden: bool,
    recent_long_frames: VecDeque<RendererLongFrame>,
    /// Stays true after a stop, so what was recorded stays in the report.
    has_long_frames: bool,
    uncollected_spikes: VecDeque<RendererLagSpike>,
    uncollected_long_frames: VecDeque<RendererLongFrame>,
}

/// The recorder of one page. What it recorded outlives a stop. A clone is the same one.
#[derive(Clone)]
pub struct LagRecorder {
    page: Rc<dyn LagPage>,
    recorded: Rc<RefCell<Recorded>>,
}

fn keep<Entry>(ring: &mut VecDeque<Entry>, entry: Entry, size: usize) {
    ring.push_back(entry);
    if ring.len() > size {
        ring.pop_front();
    }
}

/// `Math.round`
fn rounded(value: f64) -> Number {
    Number::new(js::round(value))
}

/// `new Date(milliseconds).toISOString()`
pub(crate) fn iso(milliseconds: f64) -> String {
    let time = Timestamp::from_millisecond(milliseconds as i64).unwrap_or_default();
    js::to_iso_string(time)
}

fn to_long_frame(entry: LongAnimationFrameTiming, time_origin: f64) -> RendererLongFrame {
    let end = entry.start_time + entry.duration;
    let since = |start: Option<f64>| {
        let start = start.filter(|start| *start != 0.0);
        start.map_or(Number::ZERO, |start| rounded(end - start))
    };
    let scripts = entry.scripts.unwrap_or_default().into_iter();
    let mut scripts: Vec<_> = scripts
        .map(|script| RendererLongFrameScript {
            source_url: script.source_url.unwrap_or_default(),
            source_function_name: script.source_function_name.unwrap_or_default(),
            invoker_type: script.invoker_type.unwrap_or_default(),
            invoker: script.invoker.unwrap_or_default(),
            duration_ms: rounded(script.duration),
            forced_layout_ms: rounded(script.forced_style_and_layout_duration.unwrap_or(0.0)),
        })
        .filter(|script| script.duration_ms.get() >= LONG_FRAME_SCRIPT_FLOOR_MS)
        .collect();
    scripts.sort_by(|left, right| right.duration_ms.get().total_cmp(&left.duration_ms.get()));
    scripts.truncate(LONG_FRAME_SCRIPTS_PER_FRAME);
    RendererLongFrame {
        at: iso(time_origin + entry.start_time),
        duration_ms: rounded(entry.duration),
        blocking_ms: rounded(entry.blocking_duration.unwrap_or(0.0)),
        render_ms: since(entry.render_start),
        style_layout_ms: since(entry.style_and_layout_start),
        scripts,
    }
}

impl Recorded {
    fn sample(&mut self, page: &dyn LagPage) {
        let now = page.elapsed();
        let lag = now - self.last_fire - f64::from(SAMPLE_INTERVAL_MS);
        self.last_fire = now;
        self.samples += 1;
        let is_hidden = page.is_hidden();
        // The first sample after the page is back still carries the wait from before.
        let is_throttled = is_hidden || self.was_hidden;
        self.was_hidden = is_hidden;
        let is_spike = lag >= f64::from(SPIKE_THRESHOLD_MS);
        if is_throttled {
            self.max_hidden_lag = self.max_hidden_lag.max(lag);
            self.hidden_spike_count += u64::from(is_spike);
            return;
        }
        self.max_lag = self.max_lag.max(lag);
        if is_spike {
            self.spike_count += 1;
            let spike = RendererLagSpike {
                at: iso(page.now()),
                lag_ms: rounded(lag),
            };
            keep(&mut self.recent_spikes, spike.clone(), RING_SIZE);
            keep(&mut self.uncollected_spikes, spike, UNCOLLECTED_LIMIT);
        }
    }

    fn saw(&mut self, entries: Vec<LongAnimationFrameTiming>, time_origin: f64) {
        for entry in entries {
            let frame = to_long_frame(entry, time_origin);
            keep(
                &mut self.recent_long_frames,
                frame.clone(),
                LONG_FRAME_RING_SIZE,
            );
            keep(&mut self.uncollected_long_frames, frame, UNCOLLECTED_LIMIT);
        }
    }
}

impl LagRecorder {
    #[must_use]
    pub fn new(page: Rc<dyn LagPage>) -> Self {
        Self {
            page,
            recorded: Rc::default(),
        }
    }

    /// `startRendererLagRecorder`. It does nothing while the recorder runs.
    pub fn start(&self) {
        if self.recorded.borrow().timer.is_some() {
            return;
        }
        self.observe_long_frames();
        {
            let mut recorded = self.recorded.borrow_mut();
            recorded.started_at = Some(self.page.now());
            recorded.last_fire = self.page.elapsed();
        }
        let (page, recorded) = (Rc::clone(&self.page), Rc::downgrade(&self.recorded));
        let sample = move || {
            if let Some(recorded) = recorded.upgrade() {
                recorded.borrow_mut().sample(&*page);
            }
        };
        let timer = self.page.every(SAMPLE_INTERVAL_MS, Box::new(sample));
        self.recorded.borrow_mut().timer = timer;
    }

    fn observe_long_frames(&self) {
        let is_first = {
            let recorded = self.recorded.borrow();
            if recorded.observer.is_some() {
                return;
            }
            !recorded.has_long_frames
        };
        let (page, recorded) = (Rc::clone(&self.page), Rc::downgrade(&self.recorded));
        let seen = move |entries| {
            if let Some(recorded) = recorded.upgrade() {
                recorded.borrow_mut().saw(entries, page.time_origin());
            }
        };
        // Asked for a second time, the frames from before would be in the report twice.
        let observer = self.page.observe_long_frames(is_first, Box::new(seen));
        let mut recorded = self.recorded.borrow_mut();
        recorded.has_long_frames |= observer.is_some();
        recorded.observer = observer;
    }

    /// `stopRendererLagRecorder`
    pub fn stop(&self) {
        let held = {
            let mut recorded = self.recorded.borrow_mut();
            (recorded.timer.take(), recorded.observer.take())
        };
        drop(held);
    }

    /// `takeRendererLagRecords`: what came since the last call. The report keeps its own.
    pub fn take_records(&self) -> RendererLagRecords {
        let mut recorded = self.recorded.borrow_mut();
        RendererLagRecords {
            spikes: std::mem::take(&mut recorded.uncollected_spikes).into(),
            long_frames: std::mem::take(&mut recorded.uncollected_long_frames).into(),
        }
    }

    /// `getRendererLagReport`
    #[must_use]
    pub fn report(&self) -> RendererLagReport {
        let recorded = self.recorded.borrow();
        let long_frames = || recorded.recent_long_frames.iter().cloned().collect();
        let since = |start: f64| Number::new(self.page.now() - start);
        RendererLagReport {
            monitoring: recorded.timer.is_some(),
            monitoring_for_ms: recorded.started_at.map(since),
            sample_interval_ms: SAMPLE_INTERVAL_MS.into(),
            spike_threshold_ms: SPIKE_THRESHOLD_MS.into(),
            samples: recorded.samples,
            max_lag_ms: rounded(recorded.max_lag),
            spike_count: recorded.spike_count,
            recent_spikes: recorded.recent_spikes.iter().cloned().collect(),
            document_hidden: self.page.is_hidden(),
            hidden_spike_count: recorded.hidden_spike_count,
            max_hidden_lag_ms: rounded(recorded.max_hidden_lag),
            recent_long_frames: if recorded.has_long_frames {
                LongFrames::Recorded(long_frames())
            } else {
                LongFrames::Unavailable
            },
        }
    }
}
