use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use kangentic_shared_types::PermissionMode;

use super::StoredMode;
use crate::js;

/// A session whose agent may show a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnedSession {
    pub session_dir: String,
    /// Whether the agent was started so that it can go on without permission checks.
    pub bypass_available: bool,
}

type ModeResolver = Arc<dyn Fn(&str, &str) -> Result<Option<StoredMode>, String> + Send + Sync>;

/// The sessions whose plans the app may approve. The app has one.
#[derive(Default)]
pub struct PlanApprovalSpawns {
    spawned: Mutex<HashMap<String, SpawnedSession>>,
    continuing_mode: RwLock<Option<ModeResolver>>,
}

impl fmt::Debug for PlanApprovalSpawns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlanApprovalSpawns")
            .field("spawned", &self.spawned)
            .finish_non_exhaustive()
    }
}

impl PlanApprovalSpawns {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets what gives a task's mode after its plan, from its project and its own id.
    pub fn set_mode_resolver(
        &self,
        resolver: impl Fn(&str, &str) -> Result<Option<StoredMode>, String> + Send + Sync + 'static,
    ) {
        let mut slot = self
            .continuing_mode
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *slot = Some(Arc::new(resolver));
    }

    pub fn clear_mode_resolver(&self) {
        *self
            .continuing_mode
            .write()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub fn note(&self, pty_session_id: &str, session: SpawnedSession) {
        self.sessions().insert(pty_session_id.to_owned(), session);
    }

    #[must_use]
    pub fn get(&self, pty_session_id: &str) -> Option<SpawnedSession> {
        self.sessions().get(pty_session_id).cloned()
    }

    pub fn forget(&self, pty_session_id: &str) {
        self.sessions().remove(pty_session_id);
    }

    /// The mode the agent of this task goes on in after its plan. `None` when it cannot be read.
    #[must_use]
    pub fn mode_after_plan(&self, project_id: &str, task_id: &str) -> Option<StoredMode> {
        let resolver = self
            .continuing_mode
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        resolver(project_id, task_id).unwrap_or_else(|error| {
            let task = js::first_units(task_id, 8);
            tracing::warn!(
                "[plan-approval] Could not resolve the plan exit mode for task {task}: {error}"
            );
            None
        })
    }

    /// Whether an agent that starts in plan mode has to be able to go on without permission checks.
    #[must_use]
    pub fn needs_bypass(
        &self,
        permission_mode: Option<&StoredMode>,
        agent_approves_plans: bool,
        project_id: &str,
        task_id: &str,
    ) -> bool {
        permission_mode.is_some_and(|mode| *mode == PermissionMode::Plan)
            && agent_approves_plans
            && self
                .mode_after_plan(project_id, task_id)
                .is_some_and(|mode| mode == PermissionMode::BypassPermissions)
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, SpawnedSession>> {
        self.spawned.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
