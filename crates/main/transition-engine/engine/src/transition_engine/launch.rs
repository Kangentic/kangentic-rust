//! What an agent is launched with: its command's options, and where its first message goes.

use std::rc::Rc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, shell_for_target, to_stored_cli_target,
};
use kangentic_agent_common::agent::cli::npm_shim_target::{NpmShims, is_windows_batch_shim};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::launch::{
    ShimLaunch, resolve_execution_target, resolve_launch_options,
};
use kangentic_agent_launch::plan_approval::SpawnedSession;
use kangentic_config::disk::{DiskError, Syscall};
use kangentic_pty_lifecycle::spawn::typed_launch_input::{TypedLaunchSource, UnreadShimStart};
use kangentic_shared_types::{
    LaunchStartPath, OpeningPromptDelivery, ResumeAccountMatch, Secret, SessionIdCreationOutcome,
    SpawnSessionInput,
};
use tokio_util::sync::CancellationToken;

use super::options::{ResolvedAccount, SpawnCommandOptions};
use super::outside::{LaunchAgent, ResumedConversation};
use super::{AgentStarts, SpawnOverrides, StartError, has_text, throw_if_called_off};
use crate::resume::resume_prompt_delivery::{
    PromptLaunch, fresh_prompt_rides_command_line, prompt_may_be_typed_instead,
    prompt_rides_command_line,
};
use crate::sessions::session_paths::session_output_paths;
use crate::spawn::spawn_preamble::{KeepsModeInput, keeps_session_permission_mode};
use crate::{StoredMode, given};

/// What is settled before a launch is.
#[derive(Clone, Copy)]
pub(super) struct LaunchInput<'a> {
    pub task_id: &'a str,
    pub agent_name: &'a str,
    pub agent: &'a Rc<dyn LaunchAgent>,
    /// Where the agent's CLI was found.
    pub detection_path: &'a str,
    pub cli_target: Option<&'a CliTarget>,
    pub permission_mode: &'a StoredMode,
    pub cwd: &'a str,
    pub can_resume: bool,
    pub pty_session_id: &'a str,
    pub agent_session_id: Option<&'a str>,
    pub prompt: Option<&'a str>,
    /// A message to put under the prompt, when the command line has room for both.
    pub prompt_follow_up: Option<&'a str>,
    pub non_interactive: bool,
    pub overrides: &'a SpawnOverrides,
    /// The mode the session that is taken over from was started in.
    pub retired_permission_mode: Option<&'a str>,
}

impl LaunchInput<'_> {
    fn place(&self) -> Option<&CliPlace> {
        self.cli_target.map(CliTarget::place)
    }
}

/// The launch without the message that was put under the prompt.
struct WithoutFollowUp {
    prompt: String,
    agent_path: String,
    command_prompt: Option<String>,
}

pub(super) struct ResolvedLaunch {
    pub session_dir: String,
    /// Holds what the command is built from.
    pub options: SpawnCommandOptions,
    /// The message is typed once the agent runs.
    pub prompt_kept_off: bool,
    pub prompt: Option<String>,
    pub follow_up_joined: bool,
    without_follow_up: Option<WithoutFollowUp>,
    pub opening_prompt: OpeningPromptDelivery,
    pub input_in_alternate_screen: bool,
    pub resume_account: ResumeAccountMatch,
}

impl ResolvedLaunch {
    /// Cmd or npm's own launcher would not take the message as it is written. So it is typed, or it goes without
    /// what was put under it. Answers whether the command has to be built again.
    fn step_around_unread_shim(
        &mut self,
        may_be_typed_instead: impl Fn(&str, bool) -> bool,
        start: UnreadShimStart,
    ) -> bool {
        let may_be_typed = self.input_in_alternate_screen && !self.options.non_interactive;
        if may_be_typed_instead(self.prompt.as_deref().unwrap_or_default(), may_be_typed) {
            self.options.prompt = None;
            self.prompt_kept_off = true;
            self.opening_prompt = OpeningPromptDelivery::Typed;
            return true;
        }
        if start != UnreadShimStart::Refused {
            return false;
        }
        let Some(alone) = self.without_follow_up.take() else {
            return false;
        };
        self.options.agent_path = alone.agent_path;
        self.options.prompt = alone.command_prompt;
        self.prompt = Some(alone.prompt);
        self.follow_up_joined = false;
        true
    }

    /// The terminal to open. What only a start or only an early start says is left out.
    pub fn session_input(self, session: SessionFacts<'_>) -> SpawnSessionInput {
        let options = self.options;
        let (account_id, account_kind) = match options.account {
            Some(account) => (Some(account.id), Some(account.kind.into())),
            None => (None, None),
        };
        let env = session.prepared.env;
        SpawnSessionInput {
            id: Some(options.pty_session_id),
            task_id: options.task_id,
            project_id: session.project_id.to_owned(),
            command: session.prepared.command,
            cwd: options.cwd,
            start_path: session.start_path,
            opening_prompt: None,
            session_id_creation: Some(session.session_id_creation),
            minted_agent_session_id: Some(session.minted_agent_session_id),
            agent_cli_version: Some(session.cli_version),
            agent_cli_path: Some(Some(options.agent_path)),
            resume_evidence: None,
            env: env.map(|env| {
                env.into_iter()
                    .map(|(name, value)| (name, Secret(value)))
                    .collect()
            }),
            status_output_path: Some(options.status_output_path),
            events_output_path: Some(options.events_output_path),
            resuming: Some(options.resume),
            resumed_by: None,
            transient: None,
            workflow_id: None,
            shell_for: None,
            design_agent_for: None,
            design_agent_last_turn_ms: None,
            process_tag: None,
            command_terminal_slot: None,
            command_terminal_branch: None,
            agent_name: Some(session.agent.name().to_owned()),
            account_id: Some(account_id),
            account_kind: Some(account_kind),
            permission_mode: Some(Some(options.permission_mode)),
            exit_sequence: Some(session.agent.exit_sequence()),
            agent_session_id: Some(options.session_id),
            isolated_swimlane_id: Some(session.isolated_swimlane_id.map(str::to_owned)),
            cols: None,
            rows: None,
            restored_grid: None,
            has_user_input: None,
            shell: Some(options.shell),
            cli_target: Some(
                options
                    .cli_target
                    .map(|target| to_stored_cli_target(target.place())),
            ),
            remote: None,
            seed_idle: None,
            hidden_until_adopted: None,
            input_in_alternate_screen: Some(self.input_in_alternate_screen),
            renderer_from: None,
        }
    }
}

/// What a terminal is opened with besides its launch.
pub(super) struct SessionFacts<'a> {
    pub agent: &'a dyn LaunchAgent,
    pub project_id: &'a str,
    pub prepared: PreparedLaunch,
    pub start_path: LaunchStartPath,
    pub session_id_creation: SessionIdCreationOutcome,
    pub minted_agent_session_id: bool,
    pub cli_version: Option<String>,
    pub isolated_swimlane_id: Option<&'a str>,
}

/// A command that is ready to run.
pub(super) struct PreparedLaunch {
    pub command: String,
    pub env: Option<Environment>,
}

/// `joinFollowUp(prompt, followUp)`
pub(super) fn join_follow_up(prompt: Option<&str>, follow_up: &str) -> String {
    match prompt.filter(|prompt| has_text(Some(prompt))) {
        Some(prompt) => format!("{prompt}\n\n{follow_up}"),
        None => follow_up.to_owned(),
    }
}

impl AgentStarts {
    pub(super) async fn resolve_launch(
        &self,
        input: LaunchInput<'_>,
    ) -> Result<ResolvedLaunch, StartError> {
        let parts = &self.parts;
        let config = (parts.config)()?;
        let platform = parts.disk.platform;
        let project_path = given(config.project_path.as_deref());
        let project_root = project_path.unwrap_or(input.cwd);
        let session_dir =
            platform.join(&[project_root, ".kangentic", "sessions", input.pty_session_id]);
        let output_paths = session_output_paths(platform, &session_dir);
        let bypass_available = parts.holds.plan_approvals.needs_bypass(
            Some(input.permission_mode),
            input.agent.supports_plan_auto_approval(),
            &config.project_id,
            input.task_id,
        );
        let shell = match shell_for_target(input.place()) {
            Some(shell) => shell,
            None => parts.sessions.shell().await?,
        };
        let follow_up = input.prompt_follow_up.filter(|text| has_text(Some(text)));
        let mut prompt = match follow_up {
            Some(follow_up) => Some(join_follow_up(input.prompt, follow_up)),
            None => input.prompt.map(str::to_owned),
        };
        let mut shim = self.shim_launch(&input, &shell, prompt.as_deref()).await;
        let execution_target = resolve_execution_target(
            input.agent_name,
            &config.execution_servers,
            &config.execution,
        )?;
        let launch_options = resolve_launch_options(
            input.agent.name(),
            input.agent.launch_options(),
            &config.launch_options,
        );
        let (account, resume_account) = self.resolve_account(&input).await?;
        let session_start_context = given(input.overrides.session_start_context.as_deref());
        let mut options = SpawnCommandOptions {
            agent_path: shim.agent_path.clone(),
            task_id: input.task_id.to_owned(),
            prompt: shim.prompt.clone(),
            cwd: input.cwd.to_owned(),
            permission_mode: input.permission_mode.clone(),
            project_root: project_path.map(str::to_owned),
            session_id: input.agent_session_id.map(str::to_owned),
            resume: input.can_resume,
            non_interactive: input.non_interactive,
            status_output_path: output_paths.status_output_path,
            events_output_path: output_paths.events_output_path,
            shell: shell.clone(),
            mcp_server_enabled: config.mcp_server_enabled,
            browser_automation_enabled: config.browser_automation_enabled,
            mcp_server_url: parts
                .app
                .caller_url(config.mcp_server_url.as_deref(), input.pty_session_id),
            mcp_server_token: config.mcp_server_token,
            model: input.overrides.model.clone(),
            effort: input.overrides.effort.clone(),
            execution_target,
            launch_options,
            task_process_tag: input.task_id.to_owned(),
            pty_session_id: input.pty_session_id.to_owned(),
            bypass_available,
            keep_session_permission_mode: keeps_session_permission_mode(&KeepsModeInput {
                is_resume: input.can_resume,
                same_column_resume: input.overrides.keep_session_mode,
                adapter_restores: input.agent.restores_permission_mode_on_resume(),
                column_mode: input.permission_mode.clone(),
                last_launched_mode: input.retired_permission_mode.map(str::to_owned),
            }),
            cli_target: input.cli_target.cloned(),
            account,
            session_start_context: session_start_context.map(str::to_owned),
        };

        let input_in_alternate_screen = input.agent.first_prompt_may_be_typed(&options);
        let on_host = input.place().is_some_and(CliPlace::is_ssh);
        let kept_off_line = |text: Option<&str>, shim: &ShimLaunch| {
            let launch = PromptLaunch {
                agent_path: &shim.agent_path,
                shell: &shell,
                launch_strategy: shim.strategy,
                may_be_typed: input_in_alternate_screen && !input.non_interactive,
                on_host,
                platform,
            };
            let rides = |text| {
                let agent: &dyn LaunchAgent = &**input.agent;
                prompt_rides_command_line(
                    &*parts.is_slash_command,
                    agent,
                    text,
                    input.can_resume,
                    &launch,
                )
            };
            text.is_some_and(|text| !rides(text))
        };
        let shown = |prompt: Option<&str>| {
            prompt
                .filter(|text| has_text(Some(text)))
                .map(str::to_owned)
        };
        let mut prompt_text = shown(prompt.as_deref());
        let mut prompt_kept_off = kept_off_line(prompt_text.as_deref(), &shim);
        let mut follow_up_joined = follow_up.is_some();
        let line_platform = if on_host { Platform::Linux } else { platform };
        if follow_up_joined
            && !prompt_kept_off
            && let Some(text) = &prompt_text
            && !fresh_prompt_rides_command_line(text, &shim.agent_path, &shell, line_platform)
        {
            follow_up_joined = false;
            prompt = input.prompt.map(str::to_owned);
            shim = self.shim_launch(&input, &shell, prompt.as_deref()).await;
            options.agent_path.clone_from(&shim.agent_path);
            options.prompt.clone_from(&shim.prompt);
            prompt_text = shown(prompt.as_deref());
            prompt_kept_off = kept_off_line(prompt_text.as_deref(), &shim);
        }
        if prompt_kept_off {
            options.prompt = None;
        }
        let mut without_follow_up = None;
        if follow_up_joined
            && !prompt_kept_off
            && !on_host
            && is_windows_batch_shim(&shim.agent_path)
            && let Some(alone) = shown(input.prompt)
        {
            let launch = self.shim_launch(&input, &shell, Some(&alone)).await;
            without_follow_up = Some(WithoutFollowUp {
                prompt: alone,
                agent_path: launch.agent_path,
                command_prompt: launch.prompt,
            });
        }
        Ok(ResolvedLaunch {
            session_dir,
            options,
            prompt_kept_off,
            prompt,
            follow_up_joined,
            without_follow_up,
            opening_prompt: match prompt_text {
                None => OpeningPromptDelivery::None,
                Some(_) if prompt_kept_off => OpeningPromptDelivery::Typed,
                Some(_) => OpeningPromptDelivery::CommandLine,
            },
            input_in_alternate_screen,
            resume_account,
        })
    }

    async fn shim_launch(
        &self,
        input: &LaunchInput<'_>,
        shell: &str,
        prompt: Option<&str>,
    ) -> ShimLaunch {
        let shims = &self.parts.shims;
        shims
            .resolve(input.detection_path, Some(shell), prompt)
            .await
    }

    /// The login the session runs on, and whether the conversation is of that one. A CLI in another place has
    /// its own login.
    async fn resolve_account(
        &self,
        input: &LaunchInput<'_>,
    ) -> Result<(Option<ResolvedAccount>, ResumeAccountMatch), StartError> {
        let accounts = &self.parts.accounts;
        if input.cli_target.is_some() {
            return Ok((None, accounts.resume_match(None, None)));
        }
        let records = if input.can_resume {
            let rows = &self.parts.rows;
            rows.sessions(|sessions| sessions.list_for_task_newest_first(input.task_id))?
        } else {
            Vec::new()
        };
        let of_conversation =
            accounts.conversation_account(&records, input.agent_session_id, input.can_resume);
        let conversation = of_conversation.as_ref().map(Option::as_deref);
        let resumed = given(input.agent_session_id)
            .filter(|_| input.can_resume)
            .map(|agent_session_id| ResumedConversation {
                agent_session_id,
                cwd: input.cwd,
            });
        let chosen = input.overrides.account_id.as_deref();
        let account = accounts
            .resolve(input.agent_name, chosen, conversation, resumed)
            .await;
        let resume_match = accounts.resume_match(conversation, account.as_ref());
        Ok((account, resume_match))
    }

    /// Builds the command. What it holds is let go when the start fails after that.
    pub(super) async fn prepare_launch(
        &self,
        agent: &Rc<dyn LaunchAgent>,
        launch: &mut ResolvedLaunch,
        signal: &CancellationToken,
    ) -> Result<PreparedLaunch, StartError> {
        let session_dir = launch.session_dir.clone();
        let made = self.parts.disk.ask({
            let session_dir = session_dir.clone();
            move |files| files.create_directories(&session_dir)
        });
        if let Err(source) = made.await {
            let source = DiskError {
                syscall: Syscall::Mkdir,
                path: session_dir.into(),
                target: None,
                source,
            };
            tracing::error!(
                "[spawnAgent] Failed to create session directory: {}: {source}",
                launch.session_dir
            );
            return Err(StartError::SessionDirectory { source });
        }
        // A failure here lets go of nothing, as in the original.
        let command = agent.build_command(&launch.options)?;
        let holds = &self.parts.holds;
        let session_id = launch.options.pty_session_id.clone();
        let spawned = SpawnedSession {
            session_dir,
            bypass_available: launch.options.bypass_available,
        };
        holds.plan_approvals.note(&session_id, spawned);
        let finished = self.finish_command(agent, launch, command, signal);
        if finished.is_err() {
            holds.release(Some(&*agent.parser()), &launch.options.cwd, &session_id);
        }
        finished
    }

    fn finish_command(
        &self,
        agent: &Rc<dyn LaunchAgent>,
        launch: &mut ResolvedLaunch,
        mut command: String,
        signal: &CancellationToken,
    ) -> Result<PreparedLaunch, StartError> {
        let parts = &self.parts;
        let options = &launch.options;
        let own_env = agent.build_env(options)?;
        let env = parts
            .accounts
            .session_env(own_env, options.account.as_ref());
        let shim_start = options.prompt.as_ref().and_then(|_| {
            let platform = parts.disk.platform;
            let source = TypedLaunchSource {
                agent: Some(&*agent.parser()),
                env: env.as_ref(),
                status_output_path: Some(&options.status_output_path),
                events_output_path: Some(&options.events_output_path),
            };
            let on_host = options.place().is_some_and(CliPlace::is_ssh);
            let shims = NpmShims::new(&*parts.disk.files, platform);
            source.unread_shim_start(&command, &options.shell, on_host, platform, &shims)
        });
        let resuming = options.resume;
        let may_be_typed_instead = |prompt: &str, may_be_typed| {
            prompt_may_be_typed_instead(&*parts.is_slash_command, prompt, resuming, may_be_typed)
        };
        if let Some(start) = shim_start
            && launch.step_around_unread_shim(may_be_typed_instead, start)
        {
            command = agent.build_command(&launch.options)?;
        }
        tracing::info!(
            "[spawnAgent] agent={} Command: {}...",
            agent.name(),
            kangentic_shared_domain::js::first_units(&command, 120)
        );
        throw_if_called_off(signal)?;
        Ok(PreparedLaunch { command, env })
    }
}

#[cfg(test)]
mod tests {
    use super::join_follow_up;

    /// A message that follows nothing goes alone, without empty lines before it.
    #[test]
    fn joins_a_follow_up_to_a_prompt_that_says_something() {
        assert_eq!(join_follow_up(Some("Task"), "Then"), "Task\n\nThen");
        assert_eq!(join_follow_up(Some(" \n"), "Then"), "Then");
        assert_eq!(join_follow_up(None, "Then"), "Then");
    }
}
