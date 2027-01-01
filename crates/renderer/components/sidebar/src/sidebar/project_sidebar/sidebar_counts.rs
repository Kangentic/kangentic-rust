//! The numbers a row shows: a project's, or those of all projects of a folded group.

use std::cmp::Reverse;

use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{Session, SessionStatus};
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::sessions::{
    CommandTerminalTone, select_command_terminal_summary, shown_activity_session_id,
};

/// Idle, working, terminals and paused, in that order. A row has room for this many, so only the paused ones are
/// ever left out.
const MAX_ROW_COUNTS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentCounts {
    /// How many wait for the person.
    pub idle: usize,
    pub thinking: usize,
}

/// The running agents of tasks that `includes` takes. Command Terminals have a count of their own.
#[must_use]
pub fn count_running_agents(
    state: &SessionState,
    includes: impl Fn(&Session) -> bool,
) -> AgentCounts {
    let mut counts = AgentCounts::default();
    for session in state.sessions.iter() {
        let is_transient = session.transient == Some(true);
        if session.status != SessionStatus::Running || is_transient || !includes(session) {
            continue;
        }
        let shown = shown_activity_session_id(state, &session.task_id, Some(&session.id));
        let doing = shown.and_then(|id| state.session_activity.get(id)).copied();
        if requires_user_interaction(doing) {
            counts.idle += 1;
        } else {
            counts.thinking += 1;
        }
    }
    counts
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalRollup {
    pub count: usize,
    pub tone: CommandTerminalTone,
    /// The project a click opens: the first with a terminal in the tone the row shows. `None` when there is no
    /// terminal.
    pub project_id: Option<String>,
}

/// The most urgent is the greatest, in the order one project's terminals are ranked in.
const fn urgency(tone: CommandTerminalTone) -> u8 {
    match tone {
        CommandTerminalTone::Rest => 0,
        CommandTerminalTone::Idle => 1,
        CommandTerminalTone::Thinking => 2,
    }
}

/// The Command Terminals of several projects as one count.
#[must_use]
pub fn roll_up_command_terminals(state: &SessionState, project_ids: &[String]) -> TerminalRollup {
    let summaries: Vec<_> = project_ids
        .iter()
        .map(|id| {
            let (sessions, activity) = (&state.sessions, &state.session_activity);
            (
                id,
                select_command_terminal_summary(sessions, activity, Some(id)),
            )
        })
        .filter(|(_, summary)| summary.count > 0)
        .collect();
    // The first of several with the same rank.
    let shown = summaries
        .iter()
        .min_by_key(|(_, summary)| Reverse(urgency(summary.tone)));
    TerminalRollup {
        count: summaries.iter().map(|(_, summary)| summary.count).sum(),
        tone: shown.map_or_else(CommandTerminalTone::default, |(_, summary)| summary.tone),
        project_id: shown.map(|(id, _)| (*id).clone()),
    }
}

/// Whether a row has room for its paused count. Without it the paused tasks are in the tip of the agents' counts.
#[must_use]
pub fn paused_count_fits(agents: AgentCounts, terminal_count: usize) -> bool {
    let others = [agents.idle, agents.thinking, terminal_count];
    others.into_iter().filter(|count| *count > 0).count() < MAX_ROW_COUNTS
}
