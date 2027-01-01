//! An agent that starts while its task's worktree is still set up, and the task's start that takes it over.

use std::rc::Rc;
use std::time::Duration;

use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_shared_types::{LaunchStartPath, SessionIdCreationOutcome, SessionStatus, Task};
use tokio_util::sync::CancellationToken;

use super::launch::{LaunchInput, SessionFacts};
use super::outside::AgentStart;
use super::start::NewRecord;
use super::{
    AgentStarts, SpawnCommandOptions, SpawnOutcome, SpawnOverrides, StartError, has_text,
    throw_if_called_off,
};
use crate::StoredMode;
use crate::spawn::early_agent::{
    EARLY_AGENT_INPUT_READY_BUDGET, EarlyAgent, EarlyAgentHandle, launch_key_of,
};
use crate::spawn::spawn_intent::{SpawnIntentOptions, SpawnMode, resolve_spawn_intent};
use crate::spawn::spawn_preamble::resolve_effective_permission_mode;
use crate::{given, short};

/// A task whose agent is to start before its worktree is ready.
#[derive(Clone, Copy)]
pub struct EarlyStart<'a> {
    pub task: &'a Task,
    pub worktree_path: &'a str,
    /// The mode of the task's column.
    pub permission_override: Option<&'a StoredMode>,
    pub agent_name: &'a str,
    pub overrides: &'a SpawnOverrides,
    pub start_path: Option<LaunchStartPath>,
    pub signal: &'a CancellationToken,
}

/// What the task's start brings to an early agent.
pub(super) struct Adoption<'a> {
    pub retire_record_id: Option<&'a str>,
    pub isolated_swimlane_id: Option<&'a str>,
    pub opening_prompt: Option<String>,
    pub unsent_prompt: Option<String>,
    pub signal: &'a CancellationToken,
}

impl AgentStarts {
    /// `Date.now()`
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a moment is a whole number within 2^53"
    )]
    fn now_ms(&self) -> i64 {
        self.parts.timers.now_ms().round() as i64
    }

    /// Takes over the early agent, when this start would launch the same one and it waits for input. Its first
    /// message is typed. `None` when it cannot be taken over.
    pub(super) async fn adopt_early_agent(
        &self,
        handle: &EarlyAgentHandle,
        launch: LaunchInput<'_>,
        adoption: Adoption<'_>,
    ) -> Result<Option<SpawnOutcome>, StartError> {
        let sessions = &self.parts.sessions;
        let early = &handle.agent;
        let session_id = early.session_id.as_str();
        let not_adopted = |reason: &str| {
            let task = short(launch.task_id);
            tracing::info!("[spawnAgent] Early agent for task {task} not adopted: {reason}");
            Ok(None)
        };
        if early.task_id != launch.task_id
            || early.cwd != launch.cwd
            || early.agent_name != launch.agent_name
        {
            return not_adopted("started for another task, folder or agent");
        }
        if !sessions.is_hidden_until_adopted(session_id) {
            return not_adopted("it is no longer running");
        }
        let same_launch = LaunchInput {
            pty_session_id: session_id,
            agent_session_id: early.agent_session_id.as_deref(),
            ..launch
        };
        let options = self.resolve_launch(same_launch).await?.options;
        if launch_key(launch.agent_name, &options)? != early.launch_key {
            return not_adopted("the spawn now launches it differently");
        }
        let budget_ms =
            i64::try_from(EARLY_AGENT_INPUT_READY_BUDGET.as_millis()).unwrap_or(i64::MAX);
        let left_ms = early.launched_at.saturating_add(budget_ms) - self.now_ms();
        let wait = Duration::from_millis(u64::try_from(left_ms).unwrap_or(0));
        let at_input = sessions
            .await_alt_screen(session_id, wait, adoption.signal)
            .await;
        throw_if_called_off(adoption.signal)?;
        if !at_input {
            return not_adopted(
                "it is not at its input box (a screen it shows first, or no fullscreen renderer)",
            );
        }
        if !sessions.adopt(session_id) {
            return not_adopted("it exited before the spawn took it over");
        }
        // Nobody else settles it between the start's look and here.
        let _ = handle.mark_adopted();
        let agent_session_id = sessions
            .agent_session_id(session_id)
            .or_else(|| early.agent_session_id.clone());
        let start_head_sha = self
            .start_head(adoption.isolated_swimlane_id, launch.cwd)
            .await;
        self.commit_session_record(NewRecord {
            task_id: launch.task_id,
            agent_name: launch.agent_name,
            agent: &**launch.agent,
            session_id,
            status: SessionStatus::Running,
            agent_not_run_yet: false,
            retire_record_id: adoption.retire_record_id,
            isolated_swimlane_id: adoption.isolated_swimlane_id,
            agent_session_id,
            command: early.command.clone(),
            cwd: launch.cwd,
            permission_mode: launch.permission_mode,
            prompt: adoption.opening_prompt.as_deref(),
            cli_target: launch.cli_target,
            overrides: launch.overrides,
            start_head_sha,
            account_id: options.account.map(|account| account.id),
            prompt_owed_swimlane_id: None,
        })?;
        let typed_opening = adoption
            .opening_prompt
            .filter(|prompt| has_text(Some(prompt)));
        tracing::info!(
            "[spawnAgent] task={} adopted the agent started during its setup script: agent={} ptySessionId={}, {}",
            short(launch.task_id),
            launch.agent_name,
            short(session_id),
            if typed_opening.is_some() {
                "its opening prompt goes in now"
            } else {
                "with no opening prompt"
            }
        );
        Ok(Some(SpawnOutcome {
            unsent_prompt: adoption.unsent_prompt,
            typed_opening,
            ..SpawnOutcome::default()
        }))
    }

    /// `launchEarlyAgent`: starts the agent of a new conversation unseen, with no message. `None` when the task's
    /// own start is to do it.
    ///
    /// # Errors
    /// When it is called off, or the agent could not be started.
    pub async fn start_early(
        &self,
        early: EarlyStart<'_>,
    ) -> Result<Option<EarlyAgentHandle>, StartError> {
        let parts = &self.parts;
        let config = (parts.config)()?;
        let project_path = config.project_path.as_deref();
        let EarlyStart {
            task,
            worktree_path: cwd,
            agent_name,
            overrides,
            signal,
            ..
        } = early;
        let sessions = &parts.sessions;
        let agent =
            (parts.agents)(agent_name).filter(|agent| agent.tells_if_first_prompt_may_be_typed());
        let Some(agent) = agent else {
            return Ok(None);
        };
        // A host that cannot be asked counts as one, so nothing is started here in its place.
        let on_host = parts.hosts.runs_on_host(project_path, cwd, &*agent).await;
        if on_host.unwrap_or(true)
            || !sessions.has_free_agent_slot()
            || sessions.has_session_for_task(&task.id)
            || sessions.column_blocks(&task.id, &config.project_id)
        {
            return Ok(None);
        }
        let isolated_swimlane_id = overrides.isolated_swimlane_id.as_deref();
        let intent_options = SpawnIntentOptions {
            task_id: &task.id,
            session_type: agent.session_type(),
            isolated_swimlane_id,
            prompt_template: None,
            template_vars: &TemplateVars::new(),
            resume_prompt: None,
            force_fresh: overrides.force_fresh,
        };
        let intent = parts
            .rows
            .sessions(|sessions| resolve_spawn_intent(Some(sessions), &intent_options))?;
        if intent.mode == SpawnMode::Resume {
            return Ok(None);
        }
        let cli_path_override = config
            .cli_path_overrides
            .get(agent_name)
            .and_then(Option::as_deref);
        let detection = agent.detect(cli_path_override).await?;
        throw_if_called_off(signal)?;
        let Some(detected_path) = given(detection.path.as_deref()).filter(|_| detection.found)
        else {
            return Ok(None);
        };
        let cli_target = parts
            .cli_targets
            .resolve_cli_target(Some(detected_path), agent.supports_wsl_cli())
            .await
            .map_err(|error| StartError::Failed(Caught::named("Error", &error.to_string())))?;
        let permission_mode = resolve_effective_permission_mode(
            task.permission_mode.as_ref(),
            early.permission_override,
            &config.permission_mode,
        );
        agent.ensure_trust(cwd, cli_target.as_ref()).await?;
        throw_if_called_off(signal)?;
        let pty_session_id = parts.stamps.new_id();
        let agent_session_id = agent
            .supports_caller_session_id()
            .then(|| parts.stamps.new_id());
        let mut launch = self
            .resolve_launch(LaunchInput {
                task_id: &task.id,
                agent_name,
                agent: &agent,
                detection_path: detected_path,
                cli_target: cli_target.as_ref(),
                permission_mode: &permission_mode,
                cwd,
                can_resume: false,
                pty_session_id: &pty_session_id,
                agent_session_id: agent_session_id.as_deref(),
                prompt: None,
                prompt_follow_up: None,
                non_interactive: false,
                overrides,
                retired_permission_mode: None,
            })
            .await?;
        if !launch.input_in_alternate_screen {
            tracing::info!(
                "[spawnAgent] task={} not started during its setup script: its launch draws no input box in the alternate screen",
                short(&task.id)
            );
            return Ok(None);
        }
        let prepared = self.prepare_launch(&agent, &mut launch, signal).await?;
        let launched_at = self.now_ms();
        let command = prepared.command.clone();
        let launch_key = launch_key(agent_name, &launch.options)?;
        let mut input = launch.session_input(SessionFacts {
            agent: &*agent,
            project_id: &config.project_id,
            prepared,
            start_path: early.start_path.unwrap_or(LaunchStartPath::Board),
            session_id_creation: SessionIdCreationOutcome::NotAsked,
            minted_agent_session_id: agent_session_id.is_some(),
            cli_version: detection.version.clone(),
            isolated_swimlane_id,
        });
        input.seed_idle = Some(true);
        input.hidden_until_adopted = Some(true);
        let request = SpawnRequest {
            input,
            agent: Some(agent.parser()),
        };
        let start = AgentStart {
            request,
            rebuild: None,
        };
        if sessions.spawn(start).await? != SessionStatus::Running {
            return Ok(None);
        }
        sessions.mark_idle(&pty_session_id);
        tracing::info!(
            "[spawnAgent] task={} started {agent_name} during its setup script: ptySessionId={}, its prompt waits for the script",
            short(&task.id),
            short(&pty_session_id)
        );
        let started = EarlyAgent {
            session_id: pty_session_id.clone(),
            task_id: task.id.clone(),
            agent_name: agent_name.to_owned(),
            agent_session_id,
            command,
            cwd: cwd.to_owned(),
            launch_key,
            launched_at,
        };
        let (sessions, task_id) = (Rc::clone(sessions), task.id.clone());
        let teardown = move || {
            let ending = async move {
                sessions.kill(&pty_session_id)?;
                let exited = sessions.await_exit(&pty_session_id);
                sessions.remove(&pty_session_id)?;
                exited.await?;
                tracing::info!(
                    "[spawnAgent] task={} discarded the agent started during its setup script",
                    short(&task_id)
                );
                Ok(())
            };
            Box::pin(ending) as _
        };
        Ok(Some(EarlyAgentHandle::new(started, Box::new(teardown))))
    }
}

/// [`launch_key_of`]. The options always have a JSON form, so it does not fail.
fn launch_key(agent_name: &str, options: &SpawnCommandOptions) -> Result<String, StartError> {
    launch_key_of(agent_name, options)
        .map_err(|error| StartError::Failed(Caught::named("Error", &error.to_string())))
}
