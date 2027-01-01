//! `live-session-fate.ts`: what a move does to the session that runs.

use std::fmt;
use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_shared_types::{Project, SessionStatus, Swimlane, Task};
use kangentic_transition_engine::StoredMode;
use kangentic_transition_engine::agent::Agent;
use kangentic_transition_engine::messages::injection_plan::{
    EffortReports, InjectionPlanInput, InjectionRestartReason, PlanModeFacts,
    prepare_injection_plan, resolve_reported_effort,
};
use kangentic_transition_engine::sessions::session_isolation::{
    resolve_force_fresh, resolve_isolated_swimlane_id,
};
use kangentic_transition_engine::spawn::agent_resolver::{
    AgentResolutionInput, resolve_target_agent,
};
use kangentic_transition_engine::spawn::spawn_preamble::SpawnPreambleProjectDefaults;

use crate::app::{Agents, ColumnSlots, Failure, Sessions};
use crate::messages::exit_message_carry::CarryingFate;
use crate::projects::project_repos::ProjectRepos;

/// `LiveSessionFate`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSessionFate {
    /// Another session of the task comes to the front, or a new one starts.
    Switch,
    /// Another agent takes over.
    Handoff {
        target_agent: String,
    },
    Restart(InjectionRestartReason),
    /// The column is full, so the agent waits there.
    Yield,
    Keep,
}

impl LiveSessionFate {
    /// What a message for the agent has to wait for, when the agent is stopped and comes back.
    #[must_use]
    pub const fn carrying(&self) -> Option<CarryingFate> {
        match self {
            Self::Restart(reason) => Some(CarryingFate::Restart(*reason)),
            Self::Yield => Some(CarryingFate::Yield),
            Self::Switch | Self::Handoff { .. } | Self::Keep => None,
        }
    }
}

/// Whether the column runs the session the task has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionChange {
    pub active_isolated_swimlane_id: Option<String>,
    pub target_isolated_swimlane_id: Option<String>,
    pub target_force_fresh: bool,
}

/// `LiveSessionFateFacts`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSessionFateFacts {
    /// `None` when the move has no destination.
    pub sessions: Option<SessionChange>,
    pub target_agent: String,
    pub is_agent_change: bool,
    pub restart_reason: Option<InjectionRestartReason>,
    /// The session runs, and the column has no room for it.
    pub is_held_back: bool,
}

impl LiveSessionFateFacts {
    fn switches_session(&self) -> bool {
        self.sessions.as_ref().is_some_and(|change| {
            change.target_force_fresh
                || change.active_isolated_swimlane_id != change.target_isolated_swimlane_id
        })
    }

    /// `decideLiveSessionFate`
    #[must_use]
    pub fn decide(self) -> LiveSessionFate {
        if self.switches_session() {
            LiveSessionFate::Switch
        } else if self.is_agent_change {
            LiveSessionFate::Handoff {
                target_agent: self.target_agent,
            }
        } else if let Some(reason) = self.restart_reason {
            LiveSessionFate::Restart(reason)
        } else if self.is_held_back {
            LiveSessionFate::Yield
        } else {
            LiveSessionFate::Keep
        }
    }
}

/// A move of a task whose session runs.
#[derive(Clone, Copy)]
pub struct LiveMove<'a> {
    pub project_id: &'a str,
    pub project: Option<&'a Project>,
    pub task: &'a Task,
    pub live_session_id: &'a str,
    /// With the task's profile on it.
    pub to_lane: Option<&'a Swimlane>,
    /// Read only when the session has reported whether it plans.
    pub global_permission_mode: &'a dyn Fn() -> StoredMode,
}

impl fmt::Debug for LiveMove<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveMove")
            .field("live_session_id", &self.live_session_id)
            .finish_non_exhaustive()
    }
}

/// What a move asks of the app to know its effect.
#[derive(Clone)]
pub struct LiveSessionFates {
    pub repos: ProjectRepos,
    pub sessions: Rc<dyn Sessions>,
    pub efforts: Rc<dyn EffortReports>,
    pub slots: Rc<dyn ColumnSlots>,
    pub agents: Rc<dyn Agents>,
    pub timers: Rc<Timers>,
}

impl LiveSessionFates {
    /// `readLiveSessionFate`
    ///
    /// # Errors
    /// When the task's sessions cannot be read.
    pub fn read(&self, live: LiveMove<'_>) -> Result<LiveSessionFate, Failure> {
        let LiveMove { task, to_lane, .. } = live;
        let active = {
            let repos = self.repos.of(Some(live.project_id))?;
            repos.sessions().get_latest_for_task(&task.id)?
        };
        let resolution = resolve_target_agent(&AgentResolutionInput {
            task_agent_override: task.agent_override.as_deref(),
            column_agent: to_lane.and_then(|lane| lane.agent_override.as_deref()),
            task_agent: task.agent.as_deref(),
            project_default_agent: live.project.map(|project| project.default_agent.as_str()),
        });
        let mut facts = LiveSessionFateFacts {
            sessions: to_lane.is_some().then(|| SessionChange {
                active_isolated_swimlane_id: active.and_then(|record| record.isolated_swimlane_id),
                target_isolated_swimlane_id: resolve_isolated_swimlane_id(to_lane)
                    .map(str::to_owned),
                target_force_fresh: resolve_force_fresh(to_lane),
            }),
            target_agent: resolution.agent,
            is_agent_change: resolution.is_handoff,
            restart_reason: None,
            is_held_back: false,
        };
        if !facts.switches_session() && !facts.is_agent_change {
            facts.restart_reason = self.restart_reason(live)?;
            facts.is_held_back = facts.restart_reason.is_none() && self.is_held_back(live);
        }
        Ok(facts.decide())
    }

    fn restart_reason(
        &self,
        live: LiveMove<'_>,
    ) -> Result<Option<InjectionRestartReason>, Failure> {
        let agent_name = live.task.agent.as_deref().filter(|name| !name.is_empty());
        let agent = agent_name.and_then(|name| self.agents.get(name));
        let plan_mode = self.sessions.reported_plan_mode(live.live_session_id);
        let reported_effort = resolve_reported_effort(&*self.efforts, Some(live.live_session_id));
        let plan_mode = plan_mode.map(|reported| PlanModeFacts {
            reported,
            global_permission_mode: (live.global_permission_mode)(),
        });
        let project = live.project.map(|project| SpawnPreambleProjectDefaults {
            default_agent: Some(project.default_agent.clone()),
            default_model: project.default_model.clone(),
            default_effort: project.default_effort.clone(),
        });
        let plan = prepare_injection_plan(&InjectionPlanInput {
            agent: agent.as_deref().map(|agent| agent as &dyn Agent),
            rows: Some(&self.repos.rows(live.project_id)),
            timers: &self.timers,
            task: live.task,
            to_lane: live.to_lane,
            project: project.as_ref(),
            auto_command: None,
            reported_effort: &reported_effort,
            plan_mode: plan_mode.as_ref(),
        })?;
        Ok(plan.and_then(|plan| plan.restart_reason))
    }

    fn is_held_back(&self, live: LiveMove<'_>) -> bool {
        let session = self.sessions.get(live.live_session_id);
        session.is_some_and(|session| session.status == SessionStatus::Running)
            && self.slots.blocks(live.project_id, &live.task.id)
    }
}

impl fmt::Debug for LiveSessionFates {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveSessionFates")
            .finish_non_exhaustive()
    }
}
