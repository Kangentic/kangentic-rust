//! What starts a task's agent, as `kangentic-ipc-task-lifecycle` has it, behind the traits of `launches.rs`.

use std::cell::RefCell;
use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::{AbortSignal, CheckConditions, ConditionsUnchecked};
use kangentic_db_repositories::OwedMessage;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{
    AgentSpawns, AutoSpawnOptions, AutoSpawns, SpawnRequest, resolve_spawn_overrides,
};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{PreflightFailure, SpawnFailureStep};
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::{OwedDelivery, OwedMessages};
use kangentic_ipc_task_lifecycle::tasks::task_profile::load_task_profile;
use kangentic_ipc_task_lifecycle::worktrees::task_git::{EnsureOptions, TaskGit};
use kangentic_shared_types::{
    AutomationTrigger, BoardProfile, LaunchStartPath, Project, Swimlane, Task,
};
use kangentic_transition_engine::transition_engine::{
    GroupColumns, SpawnOutcome, SpawnOverrides, StartOptions,
};

use crate::app::{Failure, defaults_of};
use crate::sessions::launches::{
    AgentLaunches, ConversationStart, EntryStart, OwedToAgents, StartFailures, TaskProject, TokenOf,
};

/// The starts of tasks' agents.
#[derive(Clone)]
pub struct AppLaunches {
    pub spawns: AgentSpawns,
    pub git: TaskGit,
    pub autos: AutoSpawns,
}

impl AgentLaunches for AppLaunches {
    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &Task,
        on_progress: Rc<dyn Fn(&str)>,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (git, project, signal) = (self.git.clone(), project.clone(), signal.clone());
        let task = Rc::new(RefCell::new(task.clone()));
        Box::pin(async move {
            let stop = TokenOf::from(&signal);
            let options = EnsureOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(on_progress),
                project_id: Some(project.id.clone()),
                ..EnsureOptions::default()
            };
            let rows = git.repos.rows(&project.id);
            git.ensure_worktree(&task, &rows, project.path.as_deref(), options)
                .await?;
            Ok(())
        })
    }

    fn profile(&self, project: &TaskProject, task: &Task) -> Option<BoardProfile> {
        let profile_id = task.profile_id.as_deref();
        load_task_profile(
            &*self.spawns.profiles,
            &task.id,
            profile_id,
            project.path.as_deref(),
        )
    }

    fn overrides(
        &self,
        task: &Task,
        lane: Option<&Swimlane>,
        project: Option<&Project>,
    ) -> SpawnOverrides {
        let project = project.map(defaults_of);
        let resolved = resolve_spawn_overrides(task, lane, project.as_ref());
        SpawnOverrides {
            agent: Some(resolved.agent),
            model: resolved.model,
            effort: resolved.effort,
            isolated_swimlane_id: resolved.isolated_swimlane_id,
            force_fresh: resolved.force_fresh,
            ..SpawnOverrides::default()
        }
    }

    fn condition_check(
        &self,
        project: &TaskProject,
        task: &Task,
        lane: &Swimlane,
    ) -> CheckConditions {
        let engine = self.spawns.engines.of(&project.id, project.path.as_deref());
        let (automations, asked) = (engine.automations, Rc::new((task.clone(), lane.clone())));
        Rc::new(move |rows, limits| {
            let (automations, asked) = (automations.clone(), asked.clone());
            Box::pin(async move {
                let (task, lane) = &*asked;
                let columns = GroupColumns {
                    from: None,
                    to: Some(lane),
                };
                let checked = automations
                    .check_rows(task, lane, AutomationTrigger::Enter, &rows, columns, limits)
                    .await?;
                Ok(checked.map_err(|gap| ConditionsUnchecked {
                    reason: gap.reason,
                    call_id: gap.call_id,
                }))
            })
        })
    }

    fn resume_suspended(
        &self,
        start: ConversationStart,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, Failure>> {
        let project = &start.project;
        let starts = self
            .spawns
            .engines
            .of(&project.id, project.path.as_deref())
            .starts;
        Box::pin(async move {
            let stop = TokenOf::from(&start.signal);
            let options = StartOptions {
                permission_override: start.permission_mode.as_ref(),
                resume_prompt: start.resume_prompt.as_deref(),
                agent_override: None,
                handoff_prompt_prefix: None,
                overrides: &start.overrides,
                signal: &stop.token,
            };
            let started = starts.start(&start.task, start.skip_prompt_template, options);
            Ok(started.await?)
        })
    }

    fn enter(&self, start: EntryStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (spawns, project) = (self.spawns.clone(), start.project);
        let request = SpawnRequest {
            from_swimlane_id: start.from_swimlane_id,
            skip_prompt_template: true,
            signal: start.signal,
            start_path: start.start_path,
            continuation_prompt: start.continuation_prompt,
            suppress_auto_command: start.suppress_auto_command,
            resumes_entry: true,
            ..SpawnRequest::new(
                &project.id,
                project.path.as_deref(),
                start.task,
                start.to_lane,
            )
        };
        Box::pin(async move { spawns.spawn(request).await })
    }

    fn start_explicitly(
        &self,
        project_id: &str,
        task: &Task,
        swimlane_id: &str,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (autos, project_id) = (self.autos.clone(), project_id.to_owned());
        let (task_id, title, swimlane_id) =
            (task.id.clone(), task.title.clone(), swimlane_id.to_owned());
        let options = AutoSpawnOptions {
            explicit_start: true,
            start_path: Some(start_path),
        };
        Box::pin(async move {
            autos
                .start(&project_id, &task_id, &title, &swimlane_id, options)
                .await
        })
    }
}

impl StartFailures for AppLaunches {
    fn preflight(
        &self,
        cause: &'static str,
        error: &(dyn Error + 'static),
        agent: Option<&str>,
        start_path: LaunchStartPath,
    ) {
        self.spawns.launches.preflight(PreflightFailure {
            cause,
            error,
            agent,
            start_path,
            already_counted: false,
        });
    }

    fn spawn_blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
        start_path: LaunchStartPath,
    ) -> Result<(), Failure> {
        self.spawns
            .blocked
            .spawn_blocked(task, step, error, Some(project_id), start_path);
        Ok(())
    }
}

impl OwedToAgents for OwedMessages {
    fn owe_while_queued(
        &self,
        project_id: &str,
        session_id: &str,
        swimlane_id: &str,
        messages: &[OwedMessage],
    ) -> Result<(), Failure> {
        Self::owe_while_queued(self, project_id, session_id, swimlane_id, messages).map(drop)
    }

    fn deliver(&self, delivery: OwedDelivery) -> Result<(), Failure> {
        Self::deliver(self, delivery)
    }
}

impl fmt::Debug for AppLaunches {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppLaunches")
            .finish_non_exhaustive()
    }
}
