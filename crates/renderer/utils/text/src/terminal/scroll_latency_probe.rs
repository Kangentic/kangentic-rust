//! Times this window's half of a scroll or a key in a terminal, in a development build only: the wheel or key,
//! what the terminal sends for it, the output that comes back, and the frame that shows it.
//!
//! The process that runs the sessions times its own part, and the inspection server puts the two together.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::RoundTripInput;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use serde::{Deserialize, Serialize};

use crate::page::{Frames, Timers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RendererRoundTripStage {
    /// The wheel turned over a session's terminal.
    Wheel,
    /// A key went down in one, at the time the window got it.
    Key,
    /// The terminal made a mouse report of it.
    Report,
    /// One report or one key leaves for the session. Several that were joined into one write are neither.
    Send,
    /// Output came.
    Arrive,
    /// The terminal took a slice of it in.
    Parsed,
    /// The next frame after that.
    Painted,
}

/// A stage that is noted from outside, without the ones the probe finds itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotedStage {
    Report,
    Send,
    Arrive,
}

impl From<NotedStage> for RendererRoundTripStage {
    fn from(stage: NotedStage) -> Self {
        match stage {
            NotedStage::Report => Self::Report,
            NotedStage::Send => Self::Send,
            NotedStage::Arrive => Self::Arrive,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererRoundTripEvent {
    /// Milliseconds since the page opened.
    pub at: f64,
    pub session_id: String,
    pub stage: RendererRoundTripStage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chars: Option<usize>,
    /// Only for a `send`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<RoundTripInput>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererRoundTripReading {
    pub armed_at: Option<f64>,
    pub armed_until: f64,
    pub now: f64,
    /// The time since 1970 that `at` counts from.
    pub time_origin: f64,
    pub events: Vec<RendererRoundTripEvent>,
    pub dropped_events: usize,
}

/// When a window of the probe opened and when it closes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmedWindow {
    pub armed_at: f64,
    pub armed_until: f64,
}

const EVENT_RING_SIZE: usize = 50_000;
const MAX_ARM_MS: f64 = 120_000.0;

/// The probe of one window. Its page hands it every wheel and key event over a terminal, with the session
/// (`sessionIdOfTerminalTarget` in `src/renderer/utils/terminal-grid-registry.ts`), before the terminal sees
/// them.
pub struct ScrollLatencyProbe {
    /// False in a build that people use, and then nothing is ever recorded.
    is_dev: bool,
    timers: Rc<dyn Timers>,
    frames: Rc<dyn Frames>,
    armed_at: Cell<Option<f64>>,
    armed_until: Cell<f64>,
    events: RefCell<Vec<RendererRoundTripEvent>>,
    dropped_events: Cell<usize>,
}

impl ScrollLatencyProbe {
    pub fn new(is_dev: bool, timers: Rc<dyn Timers>, frames: Rc<dyn Frames>) -> Rc<Self> {
        Rc::new(Self {
            is_dev,
            timers,
            frames,
            armed_at: Cell::new(None),
            armed_until: Cell::new(0.0),
            events: RefCell::default(),
            dropped_events: Cell::new(0),
        })
    }

    /// Records for `duration_ms` from now, and forgets the last window's events.
    pub fn arm(&self, duration_ms: f64) -> ArmedWindow {
        if !self.is_dev {
            return ArmedWindow::default();
        }
        let armed_at = self.timers.now();
        let armed_until = armed_at + js::round(duration_ms).clamp(100.0, MAX_ARM_MS);
        self.armed_at.set(Some(armed_at));
        self.armed_until.set(armed_until);
        self.events.take();
        self.dropped_events.set(0);
        ArmedWindow {
            armed_at,
            armed_until,
        }
    }

    /// The time, while the probe records.
    fn recording_now(&self) -> Option<f64> {
        let now = self.timers.now();
        let is_over = now >= self.armed_until.get();
        (self.is_dev && !is_over).then_some(now)
    }

    fn record(&self, event: RendererRoundTripEvent) {
        let mut events = self.events.borrow_mut();
        if events.len() >= EVENT_RING_SIZE {
            self.dropped_events.set(self.dropped_events.get() + 1);
        } else {
            events.push(event);
        }
    }

    /// The wheel turned over an element that may be in a session's terminal.
    pub fn wheel(&self, session_id: Option<&str>) {
        if let (Some(at), Some(session_id)) = (self.recording_now(), session_id) {
            self.record(RendererRoundTripEvent::new(
                at,
                session_id,
                RendererRoundTripStage::Wheel,
            ));
        }
    }

    /// A key went down. `received_at` is the event's own time, so the wait behind a long frame counts. Only one
    /// printable character or Backspace is recorded, because only those are sent as one key.
    pub fn key(
        &self,
        session_id: Option<&str>,
        key: &str,
        modifiers: &ClickModifiers,
        received_at: f64,
    ) {
        let is_shortcut = modifiers.ctrl_key || modifiers.meta_key || modifiers.alt_key;
        let is_sent_alone = js::length(key) == 1 || key == "Backspace";
        if self.recording_now().is_none() || is_shortcut || !is_sent_alone {
            return;
        }
        if let Some(session_id) = session_id {
            self.record(RendererRoundTripEvent::new(
                received_at,
                session_id,
                RendererRoundTripStage::Key,
            ));
        }
    }

    /// Records one stage of a session.
    pub fn note_stage(
        &self,
        session_id: &str,
        stage: NotedStage,
        chars: Option<usize>,
        input: Option<RoundTripInput>,
    ) {
        if let Some(at) = self.recording_now() {
            let event = RendererRoundTripEvent::new(at, session_id, stage.into());
            self.record(RendererRoundTripEvent {
                chars,
                input,
                ..event
            });
        }
    }

    /// Records that a terminal took in `chars` of output, and the next frame after it.
    pub fn note_parsed(self: &Rc<Self>, session_id: &str, chars: usize) {
        let Some(at) = self.recording_now() else {
            return;
        };
        let event = RendererRoundTripEvent::new(at, session_id, RendererRoundTripStage::Parsed);
        self.record(RendererRoundTripEvent {
            chars: Some(chars),
            ..event
        });
        let (probe, session_id) = (Rc::clone(self), session_id.to_owned());
        self.frames.request_frame(Box::new(move |_| {
            let at = probe.timers.now();
            probe.record(RendererRoundTripEvent::new(
                at,
                &session_id,
                RendererRoundTripStage::Painted,
            ));
        }));
    }

    /// What was recorded. `time_origin` is the time since 1970 at which the page opened.
    #[must_use]
    pub fn read(&self, time_origin: f64) -> RendererRoundTripReading {
        RendererRoundTripReading {
            armed_at: self.armed_at.get(),
            armed_until: self.armed_until.get(),
            now: self.timers.now(),
            time_origin,
            events: self.events.borrow().clone(),
            dropped_events: self.dropped_events.get(),
        }
    }
}

impl RendererRoundTripEvent {
    fn new(at: f64, session_id: &str, stage: RendererRoundTripStage) -> Self {
        Self {
            at,
            session_id: session_id.to_owned(),
            stage,
            chars: None,
            input: None,
        }
    }
}
