//! What ends work whose end was never reported (`watchdog.ts`).

use super::EngineOptions;
use super::state::{SessionState, count};

/// What alone holds a session active, so that a missing report of its end would hold it for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    /// Background shells, of which one at least has an id.
    NamedShells,
    /// Background shells without an id.
    AnonymousShells,
    Tools,
    Turn,
    Subagents,
}

/// What a silence is counted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    ShellHoldSince,
    SignalOrPtyOutput,
    /// Not what the terminal prints. An agent that is parked may still redraw its screen.
    Signal,
}

impl Hold {
    /// `findActiveWatchdogHold`
    pub(super) fn of(state: &SessionState) -> Option<Self> {
        if state.permission_pending {
            return None;
        }
        let has_shells = state.holding_shells() > 0;
        let has_tools = state.pending_tool_count > 0;
        let has_subagents = state.subagent_depth > 0;
        match (has_shells, has_tools, has_subagents) {
            (true, false, false) if state.turn_active => None,
            (true, false, false) if state.shells.is_empty() => Some(Self::AnonymousShells),
            (true, false, false) => Some(Self::NamedShells),
            (false, true, false) => Some(Self::Tools),
            (false, false, false) if state.turn_active => Some(Self::Turn),
            (false, false, true) => Some(Self::Subagents),
            _ => None,
        }
    }

    pub(super) const fn is_shells(self) -> bool {
        matches!(self, Self::NamedShells | Self::AnonymousShells)
    }

    pub(super) const fn trigger(self) -> &'static str {
        match self {
            Self::NamedShells | Self::AnonymousShells => "timer:bg-shell-hatch",
            Self::Tools => "timer:stuck-pending-tools",
            Self::Turn => "timer:stale-thinking",
            Self::Subagents => "timer:stuck-subagent",
        }
    }

    /// Whether the session is idle only after the time in which a new event can still change that.
    pub(super) const fn waits_until_stable(self) -> bool {
        !matches!(self, Self::Turn)
    }

    /// `effectiveThreshold`: how long a silence may last.
    pub(super) fn threshold_ms(self, state: &SessionState, options: &EngineOptions) -> f64 {
        match self {
            Self::NamedShells => options.bg_shell_escape_hatch_ms,
            Self::AnonymousShells => options.bg_shell_only_grace_ms,
            Self::Turn if state.turn_forced_by_heartbeat => options.stale_after_heartbeat_forced_ms,
            Self::Turn => options.stale_thinking_timeout_ms,
            Self::Tools | Self::Subagents if state.idle_hint_pending => {
                options.stale_after_idle_hint_ms
            }
            Self::Tools | Self::Subagents => options.bg_shell_escape_hatch_ms,
        }
    }

    const fn anchor(self, state: &SessionState) -> Anchor {
        match self {
            Self::NamedShells | Self::AnonymousShells => Anchor::ShellHoldSince,
            Self::Turn
                if state.idle_hint_pending
                    || state.turn_forced_by_heartbeat
                    || state.retry_failure_pending =>
            {
                Anchor::Signal
            }
            Self::Subagents if state.retry_failure_pending => Anchor::Signal,
            Self::Tools | Self::Turn | Self::Subagents => Anchor::SignalOrPtyOutput,
        }
    }

    /// `watchdogBaseTime`: when the silence began.
    pub(super) fn silent_since(self, state: &SessionState, fallback: f64) -> f64 {
        let since = match self.anchor(state) {
            Anchor::ShellHoldSince => state.shell_hold_since,
            Anchor::Signal => state.last_signal_at,
            Anchor::SignalOrPtyOutput => match (state.last_signal_at, state.last_pty_output_at) {
                (Some(signal), Some(output)) => Some(signal.max(output)),
                (signal, output) => signal.or(output),
            },
        };
        since.unwrap_or(fallback)
    }

    /// Forgets the work, and counts that it had to.
    pub(super) fn reset(self, state: &mut SessionState) {
        match self {
            Self::NamedShells | Self::AnonymousShells => state.drop_holding_shells(),
            Self::Tools => state.drop_pending_tools(),
            Self::Turn => {}
            Self::Subagents => state.release_subagents(),
        }
        if !self.is_shells() {
            state.turn_active = false;
            state.turn_forced_by_heartbeat = false;
        }
        let tally = &mut state.compensation;
        count(match self {
            Self::NamedShells | Self::AnonymousShells => &mut tally.bg_shell_hatch,
            Self::Tools => &mut tally.stuck_pending_tools,
            Self::Turn => &mut tally.stale_thinking,
            Self::Subagents => &mut tally.stuck_subagent,
        });
    }
}
