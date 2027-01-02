//! When a session entered and left plan mode, as its hooks reported it.

use std::collections::{HashMap, VecDeque};

use kangentic_shared_types::{AgentTool, EventType, SessionEvent};
use serde::{Deserialize, Serialize};

/// How many changes are kept for one session.
const MAX_CHANGES_PER_SESSION: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PlanModeChange {
    at_ms: f64,
    plan_mode: bool,
}

/// One trail for all sessions.
#[derive(Debug, Default)]
pub struct PlanModeTrail {
    changes: HashMap<String, VecDeque<PlanModeChange>>,
}

impl PlanModeTrail {
    /// Notes the mode an event reports, when it is another than the last one.
    pub fn note(&mut self, session_id: &str, event: &SessionEvent, at_ms: f64) {
        let Some(plan_mode) = plan_mode_reported_by(event) else {
            return;
        };
        let trail = self.changes.entry(session_id.to_owned()).or_default();
        if trail.back().is_some_and(|last| last.plan_mode == plan_mode) {
            return;
        }
        trail.push_back(PlanModeChange { at_ms, plan_mode });
        if trail.len() > MAX_CHANGES_PER_SESSION {
            trail.pop_front();
        }
    }

    /// The mode the session last reported, or `None` before any report.
    #[must_use]
    pub fn reported_plan_mode(&self, session_id: &str) -> Option<bool> {
        Some(self.changes.get(session_id)?.back()?.plan_mode)
    }

    /// Whether the session had been in plan mode by then, and had left it.
    #[must_use]
    pub fn had_left_plan_mode_by(&self, session_id: &str, at_ms: f64) -> bool {
        let Some(trail) = self.changes.get(session_id) else {
            return false;
        };
        let mut reported_by = trail.iter().filter(|change| change.at_ms <= at_ms).rev();
        reported_by.next().is_some_and(|last| !last.plan_mode)
            && reported_by.any(|change| change.plan_mode)
    }

    pub(crate) fn carried(&self, session_id: &str) -> VecDeque<PlanModeChange> {
        self.changes.get(session_id).cloned().unwrap_or_default()
    }

    pub(crate) fn take_over(&mut self, session_id: &str, carried: VecDeque<PlanModeChange>) {
        self.changes.insert(session_id.to_owned(), carried);
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.changes.remove(session_id);
    }
}

fn plan_mode_reported_by(event: &SessionEvent) -> Option<bool> {
    let left_by_its_tool = event.r#type == EventType::ToolEnd
        && event.tool.as_deref() == Some(AgentTool::ExitPlanMode.as_str());
    event.plan_mode.or(left_by_its_tool.then_some(false))
}
