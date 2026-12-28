//! When a program has redrawn its screen for a new size, so that a sample does not catch it halfway.
//!
//! A full-screen agent starts its redraw with a clear of the whole screen. The wait looks for one written
//! after the resize. A program that never sends one is done when it has been quiet for a while.

use super::Session;

/// No output for this long is quiet.
const QUIESCE_MS: i64 = 50;
/// How long a redraw with no clear in it may take before quiet alone ends the wait.
const MARKERLESS_MIN_WAIT_MS: i64 = 150;
const MAX_WAIT_MS: i64 = 400;
/// A resize this old has long been redrawn.
const STALE_MS: i64 = 2_000;
pub(super) const POLL_MS: i64 = 16;
/// For a terminal that never cleared its screen, which is usually a shell: how long it may stay silent, and
/// how long the wait may take.
const NO_MARKER_SILENT_GRACE_MS: i64 = 50;
const NO_MARKER_MAX_WAIT_MS: i64 = 150;

/// Clears the whole screen. A full-screen agent begins each frame it draws from nothing with it.
pub(super) const FULL_FRAME_CLEAR: &str = "\x1b[2J";

/// Names one wait for a redraw. Several callers can share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SettleId(pub(super) u64);

/// What a caller that wants to sample the screen after a resize has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum RepaintWait {
    /// Sample now.
    Settled,
    /// Sample when `BufferManager::run_due` returns this.
    Until(SettleId),
}

/// Why a wait ended, or never began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettleReason {
    NotArmed,
    Joined,
    StaleStamp,
    NoTuiMarker,
    NoMarkerFirstFrame,
    NoMarkerQuiesce,
    NoMarkerDeadline,
    Marker,
    MarkerAndQuiesce,
    MarkerlessQuiesce,
    Deadline,
}

impl SettleReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotArmed => "not-armed",
            Self::Joined => "joined",
            Self::StaleStamp => "stale-stamp",
            Self::NoTuiMarker => "no-tui-marker",
            Self::NoMarkerFirstFrame => "no-marker-first-frame",
            Self::NoMarkerQuiesce => "no-marker-quiesce",
            Self::NoMarkerDeadline => "no-marker-deadline",
            Self::Marker => "marker",
            Self::MarkerAndQuiesce => "marker-and-quiesce",
            Self::MarkerlessQuiesce => "markerless-quiesce",
            Self::Deadline => "deadline",
        }
    }
}

/// A resize the program has not visibly answered yet.
#[derive(Debug, Clone, Copy)]
pub(super) struct PendingRepaint {
    pub at_ms: i64,
    /// The bytes the ring held then. Only what comes after them can be the redraw.
    pub ring_length: usize,
    /// Another resize was still waiting, so the first redraw may be for that one.
    pub is_stacked: bool,
}

impl PendingRepaint {
    /// The resize that follows this one.
    pub(super) fn after(earlier: Option<Self>, now_ms: i64, ring_length: usize) -> Self {
        Self {
            at_ms: now_ms,
            ring_length,
            is_stacked: earlier.is_some_and(|earlier| now_ms - earlier.at_ms < MAX_WAIT_MS),
        }
    }

    pub(super) const fn is_stale(self, now_ms: i64) -> bool {
        now_ms - self.at_ms > STALE_MS
    }
}

/// One wait, looked at every [`POLL_MS`].
#[derive(Debug)]
pub(super) struct Settle {
    pub id: SettleId,
    pub session_id: String,
    /// When the resize came that this wait is for.
    pub stamp_ms: i64,
    pub entered_at_ms: i64,
    /// The terminal had cleared its whole screen before the wait began.
    pub had_marker: bool,
}

impl Settle {
    /// Why the wait is over, or `None` to look again.
    pub(super) fn check<G>(&self, session: &Session<G>, now_ms: i64) -> Option<SettleReason> {
        let has_redraw = session.pending_repaint.is_some_and(|repaint| {
            !session.modes.synchronized_open
                && session.ring.as_str()[repaint.ring_length..].contains(FULL_FRAME_CLEAR)
        });
        let quiet_since = |stamp_ms: i64| {
            session
                .last_data_at_ms
                .is_some_and(|at| at >= stamp_ms && now_ms - at >= QUIESCE_MS)
        };
        let waited_ms = now_ms - self.entered_at_ms;
        if !self.had_marker {
            let is_silent = session.last_data_at_ms.is_none_or(|at| at < self.stamp_ms);
            return if has_redraw {
                Some(SettleReason::NoMarkerFirstFrame)
            } else if quiet_since(self.stamp_ms) {
                Some(SettleReason::NoMarkerQuiesce)
            } else if is_silent && waited_ms >= NO_MARKER_SILENT_GRACE_MS {
                Some(SettleReason::NoTuiMarker)
            } else if waited_ms >= NO_MARKER_MAX_WAIT_MS {
                Some(SettleReason::NoMarkerDeadline)
            } else {
                None
            };
        }
        let is_stacked = session
            .pending_repaint
            .is_some_and(|repaint| repaint.is_stacked);
        if has_redraw {
            if !is_stacked {
                return Some(SettleReason::Marker);
            }
            if quiet_since(self.stamp_ms) {
                return Some(SettleReason::MarkerAndQuiesce);
            }
        } else {
            // A later resize starts the wait for quiet over, but not the deadline.
            let live_stamp_ms = session
                .pending_repaint
                .map_or(self.stamp_ms, |repaint| repaint.at_ms);
            if now_ms - live_stamp_ms >= MARKERLESS_MIN_WAIT_MS && quiet_since(live_stamp_ms) {
                return Some(SettleReason::MarkerlessQuiesce);
            }
        }
        (waited_ms >= MAX_WAIT_MS).then_some(SettleReason::Deadline)
    }
}
