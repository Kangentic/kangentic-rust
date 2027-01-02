//! Every terminal's output: the ring a window replays, the screen behind it, and what still has to be sent.
//!
//! Output goes out in batches, one per frame. [`BufferManager`] keeps no timers of its own: the caller runs
//! [`BufferManager::run_due`] at [`BufferManager::next_due`].

mod modes;
mod settle;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::time::Instant;

use indexmap::IndexMap;
use kangentic_shared_domain::js;

use self::modes::{Modes, cut_switch};
use self::settle::{FULL_FRAME_CLEAR, POLL_MS, PendingRepaint, Settle};
pub use self::settle::{RepaintWait, SettleId, SettleReason};
use super::grid::Grid;
use super::headless_frame::{GridSize, HeadlessFrame};
use super::mode_reset::{TerminalModeReset, build_terminal_mode_reset};
use super::output_peek::collect_peek_lines;
use super::scrollback::{keep_last, last_part};
use super::spawn_handoff::{find_spawn_handoff_clear, has_printable_output};
use crate::text::CountedText;

/// What a ring keeps, in UTF-16 units. A page shows as many lines of it: `TERMINAL_SCROLLBACK_LINES` of the app's page.
const MAX_SCROLLBACK: usize = 2 * 1024 * 1024;
/// A ring is cut only when it is this much over, because each cut copies all of it.
const SCROLLBACK_TRIM_SLACK: usize = 256 * 1024;
/// What a window gets of a long output when it opens. The rest comes when somebody scrolls up to it or searches: reading
/// all of it takes the page so long that the terminal would come later than with a short ring.
const SCROLLBACK_AT_OPENING: usize = 512 * 1024;
/// What was written for another size leaves the ring once this much follows it. Until then a window gets the parsed
/// screen with its few lines, so a longer ring must not make that last longer.
const SCROLLBACK_AFTER_RESIZE: usize = 512 * 1024;
/// How much of the output before it a session's screen reads at its start. The screen keeps far fewer lines than this
/// holds, and reading it holds up every other terminal.
const MAX_CARRIED_TO_SCREEN: usize = 768 * 1024;
/// The most one flush sends to a consumer.
const MAX_UNITS_PER_FLUSH: usize = 256 * 1024;
/// Lines above the screen that a peek also reads.
const PEEK_SCROLLBACK_LOOKBACK_ROWS: usize = 12;
/// The rows of a session whose terminal never started.
pub const DEFAULT_HEADLESS_ROWS: usize = 30;
/// How long output is gathered before it is sent.
pub const FLUSH_INTERVAL_MS: i64 = 16;
/// Output this soon after input on the alternate screen is an answer to it, and is sent at once.
const PROMPT_FLUSH_AFTER_INPUT_MS: i64 = 250;
/// How long after its start a session's shell may still hand over to the agent. A clear that comes later is a
/// redraw, and history before it has to stay.
const PRE_TUI_TAKEOVER_WINDOW_MS: i64 = 15_000;
/// Drops the lines above the screen, so what the shell printed before the agent began is gone.
const PRE_TUI_SCROLLBACK_CLEAR: &str = "\x1b[3J";

/// Hears what happens to the terminals.
pub trait OutputListener {
    /// A batch of output to send. `end_offset` is the place of its end in everything the session's screen
    /// has read.
    fn flushed(&mut self, session_id: &str, text: &str, end_offset: usize);

    /// Output that waited to be sent and went into a replay instead. A failure is reported through
    /// [`Self::drain_failed`], and the replay goes on.
    fn drained(
        &mut self,
        session_id: &str,
        text: &str,
        end_offset: usize,
    ) -> Result<(), Box<dyn Error + Send + Sync>>;

    /// The original reports this as `drain_listener`.
    fn drain_failed(&mut self, error: &(dyn Error + Send + Sync));

    fn alt_screen_entered(&mut self, session_id: &str);

    fn alt_screen_left(&mut self, session_id: &str);

    fn bracketed_paste_changed(&mut self, session_id: &str, is_on: bool);

    /// Whether a flush reaches anyone. Without a consumer everything goes out in one batch.
    fn has_flush_consumer(&self, session_id: &str) -> bool;

    /// This much, in UTF-16 units, now waits to be sent.
    fn pending_changed(&mut self, session_id: &str, units: usize);

    /// For the terminal trace of a development build.
    fn trace(&mut self, session_id: &str, event: OutputTrace);

    /// The time, when a development build measures its flush timers.
    fn flush_probe(&self) -> Option<Instant> {
        None
    }

    /// A flush that was to wait `planned_ms` from `armed_at` runs now.
    fn flush_timer_ran(&mut self, session_id: &str, planned_ms: i64, armed_at: Instant);
}

/// A step the terminal trace of a development build shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTrace {
    /// `pty-resize`, from and to columns and rows.
    Resize {
        from: (usize, usize),
        to: (usize, usize),
    },
    /// `settle`
    Settle {
        reason: SettleReason,
        detail: Option<SettleDetail>,
    },
    /// `replay-drain`, in UTF-16 units.
    ReplayDrain { units: usize },
    /// `scrollback-sample`, in UTF-16 units.
    ScrollbackSample { source: SampleSource, units: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettleDetail {
    /// How long the wait took. For a resize too old to wait for, its age.
    pub elapsed_ms: i64,
    pub columns: usize,
    pub rows: usize,
    pub is_stacked: bool,
}

/// What a replay was made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleSource {
    ByteReplay,
    /// The parsed screen, because the program is on the alternate one.
    AltScreen,
    /// The parsed screen, because the bytes were written for another size.
    GeometryChange,
}

/// The size a session ended with. The next one that takes over its output starts from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CarryoverGeometry {
    pub columns: usize,
    pub rows: usize,
    /// How much of the ring was written before the last change of size, in UTF-16 units.
    pub geometry_changed_at: Option<usize>,
}

/// How a session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStart {
    /// The ring of the session it takes over, or an empty text.
    pub previous_scrollback: String,
    pub previous_geometry: Option<CarryoverGeometry>,
    pub columns: usize,
    pub rows: usize,
    /// A Command Terminal, where the shell itself is what the user wants to see.
    pub is_transient: bool,
}

impl Default for SessionStart {
    fn default() -> Self {
        Self {
            previous_scrollback: String::new(),
            previous_geometry: None,
            columns: 0,
            rows: DEFAULT_HEADLESS_ROWS,
            is_transient: false,
        }
    }
}

/// What the original calls the dimension state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimensionState {
    pub columns: usize,
    pub rows: usize,
    pub pending_repaint_at_ms: Option<i64>,
    pub is_repaint_stacked: bool,
    pub in_alt_screen: bool,
    pub geometry_changed_at: Option<usize>,
}

/// A screen for a phone, and the place in the output it stands for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeedFrame {
    pub frame: String,
    pub barrier_offset: usize,
}

/// What a window draws of the output before it opened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replay {
    pub text: String,
    /// Whether more is kept than `text` has.
    pub is_cut: bool,
}

/// How much of a session's output is kept, in UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingLimits {
    pub keep: usize,
    pub slack: usize,
    pub after_resize: usize,
}

impl Default for RingLimits {
    fn default() -> Self {
        Self {
            keep: MAX_SCROLLBACK,
            slack: SCROLLBACK_TRIM_SLACK,
            after_resize: SCROLLBACK_AFTER_RESIZE,
        }
    }
}

/// Lengths in UTF-16 units, though the original calls them bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferStats {
    pub pending: usize,
    pub scrollback: usize,
}

/// Where the ring's first frame of the agent begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TuiStart {
    /// Not looked for since the ring was last cut.
    Unknown,
    /// This many bytes into the ring.
    At(usize),
}

#[derive(Debug)]
struct Session<G> {
    /// What still has to be sent.
    outbox: CountedText,
    /// Everything the screen has read, in UTF-16 units.
    written: usize,
    is_flush_scheduled: bool,
    ring: CountedText,
    /// The bytes at the start of the ring that came from the session before.
    own_output_start: usize,
    columns: usize,
    rows: usize,
    pending_repaint: Option<PendingRepaint>,
    /// The part of the ring written for another size, in UTF-16 units.
    geometry_changed_at: Option<usize>,
    /// The wait under way, and the resize it is for.
    settle: Option<(i64, SettleId)>,
    last_data_at_ms: Option<i64>,
    last_input_at_ms: Option<i64>,
    tui_start: TuiStart,
    /// Until when the shell may still hand over to the agent.
    takeover_until_ms: Option<i64>,
    has_printed: bool,
    modes: Modes,
    mode_carry: String,
    screen: HeadlessFrame<G>,
    /// What this session's own terminal has printed, where the screen also shows a session before it and the terminal
    /// leaves its program's questions to us.
    own_screen: Option<HeadlessFrame<G>>,
}

impl<G: Grid> Session<G> {
    /// Cuts a ring that is too long, and moves every place in it along.
    fn trim_ring(&mut self, limits: RingLimits) {
        let (bytes, units) = (self.ring.as_str().len(), self.ring.units());
        let since_resize = self
            .geometry_changed_at
            .map(|at| units.saturating_sub(at))
            .filter(|since| *since >= limits.after_resize);
        let keep = match since_resize {
            Some(since) => since.min(limits.keep),
            None if units > limits.keep + limits.slack => limits.keep,
            None => return,
        };
        keep_last(&mut self.ring, keep);
        let removed_bytes = bytes - self.ring.as_str().len();
        let removed_units = units - self.ring.units();
        self.own_output_start = self.own_output_start.saturating_sub(removed_bytes);
        if let Some(repaint) = &mut self.pending_repaint {
            repaint.ring_length = repaint.ring_length.saturating_sub(removed_bytes);
        }
        self.geometry_changed_at = self
            .geometry_changed_at
            .and_then(|at| at.checked_sub(removed_units))
            .filter(|at| *at > 0);
        self.tui_start = TuiStart::Unknown;
    }

    /// Ends the shell's part when this output has the clear that hands over to the agent. Returns the bytes
    /// of `data` up to the end of that clear.
    fn find_takeover(&mut self, combined: &str, carry_length: usize) -> Option<usize> {
        self.takeover_until_ms?;
        if self.modes.in_alt_screen {
            return None;
        }
        let clear = find_spawn_handoff_clear(combined, self.has_printed)?;
        self.takeover_until_ms = None;
        self.tui_start = TuiStart::At(self.ring.as_str().len() + clear.start - carry_length);
        Some(clear.end.saturating_sub(carry_length))
    }

    /// `units` is the length of `text`.
    fn feed(&mut self, text: &str, units: usize) {
        if text.is_empty() {
            return;
        }
        self.outbox.push_counted(text, units);
        self.screen.write(text);
        if let Some(own) = &mut self.own_screen {
            own.write(text);
        }
        self.written += units;
    }
}

#[derive(Debug)]
enum Timer {
    /// Waits for whichever session has the id when it runs out.
    Flush {
        session_id: String,
        planned_ms: i64,
        probe: Option<Instant>,
    },
    Poll(Settle),
}

/// Holds the output of every session.
pub struct BufferManager<G, L> {
    new_grid: Box<dyn Fn(GridSize) -> G + Send>,
    /// `SERIALIZED_SCROLLBACK_LINES` in the original.
    history: usize,
    limits: RingLimits,
    listener: L,
    sessions: IndexMap<String, Session<G>>,
    /// By when they run out, and then by the order they were set in.
    timers: BTreeMap<(i64, u64), Timer>,
    next_number: u64,
}

impl<G, L: fmt::Debug> fmt::Debug for BufferManager<G, L> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BufferManager")
            .field("sessions", &self.sessions.keys().collect::<Vec<_>>())
            .field("listener", &self.listener)
            .finish_non_exhaustive()
    }
}

impl<G: Grid, L: OutputListener> BufferManager<G, L> {
    /// `history` is the most lines above the screen a frame carries.
    pub fn new(
        new_grid: impl Fn(GridSize) -> G + Send + 'static,
        history: usize,
        listener: L,
    ) -> Self {
        Self {
            new_grid: Box::new(new_grid),
            history,
            limits: RingLimits::default(),
            listener,
            sessions: IndexMap::new(),
            timers: BTreeMap::new(),
            next_number: 0,
        }
    }

    /// The same with other limits. The recordings of 0.74.0 were made with its own, which are smaller.
    #[must_use]
    pub const fn with_limits(mut self, limits: RingLimits) -> Self {
        self.limits = limits;
        self
    }

    pub const fn listener_mut(&mut self) -> &mut L {
        &mut self.listener
    }

    /// Starts a session, or starts one over.
    pub fn init_session(&mut self, session_id: &str, start: SessionStart, now_ms: i64) {
        let SessionStart {
            previous_scrollback,
            previous_geometry,
            columns,
            rows,
            is_transient,
        } = start;
        let mut screen = HeadlessFrame::new(&self.new_grid, columns, rows, self.history);
        let ring = CountedText::from(previous_scrollback);
        let is_new = ring.is_empty();
        if !is_new {
            screen.write(&last_part(
                ring.as_str(),
                ring.units(),
                MAX_CARRIED_TO_SCREEN,
            ));
        }
        let same_size =
            previous_geometry.filter(|before| before.columns == columns && before.rows == rows);
        let geometry_changed_at = if is_new {
            None
        } else {
            same_size.map_or(Some(ring.units()), |before| before.geometry_changed_at)
        };
        let session = Session {
            outbox: CountedText::default(),
            written: 0,
            is_flush_scheduled: false,
            own_output_start: ring.as_str().len(),
            ring,
            columns,
            rows,
            pending_repaint: None,
            geometry_changed_at,
            settle: None,
            last_data_at_ms: None,
            last_input_at_ms: None,
            tui_start: if is_new {
                TuiStart::Unknown
            } else {
                TuiStart::At(0)
            },
            takeover_until_ms: (is_new && !is_transient)
                .then_some(now_ms + PRE_TUI_TAKEOVER_WINDOW_MS),
            has_printed: false,
            modes: Modes::default(),
            mode_carry: String::new(),
            screen,
            own_screen: None,
        };
        self.sessions.insert(session_id.to_owned(), session);
    }

    /// The session's terminal wrote `data`.
    pub fn on_data(&mut self, session_id: &str, data: &str, now_ms: i64) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        if session
            .takeover_until_ms
            .is_some_and(|until| now_ms > until)
        {
            session.takeover_until_ms = None;
        }
        let mut takeover_end = None;
        if !session.mode_carry.is_empty() || data.contains('\x1b') {
            let carry_length = session.mode_carry.len();
            let combined = match std::mem::take(&mut session.mode_carry) {
                carry if carry.is_empty() => Cow::Borrowed(data),
                carry => Cow::Owned(carry + data),
            };
            Self::read_modes(&mut self.listener, session_id, session, &combined);
            takeover_end = session.find_takeover(&combined, carry_length);
            cut_switch(&combined).clone_into(&mut session.mode_carry);
        }
        if session.takeover_until_ms.is_some() && !session.has_printed {
            session.has_printed = if data.contains('\x1b') {
                has_printable_output(data)
            } else {
                data.contains(|character| character > '\x1f')
            };
        }
        let units = js::length(data);
        session.ring.push_counted(data, units);
        // The ring keeps what was written. Only the screens drop the shell's part here, and a replay of the
        // ring starts after it.
        if let Some(end) = takeover_end {
            let units_before = js::length(&data[..end]);
            session.feed(&data[..end], units_before);
            session.feed(PRE_TUI_SCROLLBACK_CLEAR, PRE_TUI_SCROLLBACK_CLEAR.len());
            session.feed(&data[end..], units - units_before);
        } else {
            session.feed(data, units);
        }
        session.last_data_at_ms = Some(now_ms);
        session.trim_ring(self.limits);
        self.listener
            .pending_changed(session_id, session.outbox.units());
        self.schedule_flush(session_id, now_ms, true);
    }

    fn read_modes(listener: &mut L, session_id: &str, session: &mut Session<G>, text: &str) {
        let was_in_alt_screen = session.modes.in_alt_screen;
        let had_bracketed_paste = session.modes.has_bracketed_paste();
        session.modes.read(text);
        match (was_in_alt_screen, session.modes.in_alt_screen) {
            (false, true) => listener.alt_screen_entered(session_id),
            (true, false) => listener.alt_screen_left(session_id),
            _ => {}
        }
        let has_bracketed_paste = session.modes.has_bracketed_paste();
        if has_bracketed_paste != had_bracketed_paste {
            listener.bracketed_paste_changed(session_id, has_bracketed_paste);
        }
    }

    /// Writes the codes of the Reset terminal action, as if the program had. A program that still runs
    /// keeps its input modes and its screen.
    pub fn reset_terminal_modes(&mut self, session_id: &str, keep_input_modes: bool, now_ms: i64) {
        let Some(session) = self.sessions.get(session_id) else {
            return;
        };
        let leave_alt_screen = !keep_input_modes && session.modes.in_alt_screen;
        let codes = build_terminal_mode_reset(TerminalModeReset {
            keep_input_modes,
            leave_alt_screen,
            cursor: session.screen.reset_cursor(leave_alt_screen),
        });
        self.on_data(session_id, &codes, now_ms);
        if leave_alt_screen && let Some(session) = self.sessions.get_mut(session_id) {
            // The ring still draws the alternate screen, so the next replay has to come from the parsed one.
            session.geometry_changed_at = Some(session.ring.units());
        }
    }

    /// The user typed into the session, or used the mouse in it.
    pub fn note_input(&mut self, session_id: &str, now_ms: i64) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.last_input_at_ms = Some(now_ms);
        }
    }

    fn set_timer(&mut self, due_ms: i64, timer: Timer) {
        self.timers.insert((due_ms, self.next_number), timer);
        self.next_number += 1;
    }

    fn schedule_flush(&mut self, session_id: &str, now_ms: i64, may_be_prompt: bool) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        if session.is_flush_scheduled {
            return;
        }
        session.is_flush_scheduled = true;
        let answers_input = session
            .last_input_at_ms
            .is_some_and(|at| now_ms - at < PROMPT_FLUSH_AFTER_INPUT_MS);
        let is_prompt = may_be_prompt && session.modes.in_alt_screen && answers_input;
        let planned_ms = if is_prompt { 0 } else { FLUSH_INTERVAL_MS };
        let probe = self.listener.flush_probe();
        let session_id = session_id.to_owned();
        self.set_timer(
            now_ms + planned_ms,
            Timer::Flush {
                session_id,
                planned_ms,
                probe,
            },
        );
    }

    /// When [`Self::run_due`] next has something to do.
    #[must_use]
    pub fn next_due(&self) -> Option<i64> {
        self.timers
            .first_key_value()
            .map(|((due_ms, _), _)| *due_ms)
    }

    /// Sends what is due, and returns the waits for a redraw that are over.
    pub fn run_due(&mut self, now_ms: i64) -> Vec<SettleId> {
        let mut settled = Vec::new();
        while let Some(first) = self.timers.first_entry() {
            if first.key().0 > now_ms {
                break;
            }
            match first.remove() {
                Timer::Flush {
                    session_id,
                    planned_ms,
                    probe,
                } => {
                    if let Some(armed_at) = probe {
                        self.listener
                            .flush_timer_ran(&session_id, planned_ms, armed_at);
                    }
                    self.flush(&session_id, now_ms);
                }
                Timer::Poll(settle) => settled.extend(self.poll(settle, now_ms)),
            }
        }
        settled
    }

    fn flush(&mut self, session_id: &str, now_ms: i64) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        session.is_flush_scheduled = false;
        if session.outbox.is_empty() {
            return;
        }
        let batch = if self.listener.has_flush_consumer(session_id) {
            session.outbox.take_front(MAX_UNITS_PER_FLUSH)
        } else {
            session.outbox.take()
        };
        let left = session.outbox.units();
        self.listener
            .flushed(session_id, &batch, session.written - left);
        self.listener.pending_changed(session_id, left);
        if left > 0 {
            self.schedule_flush(session_id, now_ms, false);
        }
    }

    /// The session's terminal has a new size. Returns whether its width changed.
    pub fn on_resize(
        &mut self,
        session_id: &str,
        columns: usize,
        rows: usize,
        now_ms: i64,
    ) -> bool {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return false;
        };
        session.screen.resize(columns, rows);
        if let Some(own) = &mut session.own_screen {
            own.resize(columns, rows);
        }
        let from = (session.columns, session.rows);
        let to = (columns, rows);
        if from == to {
            return false;
        }
        self.listener
            .trace(session_id, OutputTrace::Resize { from, to });
        (session.columns, session.rows) = to;
        let ring_length = session.ring.as_str().len();
        session.pending_repaint = Some(PendingRepaint::after(
            session.pending_repaint,
            now_ms,
            ring_length,
        ));
        if !session.ring.is_empty() {
            session.geometry_changed_at = Some(session.ring.units());
        }
        from.0 != columns
    }

    /// Before a sample that should show the session as redrawn for its last resize. Callers that wait for
    /// the same resize share one wait.
    pub fn wait_for_resize_repaint(&mut self, session_id: &str, now_ms: i64) -> RepaintWait {
        let session = self.sessions.get_mut(session_id);
        let Some((session, repaint)) = session.and_then(|session| {
            let repaint = session.pending_repaint?;
            Some((session, repaint))
        }) else {
            self.trace_settle(session_id, SettleReason::NotArmed, None);
            return RepaintWait::Settled;
        };
        if let Some((stamp_ms, id)) = session.settle
            && stamp_ms == repaint.at_ms
        {
            self.trace_settle(session_id, SettleReason::Joined, None);
            return RepaintWait::Until(id);
        }
        if repaint.is_stale(now_ms) {
            session.pending_repaint = None;
            let detail = SettleDetail {
                elapsed_ms: now_ms - repaint.at_ms,
                columns: session.columns,
                rows: session.rows,
                is_stacked: repaint.is_stacked,
            };
            self.trace_settle(session_id, SettleReason::StaleStamp, Some(detail));
            return RepaintWait::Settled;
        }
        let id = SettleId(self.next_number);
        session.settle = Some((repaint.at_ms, id));
        let settle = Settle {
            id,
            session_id: session_id.to_owned(),
            stamp_ms: repaint.at_ms,
            entered_at_ms: now_ms,
            had_marker: session.ring.as_str().contains(FULL_FRAME_CLEAR),
        };
        self.set_timer(now_ms + POLL_MS, Timer::Poll(settle));
        RepaintWait::Until(id)
    }

    /// Looks whether a wait is over, and looks again later when it is not.
    fn poll(&mut self, settle: Settle, now_ms: i64) -> Option<SettleId> {
        let id = settle.id;
        let Some(session) = self.sessions.get_mut(&settle.session_id) else {
            return Some(id);
        };
        let Some(reason) = settle.check(session, now_ms) else {
            self.set_timer(now_ms + POLL_MS, Timer::Poll(settle));
            return None;
        };
        let detail = SettleDetail {
            elapsed_ms: now_ms - settle.entered_at_ms,
            columns: session.columns,
            rows: session.rows,
            is_stacked: session
                .pending_repaint
                .is_some_and(|repaint| repaint.is_stacked),
        };
        // A resize that came during the wait stays for the next one.
        session.pending_repaint = session
            .pending_repaint
            .filter(|repaint| repaint.at_ms != settle.stamp_ms);
        session.settle = session
            .settle
            .filter(|(stamp_ms, _)| *stamp_ms != settle.stamp_ms);
        self.trace_settle(&settle.session_id, reason, Some(detail));
        Some(id)
    }

    fn trace_settle(
        &mut self,
        session_id: &str,
        reason: SettleReason,
        detail: Option<SettleDetail>,
    ) {
        self.listener
            .trace(session_id, OutputTrace::Settle { reason, detail });
    }

    #[must_use]
    pub fn dimension_state(&self, session_id: &str) -> Option<DimensionState> {
        let session = self.sessions.get(session_id)?;
        Some(DimensionState {
            columns: session.columns,
            rows: session.rows,
            pending_repaint_at_ms: session.pending_repaint.map(|repaint| repaint.at_ms),
            is_repaint_stacked: session
                .pending_repaint
                .is_some_and(|repaint| repaint.is_stacked),
            in_alt_screen: session.modes.in_alt_screen,
            geometry_changed_at: session.geometry_changed_at,
        })
    }

    /// Takes out what waits to be sent, because the replay about to be made has it.
    fn drain(&mut self, session_id: &str) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        let units = session.outbox.units();
        let drained = session.outbox.take();
        if drained.is_empty() {
            return;
        }
        self.listener.pending_changed(session_id, 0);
        self.listener
            .trace(session_id, OutputTrace::ReplayDrain { units });
        if let Err(error) = self.listener.drained(session_id, &drained, session.written) {
            self.listener.drain_failed(error.as_ref());
            tracing::error!(%error, "[pty-buffer] The drain listener failed");
        }
    }

    /// The session's output as it was written, from the agent's first frame on, with its modes in front.
    pub fn scrollback(&mut self, session_id: &str) -> String {
        self.last_written(session_id, self.limits.keep).text
    }

    /// The same, and no more than the last `keep` UTF-16 units of it.
    fn last_written(&mut self, session_id: &str, keep: usize) -> Replay {
        if self.is_silent(session_id) {
            return Replay::default();
        }
        self.drain(session_id);
        let Some(session) = self.sessions.get_mut(session_id) else {
            return Replay::default();
        };
        let ring = session.ring.as_str();
        let start = match session.tui_start {
            TuiStart::At(start) => start,
            TuiStart::Unknown => ring.find(FULL_FRAME_CLEAR).unwrap_or(0),
        };
        session.tui_start = TuiStart::At(start);
        let (output, units) = (
            &ring[start..],
            session.ring.units() - js::length(&ring[..start]),
        );
        let mut replay = String::with_capacity(output.len() + 64);
        if session.modes.in_alt_screen {
            replay.push_str("\x1b[?1049h");
        }
        replay.push_str(&session.modes.restore());
        replay.push_str("\x1b[0m");
        if units > keep {
            replay.push_str(&last_part(output, units, keep));
        } else {
            replay.push_str(output);
        }
        if session.modes.synchronized_open {
            replay.push_str("\x1b[?2026l");
        }
        Replay {
            text: replay,
            is_cut: units > keep && keep < self.limits.keep,
        }
    }

    /// The ring as it is. `own_output_only` leaves out what the session took over.
    #[must_use]
    pub fn raw_scrollback(&self, session_id: &str, own_output_only: bool) -> &str {
        self.sessions.get(session_id).map_or("", |session| {
            let start = if own_output_only {
                session.own_output_start
            } else {
                0
            };
            &session.ring.as_str()[start..]
        })
    }

    #[must_use]
    pub fn carryover_geometry(&self, session_id: &str) -> Option<CarryoverGeometry> {
        self.sessions
            .get(session_id)
            .map(|session| CarryoverGeometry {
                columns: session.columns,
                rows: session.rows,
                geometry_changed_at: session.geometry_changed_at,
            })
    }

    /// The parsed screen, with up to `history` lines above it. An unknown session has an empty one.
    #[must_use]
    pub fn seed_frame(&self, session_id: &str, history: Option<usize>) -> SeedFrame {
        self.sessions
            .get(session_id)
            .map_or_else(SeedFrame::default, |session| SeedFrame {
                frame: session.screen.serialize(history),
                barrier_offset: session.written,
            })
    }

    /// [`Self::replay_for_window`] with all that is kept.
    pub fn replay_snapshot(&mut self, session_id: &str) -> String {
        self.replay_for_window(session_id, true).text
    }

    /// What a window that opens now has to show: the output as it was written, or the parsed screen when
    /// that would draw wrong. Only with `is_whole` is it all that is kept.
    ///
    /// The original's parser runs behind, so there the parsed screen is waited for, up to a second, and what
    /// was written meanwhile is added. Here the screen has always read everything.
    pub fn replay_for_window(&mut self, session_id: &str, is_whole: bool) -> Replay {
        let Some(session) = self.sessions.get(session_id) else {
            return Replay::default();
        };
        if session.ring.is_empty() {
            return Replay::default();
        }
        let source = if session.modes.in_alt_screen {
            SampleSource::AltScreen
        } else if session.geometry_changed_at.is_some() {
            SampleSource::GeometryChange
        } else {
            SampleSource::ByteReplay
        };
        let replay = if source == SampleSource::ByteReplay {
            let keep = if is_whole {
                self.limits.keep
            } else {
                SCROLLBACK_AT_OPENING.min(self.limits.keep)
            };
            self.last_written(session_id, keep)
        } else {
            self.drain(session_id);
            let session = self.sessions.get(session_id);
            let text = session.map_or_else(String::new, |session| {
                session.screen.serialize(None) + &session.modes.restore()
            });
            Replay {
                text,
                is_cut: false,
            }
        };
        let units = js::length(&replay.text);
        self.listener
            .trace(session_id, OutputTrace::ScrollbackSample { source, units });
        replay
    }

    /// The last lines with words in them above the cursor, at most `count`.
    #[must_use]
    pub fn output_peek(&self, session_id: &str, count: usize) -> Vec<String> {
        self.sessions
            .get(session_id)
            .map_or_else(Vec::new, |session| {
                let screen = &session.screen;
                collect_peek_lines(
                    |row| Some(screen.line_at(row)),
                    screen.cursor_row(),
                    count,
                    screen.peek_floor_row(PEEK_SCROLLBACK_LOOKBACK_ROWS),
                )
            })
    }

    #[must_use]
    pub fn screen_rows(&self, session_id: &str) -> Vec<String> {
        self.sessions
            .get(session_id)
            .map_or_else(Vec::new, |session| session.screen.screen_rows())
    }

    /// The session's terminal will leave its program's questions to [`BufferManager::answer`]. It starts empty, so a
    /// session that shows an earlier one's output gets a second screen, which has only its own.
    pub fn will_answer(&mut self, session_id: &str) {
        let Some(session) = self.sessions.get(session_id) else {
            return;
        };
        if session.ring.is_empty() {
            return;
        }
        let own = self.new_screen(session.columns, session.rows);
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.own_screen = Some(own);
        }
    }

    /// What the session's terminal says to a question of its program. See [`Grid::answer`].
    pub fn answer(&mut self, session_id: &str, question: &str) -> Option<String> {
        let session = self.sessions.get_mut(session_id)?;
        let screen = session.own_screen.as_mut().unwrap_or(&mut session.screen);
        screen.answer(question)
    }

    /// A screen for a terminal that is no session.
    pub fn new_screen(&self, columns: usize, rows: usize) -> HeadlessFrame<G> {
        HeadlessFrame::new(&self.new_grid, columns, rows, 0)
    }

    /// Forgets the session, and drops what still waited to be sent. A wait for its redraw ends the next time
    /// it is looked at.
    pub fn remove_session(&mut self, session_id: &str) {
        self.sessions.shift_remove(session_id);
    }

    #[must_use]
    pub fn buffer_stats(&self, session_id: &str) -> Option<BufferStats> {
        self.sessions.get(session_id).map(|session| BufferStats {
            pending: session.outbox.units(),
            scrollback: session.ring.units(),
        })
    }

    /// In the order the sessions started.
    pub fn session_ids(&self) -> impl Iterator<Item = &str> {
        self.sessions.keys().map(String::as_str)
    }

    fn is_silent(&self, session_id: &str) -> bool {
        self.sessions
            .get(session_id)
            .is_none_or(|session| session.ring.is_empty())
    }
}
