//! What a pane does when its program has another size than its terminal.
//!
//! The main process tells of every size a program takes, also of one that somebody else gave it. A pane that finds
//! its program at another size asks for its own again, but not for ever: two that want different sizes would go on
//! without end.

use kangentic_shared_types::PtyResizeOrigin;
use serde::Serialize;

/// How often a pane asks again for the same pair of sizes.
const MAX_REASSERTS_PER_SIGNATURE: u32 = 2;
/// After this long the count starts over, and a refusal is forgotten.
const REASSERT_BUDGET_WINDOW_MS: f64 = 10_000.0;

/// A size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalGrid {
    pub cols: u32,
    pub rows: u32,
}

/// The size a program took, and who gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtyEcho {
    pub grid: TerminalGrid,
    pub origin: PtyResizeOrigin,
}

/// How often a pane asked again.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReassertAttempts {
    /// The two sizes it was about.
    pub signature: String,
    pub count: u32,
    pub last_scheduled_at: f64,
}

/// Why a pane leaves its program at the size it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EchoSkipReason {
    InSync,
    /// A phone holds the size, or the main process parked the program.
    ForeignHold,
    /// The main process said no a short while ago.
    RefusedHold,
    Parked,
    ReplayInFlight,
    OwnResizePending,
    AttemptCap,
}

impl EchoSkipReason {
    /// Whether the pane looks at the size again once its terminal shows the session.
    #[must_use]
    pub const fn is_deferred_to_replay_settle(self) -> bool {
        matches!(self, Self::ReplayInFlight | Self::Parked)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "action",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ReassertDecision {
    Reassert {
        signature: String,
        next_attempts: ReassertAttempts,
    },
    Skip {
        reason: EchoSkipReason,
        signature: String,
    },
}

/// What a pane knows when it hears of a size.
#[derive(Debug, Clone, Copy)]
pub struct EchoFacts<'attempts> {
    pub echo: PtyEcho,
    /// The size of the pane's terminal.
    pub own: TerminalGrid,
    pub replay_pending: bool,
    pub parked: bool,
    /// Whether the pane is about to send a size.
    pub own_resize_pending: bool,
    pub previous_attempts: Option<&'attempts ReassertAttempts>,
    /// When the main process said no to a size.
    pub last_refusal_at: Option<f64>,
    pub now: f64,
}

/// Whether the pane asks for its own size again.
#[must_use]
pub fn resolve_pty_echo_reassert(facts: EchoFacts<'_>) -> ReassertDecision {
    let EchoFacts { echo, own, now, .. } = facts;
    let signature = format!(
        "{}x{}<-{}x{}",
        echo.grid.cols, echo.grid.rows, own.cols, own.rows
    );
    let is_recent = |at: f64| now - at < REASSERT_BUDGET_WINDOW_MS;
    let attempts = facts
        .previous_attempts
        .filter(|attempts| attempts.signature == signature && is_recent(attempts.last_scheduled_at))
        .map_or(0, |attempts| attempts.count);
    let reason = if echo.grid == own {
        EchoSkipReason::InSync
    } else if matches!(echo.origin, PtyResizeOrigin::Mobile | PtyResizeOrigin::Park) {
        EchoSkipReason::ForeignHold
    } else if facts.last_refusal_at.is_some_and(is_recent) {
        EchoSkipReason::RefusedHold
    } else if facts.parked {
        EchoSkipReason::Parked
    } else if facts.replay_pending {
        EchoSkipReason::ReplayInFlight
    } else if facts.own_resize_pending {
        EchoSkipReason::OwnResizePending
    } else if attempts >= MAX_REASSERTS_PER_SIGNATURE {
        EchoSkipReason::AttemptCap
    } else {
        let next_attempts = ReassertAttempts {
            signature: signature.clone(),
            count: attempts + 1,
            last_scheduled_at: now,
        };
        return ReassertDecision::Reassert {
            signature,
            next_attempts,
        };
    };
    ReassertDecision::Skip { reason, signature }
}
