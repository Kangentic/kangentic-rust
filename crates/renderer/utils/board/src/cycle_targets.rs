//! The order the keyboard steps through projects and running terminals in.

use std::collections::{HashMap, HashSet};

use indexmap::IndexSet;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{Project, ProjectGroup, Session, SessionStatus};
use serde::Serialize;

/// Which way a step goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleDirection {
    Forward,
    Back,
}

/// A terminal to step to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CycleTarget {
    /// A task's agent.
    Agent {
        project_id: String,
        session_id: String,
        task_id: String,
    },
    /// A Command Terminal.
    Command {
        project_id: String,
        session_id: String,
        slot: String,
    },
}

impl CycleTarget {
    #[must_use]
    pub fn project_id(&self) -> &str {
        match self {
            Self::Agent { project_id, .. } | Self::Command { project_id, .. } => project_id,
        }
    }

    #[must_use]
    pub fn session_id(&self) -> &str {
        match self {
            Self::Agent { session_id, .. } | Self::Command { session_id, .. } => session_id,
        }
    }
}

/// The place one step on, around the end. From no place, or one past the end, a step goes to the first or the
/// last.
#[must_use]
pub fn cycle_index(
    length: usize,
    current: Option<usize>,
    direction: CycleDirection,
) -> Option<usize> {
    let last = length.checked_sub(1)?;
    let current = current.filter(|current| *current < length);
    Some(match (direction, current) {
        (CycleDirection::Forward, Some(current)) if current < last => current + 1,
        (CycleDirection::Forward, _) => 0,
        (CycleDirection::Back, Some(current)) if current > 0 => current - 1,
        (CycleDirection::Back, _) => last,
    })
}

/// The projects in the order the sidebar shows them, then any it does not show.
///
/// `sidebar_order` is `sidebarVisualOrder(groupSidebarProjects(projects, groups))` of the original.
#[must_use]
pub fn project_cycle_order(
    projects: &[Project],
    groups: &[ProjectGroup],
    sidebar_order: impl FnOnce(&[Project], &[ProjectGroup]) -> Vec<Project>,
) -> Vec<Project> {
    let mut order = sidebar_order(projects, groups);
    let listed: HashSet<String> = order.iter().map(|project| project.id.clone()).collect();
    let missing = projects
        .iter()
        .filter(|project| !listed.contains(&project.id));
    order.extend(missing.cloned());
    order
}

/// Every terminal that runs, and what to leave out.
#[derive(Debug, Clone, Copy)]
pub struct TerminalCycleListInput<'a> {
    /// In the order to step through them.
    pub project_ids: &'a [String],
    pub sessions: &'a [Session],
    /// Tasks another window shows.
    pub remote_detail_task_ids: &'a [String],
    /// Projects whose Command Terminal is in a window of its own.
    pub command_terminals_elsewhere: &'a IndexSet<String>,
}

/// The number at the end of a slot's name. A name with none counts as `Number.MAX_SAFE_INTEGER`.
fn slot_number(slot: &str) -> f64 {
    let name = slot.trim_end_matches(|character: char| character.is_ascii_digit());
    slot[name.len()..]
        .parse()
        .unwrap_or(9_007_199_254_740_991.0)
}

/// The terminals to step through: for each project its agents, then its Command Terminals by slot.
#[must_use]
pub fn build_terminal_cycle_list(input: &TerminalCycleListInput<'_>) -> Vec<CycleTarget> {
    let mut list = Vec::new();
    for project_id in input.project_ids {
        let running = || {
            let sessions = input.sessions.iter();
            sessions.filter(|session| {
                session.project_id == *project_id && session.status == SessionStatus::Running
            })
        };
        let agents = running().filter(|session| {
            session.transient != Some(true)
                && !input.remote_detail_task_ids.contains(&session.task_id)
        });
        list.extend(agents.map(|session| CycleTarget::Agent {
            project_id: project_id.clone(),
            session_id: session.id.clone(),
            task_id: session.task_id.clone(),
        }));
        if input.command_terminals_elsewhere.contains(project_id) {
            continue;
        }
        let mut terminals: Vec<(&str, &str)> = running()
            .filter(|session| is_command_terminal_session(*session))
            .filter_map(|session| {
                let slot = session.command_terminal_slot.as_ref()?.as_deref()?;
                (!slot.is_empty()).then_some((slot, session.id.as_str()))
            })
            .collect();
        terminals
            .sort_by(|(first, _), (second, _)| slot_number(first).total_cmp(&slot_number(second)));
        list.extend(
            terminals
                .into_iter()
                .map(|(slot, session_id)| CycleTarget::Command {
                    project_id: project_id.clone(),
                    session_id: session_id.to_owned(),
                    slot: slot.to_owned(),
                }),
        );
    }
    list
}

/// Where a step starts.
#[derive(Debug, Clone, Copy)]
pub struct CycleStepInput<'a> {
    pub list: &'a [CycleTarget],
    pub current_session_id: Option<&'a str>,
    pub current_project_id: Option<&'a str>,
    pub project_ids: &'a [String],
    pub direction: CycleDirection,
}

/// The place in the list to step to. From a terminal that is not in the list, the step goes to the nearest one
/// of the current project or of the projects on that side of it.
#[must_use]
pub fn cycle_step(input: &CycleStepInput<'_>) -> Option<usize> {
    let CycleStepInput {
        list, direction, ..
    } = *input;
    let current = input.current_session_id;
    let place = current.and_then(|id| list.iter().position(|target| target.session_id() == id));
    let ranks: HashMap<&str, usize> = input
        .project_ids
        .iter()
        .enumerate()
        .map(|(rank, id)| (id.as_str(), rank))
        .collect();
    let current_rank = input.current_project_id.and_then(|id| ranks.get(id));
    let (None, Some(current_rank)) = (place, current_rank) else {
        return cycle_index(list.len(), place, direction);
    };
    // A project that is not in the order is past it either way, so it always counts.
    let rank = |target: &CycleTarget| ranks.get(target.project_id());
    let nearest = match direction {
        CycleDirection::Forward => list
            .iter()
            .position(|target| rank(target).is_none_or(|rank| rank >= current_rank)),
        CycleDirection::Back => list
            .iter()
            .rposition(|target| rank(target).is_none_or(|rank| rank <= current_rank)),
    };
    nearest.or_else(|| cycle_index(list.len(), None, direction))
}
