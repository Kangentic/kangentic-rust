//! Waiting until a session's output goes quiet: its agent has drawn what it was given.
//!
//! The original can also listen to `data`. The manager has not told that event for long and nobody asks for
//! it, so this listens to `data-tap` alone.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_pty_output::buffer::spawn_handoff::strip_ansi_sequences;
use kangentic_shared_domain::js;
use regex::Regex;
use serde::Serialize;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::TypingSessions;
use crate::events::{EventKind, ManagerEvent};

/// The marks of a frame, and the cursor shown and hidden.
const FRAME_MARKERS: [&str; 4] = ["\x1b[?2026h", "\x1b[?2026l", "\x1b[?25h", "\x1b[?25l"];

/// How much output a text is looked for in.
const RECENT_OUTPUT_UNITS: usize = 8_000;

/// Whether the output holds nothing but marks of frames. Some agents write such a frame all the time.
#[must_use]
pub fn draws_nothing(chunk: &str) -> bool {
    let mut rest = chunk;
    while !rest.is_empty() {
        match FRAME_MARKERS
            .iter()
            .find_map(|marker| rest.strip_prefix(marker))
        {
            Some(after) => rest = after,
            None => return false,
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettleEnd {
    /// The output went quiet.
    Idle,
    /// It never did.
    Cap,
    /// There was none, or never the text that was waited for.
    FloorOnly,
    Exited,
}

impl SettleEnd {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Cap => "cap",
            Self::FloorOnly => "floor-only",
            Self::Exited => "exited",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSettled {
    pub waited_ms: f64,
    pub observed_output: bool,
    pub reason: SettleEnd,
}

/// Where the wait was when it was given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleAborted {
    Before,
    During,
    /// The output was quiet, and only the shortest wait was left.
    Floor,
}

#[derive(Debug, Clone, Default)]
pub struct SettleOptions {
    /// Quiet means no output for this long.
    pub idle: Duration,
    /// The wait ends by now, quiet or not.
    pub cap: Duration,
    /// No output counts before this shows, with the colors and all space taken out.
    pub until: Option<Regex>,
    /// The wait takes at least this long.
    pub floor: Duration,
}

struct Settling {
    timers: Rc<Timers>,
    session_id: String,
    options: SettleOptions,
    signal: CancellationToken,
    start: f64,
    observed_output: Cell<bool>,
    recent_output: RefCell<String>,
    idle_timer: Cell<Option<TimerId>>,
    cap_timer: Cell<Option<TimerId>>,
    floor_timer: Cell<Option<TimerId>>,
    in_floor: Cell<bool>,
    listening: RefCell<Vec<Box<dyn Any>>>,
    answer: Cell<Option<oneshot::Sender<OutputSettled>>>,
}

impl Settling {
    fn clear_timer(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.timers.clear(timer);
        }
    }

    fn stop_listening(&self) {
        drop(self.listening.take());
        self.clear_timer(&self.idle_timer);
        self.clear_timer(&self.cap_timer);
    }

    fn answer(&self, reason: SettleEnd) {
        if let Some(answer) = self.answer.take() {
            // Nobody waits any more when this fails.
            let _ = answer.send(OutputSettled {
                waited_ms: self.timers.now_ms() - self.start,
                observed_output: self.observed_output.get(),
                reason,
            });
        }
    }

    fn finish(self: &Rc<Self>, reason: SettleEnd) {
        if self.signal.is_cancelled() {
            return;
        }
        self.stop_listening();
        let elapsed = self.timers.now_ms() - self.start;
        let left = self.options.floor.as_secs_f64() * 1000.0 - elapsed;
        if left <= 0.0 {
            self.answer(reason);
            return;
        }
        self.in_floor.set(true);
        let this = Rc::downgrade(self);
        let timer = self
            .timers
            .after(Duration::from_secs_f64(left / 1000.0), move || {
                if let Some(this) = this.upgrade().filter(|this| !this.signal.is_cancelled()) {
                    this.answer(reason);
                }
            });
        self.floor_timer.set(Some(timer));
    }

    fn on_data(self: &Rc<Self>, data: &str) {
        if draws_nothing(data) || self.signal.is_cancelled() {
            return;
        }
        if let Some(until) = self
            .options
            .until
            .as_ref()
            .filter(|_| !self.observed_output.get())
        {
            let mut recent = self.recent_output.borrow_mut();
            recent.push_str(data);
            let kept = js::last_units(&recent, RECENT_OUTPUT_UNITS).to_owned();
            *recent = kept;
            let mut shown = strip_ansi_sequences(&recent);
            shown.retain(|character| !js::is_space(character));
            if !until.is_match(&shown) {
                return;
            }
        }
        self.observed_output.set(true);
        self.clear_timer(&self.idle_timer);
        let this = Rc::downgrade(self);
        let timer = self.timers.after(self.options.idle, move || {
            if let Some(this) = this.upgrade() {
                this.finish(SettleEnd::Idle);
            }
        });
        self.idle_timer.set(Some(timer));
    }

    fn on_exit(&self) {
        if self.signal.is_cancelled() || self.in_floor.get() {
            return;
        }
        self.stop_listening();
        self.answer(SettleEnd::Exited);
    }
}

/// Ends everything the wait started, however it ends.
struct Ending(Rc<Settling>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.stop_listening();
        self.0.clear_timer(&self.0.floor_timer);
    }
}

/// `waitForOutputSettle`. It listens from this call on, and not from when its answer is awaited. Dropping
/// the answer ends the wait.
///
/// # Errors
/// When `signal` was cancelled first.
pub fn wait_for_output_settle(
    timers: &Rc<Timers>,
    sessions: &dyn TypingSessions,
    session_id: &str,
    options: SettleOptions,
    signal: &CancellationToken,
) -> impl Future<Output = Result<OutputSettled, SettleAborted>> + 'static {
    let (answer, answered) = oneshot::channel();
    let is_aborted = signal.is_cancelled();
    let settling = Rc::new(Settling {
        timers: timers.clone(),
        session_id: session_id.to_owned(),
        signal: signal.clone(),
        start: timers.now_ms(),
        observed_output: Cell::default(),
        recent_output: RefCell::default(),
        idle_timer: Cell::default(),
        cap_timer: Cell::default(),
        floor_timer: Cell::default(),
        in_floor: Cell::default(),
        listening: RefCell::default(),
        answer: Cell::new(Some(answer)),
        options,
    });
    let ending = Ending(settling.clone());
    if !is_aborted {
        listen(&settling, sessions);
    }
    async move {
        if is_aborted {
            return Err(SettleAborted::Before);
        }
        let settling = &ending.0;
        tokio::select! {
            biased;
            Ok(settled) = answered => Ok(settled),
            () = settling.signal.cancelled() => {
                Err(if settling.in_floor.get() { SettleAborted::Floor } else { SettleAborted::During })
            }
        }
    }
}

fn listen(settling: &Rc<Settling>, sessions: &dyn TypingSessions) {
    let tap = sessions.subscribe_data_tap(&settling.session_id);
    let this = Rc::downgrade(settling);
    let data = sessions.events().on(EventKind::DataTap, move |event| {
        if let (
            Some(this),
            ManagerEvent::DataTap {
                session_id, data, ..
            },
        ) = (this.upgrade(), event)
            && *session_id == this.session_id
        {
            this.on_data(data);
        }
    });
    let this = Rc::downgrade(settling);
    let exit = sessions.events().on(EventKind::Exit, move |event| {
        if let (Some(this), ManagerEvent::Exit { session_id, .. }) = (this.upgrade(), event)
            && *session_id == this.session_id
        {
            this.on_exit();
        }
    });
    settling
        .listening
        .borrow_mut()
        .extend([Box::new(data) as Box<dyn Any>, Box::new(exit), tap]);
    let this = Rc::downgrade(settling);
    let cap = settling.timers.after(settling.options.cap, move || {
        if let Some(this) = this.upgrade() {
            this.finish(if this.observed_output.get() {
                SettleEnd::Cap
            } else {
                SettleEnd::FloorOnly
            });
        }
    });
    settling.cap_timer.set(Some(cap));
}
