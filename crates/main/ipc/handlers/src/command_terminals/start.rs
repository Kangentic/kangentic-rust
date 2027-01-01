//! `startCommandTerminal`: how a Command Terminal starts, whether a window, a phone or the app itself asks for it.

use std::fmt;
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, is_same_cli_place, shell_for_target, to_stored_cli_target,
};
use kangentic_agent_common::agent::cli::npm_shim_target::NpmShims;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::shared::paths::quote_arg_keeps_newlines;
use kangentic_agent_launch::board_prompts::interpolate_prompt_without_task;
use kangentic_agent_launch::launch::{FreshAgentSessionId, ShimLaunch, ShimLaunchStrategy};
use kangentic_agent_mcp_http::request::caller_url::append_caller_session;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_db_repositories::CommandTerminalHistoryRow;
use kangentic_error_reporting::refusal::{RefusalError, SignInRefusedError};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::PreflightFailure;
use kangentic_ipc_task_lifecycle::app::AgentSessionReport;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::{
    CommandTerminalConversation, held_by_live_session, settle_command_terminal_resume,
};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::TerminalLaunch;
use kangentic_pty_lifecycle::spawn::agent_start_refused::StartRefusal;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_lifecycle::spawn::typed_launch_input::TypedLaunchSource;
use kangentic_pty_sessions::manager::StartError;
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::is_unix_like_shell;
use kangentic_shared_types::{
    AppConfig, DEFAULT_AGENT, LaunchStartPath, OpeningPromptDelivery, Project, Secret, Session,
    SessionIdCreationOutcome, SessionStatus, SpawnSessionInput, SpawnSessionInputRestoredGrid,
    SpawnTransientSessionInput, SpawnTransientSessionResult,
};
use kangentic_transition_engine::resume::resume_prompt_delivery::{
    PromptLaunch, prompt_may_be_typed_instead, prompt_rides_command_line,
};
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, PulledFiles, ResumedConversation, SpawnCommandOptions, StartCli,
};
use tokio_util::sync::CancellationToken;

use super::checkout::{StartBranch, read_checked_out_branch};
use super::slots::SlotReservation;
use super::{
    CliSearch, CommandTerminalError, CommandTerminalStartError, CommandTerminals, TerminalAgent,
};
use crate::app::Failure;
use crate::register_all::detached::detach;
use crate::register_all::messages::link_failure;

/// A start that a window or a phone asks for.
#[derive(Debug, Clone)]
pub struct StartCommandTerminalInput {
    pub asked: SpawnTransientSessionInput,
    /// Nobody is at the desk, because a phone asks. Git may then ask nothing and not take long, and the folder's
    /// branch stays when another agent works there.
    pub unattended: bool,
}

impl std::ops::Deref for StartCommandTerminalInput {
    type Target = SpawnTransientSessionInput;

    fn deref(&self) -> &SpawnTransientSessionInput {
        &self.asked
    }
}

/// What only the app itself gives a start: of a terminal that ran before a restart, or that starts again in its slot.
/// Whoever gives it holds the conversation already. The start lets it go once it has read the conversation.
#[derive(Debug, Clone, Default)]
pub struct CommandTerminalRestoreStart {
    /// The tag the terminal had, so what it left running is still its own.
    pub process_tag: Option<String>,
    /// The size it had last.
    pub grid: Option<SpawnSessionInputRestoredGrid>,
    /// The login to start on, for a terminal that moves to another.
    pub account_id: Option<String>,
    /// What the agent is told, when it was stopped within its turn.
    pub prompt: Option<String>,
    /// What the agent is told as it starts, without a turn.
    pub session_start_context: Option<String>,
    /// The slot, held since before the old agent ended. The start gives it up.
    pub reservation: Option<SlotReservation>,
}

/// What a start has taken, which its end gives back.
#[derive(Default)]
struct Held {
    /// The conversation it goes on with.
    conversation: Option<String>,
    /// The one before it, when that is the one the agent knows.
    predecessor: Option<String>,
    /// The terminal that took the conversations.
    resumed_by: Option<String>,
    host_files: Option<Rc<dyn PulledFiles>>,
    /// The row of a terminal on a host, and its start.
    on_host: Option<(String, TerminalLaunch)>,
}

/// What the parts of a start share.
pub(super) struct Starting<'a> {
    pub project: &'a Project,
    pub input: &'a StartCommandTerminalInput,
    pub restore: Option<&'a CommandTerminalRestoreStart>,
    pub project_root: &'a str,
    pub config: &'a AppConfig,
    /// The conversation it goes on with.
    pub resume: Option<&'a CommandTerminalHistoryRow>,
    pub resume_id: Option<&'a str>,
    /// The message of a saved prompt.
    pub board_prompt: Option<&'a str>,
    pub agent: &'a Rc<dyn TerminalAgent>,
    pub cli: &'a StartCli,
    pub shell: &'a str,
    pub tag: &'a str,
    pub session_id: &'a str,
}

impl Starting<'_> {
    fn place(&self) -> Option<&CliPlace> {
        self.cli.cli_target.as_ref().map(CliTarget::place)
    }

    fn launch_agent(&self) -> &dyn LaunchAgent {
        &**self.agent
    }
}

/// The command of a terminal, and how its first message gets there.
pub(super) struct TerminalCommand {
    pub options: SpawnCommandOptions,
    pub command: String,
    pub env: Option<Environment>,
    /// The message, when it is typed once the agent runs.
    pub typed_opening: Option<String>,
    pub input_in_alternate_screen: bool,
    pub fresh: Option<FreshAgentSessionId>,
}

impl TerminalCommand {
    /// The conversation that was made for the terminal.
    fn created_conversation(&self) -> Option<&str> {
        let created = self.fresh.as_ref()?.agent_session_id.as_deref();
        created.filter(|id| !id.is_empty())
    }
}

fn given(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

/// `commandTerminalStartPath`
fn start_path(
    input: &StartCommandTerminalInput,
    restore: Option<&CommandTerminalRestoreStart>,
) -> LaunchStartPath {
    match restore {
        Some(restore) if given(restore.account_id.as_ref()).is_some() => LaunchStartPath::Resume,
        Some(_) => LaunchStartPath::StartupRecovery,
        None if input.unattended => LaunchStartPath::Phone,
        None => LaunchStartPath::CommandTerminal,
    }
}

/// The original's `RefusalError` and the classes made from it. A host's refusal gets here as the failure of another
/// part, which has only the name.
const REFUSALS: [&str; 9] = [
    RefusalError::NAME,
    SignInRefusedError::NAME,
    "BoardConfigUnreadableError",
    "HostProgramTooOldError",
    "InvalidSshDestinationError",
    "LocalArtifactRefusal",
    "RemoteAgentUnsupportedError",
    "ResumeFailedError",
    "WorktreeNotOursError",
];

/// Whether the start says no in words of its own, which is no failure to report. A shim that the launcher cannot
/// read is a gap of the launcher's.
fn is_expected(error: &Failure) -> bool {
    let refused = error
        .downcast_ref::<StartError>()
        .and_then(StartError::refusal);
    let name = link_failure(&**error).name;
    error.is::<CommandTerminalStartError>()
        || REFUSALS.contains(&&*name)
        || refused.is_some_and(|refused| {
            !matches!(refused.refusal, StartRefusal::BatchShimUnresolved { .. })
        })
}

/// A saved prompt has to arrive as it is written. Some command lines lose its line breaks or its quotes.
fn needs_literal_paste(prompt: &str, strategy: ShimLaunchStrategy, shell: &str) -> bool {
    let loses_line_breaks =
        strategy == ShimLaunchStrategy::FlattenedPrompt || !quote_arg_keeps_newlines(Some(shell));
    (loses_line_breaks && prompt.contains(['\n', '\t']))
        || (!is_unix_like_shell(shell) && prompt.contains('"'))
        || prompt.starts_with('-')
}

impl fmt::Debug for Held {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Held")
            .field("conversation", &self.conversation)
            .field("on_host", &self.on_host)
            .finish_non_exhaustive()
    }
}

impl CommandTerminals {
    /// `startCommandTerminal`: starts the project's agent in the project's folder, in a slot of its own. The project
    /// need not be the one on screen.
    ///
    /// # Errors
    /// [`CommandTerminalStartError`] and `RefusalError` when the answer is no, and whatever else failed. That is
    /// reported here.
    pub async fn start(
        &self,
        input: StartCommandTerminalInput,
        restore: Option<CommandTerminalRestoreStart>,
    ) -> Result<SpawnTransientSessionResult, Failure> {
        let parts = &self.parts;
        let project_id = &input.project_id;
        let Some(project) = parts.repos.projects.get(project_id)? else {
            return Err(CommandTerminalStartError::UnknownProject.into());
        };
        let held_slot = restore
            .as_ref()
            .and_then(|restore| restore.reservation.clone());
        let reservation = match held_slot {
            Some(reservation) => reservation,
            None => self.reserve(&project, given(input.slot.as_ref()))?,
        };
        let mut held = Held::default();
        let restore = restore.as_ref();
        let started = self
            .start_in_slot(&project, &input, restore, &reservation, &mut held)
            .await;
        if let Err(error) = &started {
            if let Some(files) = held.host_files.take() {
                files.abandon();
            }
            if let Some((session_id, _)) = &held.on_host {
                self.settle_failed_on_host(project.clone(), session_id.clone());
            }
            if !is_expected(error) {
                parts.launches.preflight(PreflightFailure {
                    cause: "command_terminal",
                    error: &**error,
                    agent: Some(&project.default_agent),
                    start_path: start_path(&input, restore),
                    already_counted: false,
                });
            }
        }
        reservation.release();
        drop(held.on_host);
        for conversation in [held.conversation, held.predecessor].into_iter().flatten() {
            let resumed_by = held.resumed_by.as_deref();
            parts
                .history
                .settle_resume(project_id, &conversation, resumed_by);
        }
        started
    }

    /// A free slot of the project. The terminals that a host still runs have theirs.
    pub(super) fn reserve(
        &self,
        project: &Project,
        requested: Option<&str>,
    ) -> Result<SlotReservation, Failure> {
        let parts = &self.parts;
        let on_host = if project.remote.as_ref().is_some_and(Option::is_some) {
            parts.remotes.slots(&project.id)?
        } else {
            Default::default()
        };
        let sessions = parts.sessions.list();
        parts
            .slots
            .reserve(&sessions, &project.id, requested, on_host)
    }

    fn settle_failed_on_host(&self, project: Project, session_id: String) {
        let remotes = self.parts.remotes.clone();
        detach(&*self.parts.background, async move {
            remotes.settle_failed(&project, &session_id).await;
        });
    }

    async fn start_in_slot(
        &self,
        project: &Project,
        input: &StartCommandTerminalInput,
        restore: Option<&CommandTerminalRestoreStart>,
        reservation: &SlotReservation,
        held: &mut Held,
    ) -> Result<SpawnTransientSessionResult, Failure> {
        let parts = &self.parts;
        let project_root = resolve_project_root(&project.path);
        let config = parts.settings.effective(project_root);
        let asked_resume = given(input.resume_agent_session_id.as_ref());
        let board_prompt = match &input.board_prompt_id {
            Some(_) if restore.is_some() || asked_resume.is_some() => {
                let text = "A saved prompt can only start a fresh Command Terminal.";
                return Err(RefusalError::new(text).into());
            }
            Some(prompt_id) => {
                let message = parts.prompts.message(&project.path, prompt_id)?;
                Some(interpolate_prompt_without_task(&message))
            }
            None => None,
        };
        let resume = match asked_resume {
            Some(id) => Some(self.conversation_to_resume(&project.id, id).await?),
            None => None,
        };
        if let Some(row) = &resume {
            // A restore holds the conversation already.
            if restore.is_none()
                && !parts
                    .history
                    .claim_resume(&project.id, &row.agent_session_id)?
            {
                return Err(CommandTerminalStartError::ConversationOpen.into());
            }
            held.conversation = Some(row.agent_session_id.clone());
        }
        let agent_name = match &resume {
            Some(row) => row.agent_name.as_str(),
            None if project.default_agent.is_empty() => DEFAULT_AGENT,
            None => project.default_agent.as_str(),
        };
        let agent = parts.agents.get(agent_name);
        let agent = agent.ok_or_else(|| CommandTerminalError::NoAdapter(agent_name.to_owned()))?;
        let search = CliSearch {
            project_path: &project.path,
            cwd: project_root,
            agent: &*agent,
            chosen: config
                .agent
                .cli_paths
                .get(agent_name)
                .and_then(Option::as_deref),
            require_remote: project.remote.as_ref().is_some_and(Option::is_some),
        };
        let Some(cli) = parts.clis.find(search).await? else {
            return Err(AgentCliNotFoundError::new(agent_name, agent.display_name()).into());
        };
        let place = cli.cli_target.as_ref().map(CliTarget::place);
        let resume_id = match &resume {
            // The conversation is where its CLI ran. A CLI in another place cannot find it.
            Some(row) if !is_same_cli_place(row.cli_target.as_deref(), place) => {
                let text = "That conversation ran where the agent's CLI path no longer points.";
                return Err(CommandTerminalStartError::ConversationGone(text).into());
            }
            Some(row) => {
                let id = self.settle_resume_id(&*agent, row, &cli).await;
                if id != row.agent_session_id {
                    if !parts.history.claim_resume(&project.id, &id)? {
                        return Err(CommandTerminalStartError::ConversationOpen.into());
                    }
                    held.predecessor = Some(id.clone());
                }
                Some(id)
            }
            None => None,
        };
        let shell = match shell_for_target(place) {
            Some(shell) => shell,
            None => parts.sessions.shell().await?,
        };
        let tag = restore
            .and_then(|restore| restore.process_tag.clone())
            .unwrap_or_else(|| parts.repos.stamps.new_id());
        let session_id = parts.repos.stamps.new_id();
        let starting = Starting {
            project,
            input,
            restore,
            project_root,
            config: &config,
            resume: resume.as_ref(),
            resume_id: resume_id.as_deref(),
            board_prompt: board_prompt.as_deref(),
            agent: &agent,
            cli: &cli,
            shell: &shell,
            tag: &tag,
            session_id: &session_id,
        };

        let StartBranch {
            branch,
            checkout_error,
            commit,
        } = self.start_branch(&starting).await?;
        let ready = if restore.is_none() && resume.is_none() {
            self.take_ready(&project.id, project_root, commit).await
        } else {
            None
        };
        let starting = match &ready {
            Some(ready) => Starting {
                tag: &ready.tag,
                session_id: &ready.session_id,
                ..starting
            },
            None => starting,
        };
        let opened = async {
            let command = self.prepare_command(&starting, held).await?;
            let created = command.created_conversation().map(str::to_owned);
            let typed_opening = command.typed_opening.clone();
            let session = self
                .spawn(&starting, command, &branch, reservation, held)
                .await?;
            Ok::<_, Failure>((created, typed_opening, session))
        }
        .await;
        if let Some(ready) = ready.as_ref().filter(|_| opened.is_err()) {
            parts.sessions.end_ready_shell(&ready.session_id);
        }
        let (created, typed_opening, session) = opened?;

        // The terminal's row holds the slot from here on. Its message can take long to be typed, and the slot can be
        // free again by then.
        reservation.release();
        held.resumed_by = Some(session.id.clone());
        self.name_and_announce(&starting, &session, created.as_deref());
        if restore.is_none() {
            (parts.feature_used)(AnalyticsFeature::CommandTerminal);
        }
        let mut result = SpawnTransientSessionResult {
            session,
            slot: reservation.slot.clone(),
            branch,
            checkout_error,
            prompt_delivery_error: None,
        };
        if let Some(prompt) = typed_opening {
            self.type_opening(starting.tag, &prompt, &mut result)
                .await?;
        }
        Ok(result)
    }

    /// `resolveResumedConversation`: the conversation, from the project's own history.
    async fn conversation_to_resume(
        &self,
        project_id: &str,
        agent_session_id: &str,
    ) -> Result<CommandTerminalHistoryRow, Failure> {
        let parts = &self.parts;
        if let Some(row) = parts.history.find(project_id, agent_session_id)
            && let Some(agent) = parts.agents.get(&row.agent_name)
            && agent.resumes_by_id()
            && parts.history.conversation_available(&row).await?
        {
            return Ok(row);
        }
        let text = "That conversation can no longer be resumed.";
        Err(CommandTerminalStartError::ConversationGone(text).into())
    }

    /// Stops the background session that the agent's CLI may have moved the conversation into, and answers the id
    /// that goes on with it.
    async fn settle_resume_id(
        &self,
        agent: &dyn TerminalAgent,
        row: &CommandTerminalHistoryRow,
        cli: &StartCli,
    ) -> String {
        let found = || -> LocalBoxFuture<'_, Result<Option<String>, Failure>> {
            Box::pin(ready(Ok(Some(cli.cli_path.clone()))))
        };
        let is_held_live = |id: &str| held_by_live_session(&*self.parts.sessions, id);
        let conversation = CommandTerminalConversation {
            agent,
            agent_session_id: &row.agent_session_id,
            cwd: &row.cwd,
            place: cli.cli_target.as_ref().map(CliTarget::place),
            resolve_cli_path: &found,
            is_held_live: &is_held_live,
            account_id: None,
        };
        settle_command_terminal_resume(&*self.parts.background_stops, &conversation).await
    }

    /// A conversation goes on where the project is. Only a new one fetches, and changes the branch.
    async fn start_branch(&self, starting: &Starting<'_>) -> Result<StartBranch, Failure> {
        let Starting {
            input,
            project_root,
            ..
        } = *starting;
        if starting.resume.is_some() {
            let git = self.parts.git.at(project_root).await?;
            return Ok(StartBranch {
                branch: read_checked_out_branch(&*git).await,
                checkout_error: None,
                commit: None,
            });
        }
        let start = self.check_out_start_branch(project_root, input).await?;
        if let Some(error) = start.checkout_error.as_ref().filter(|_| input.unattended) {
            let project = js::first_units(&input.project_id, 8);
            tracing::info!("[COMMAND_TERMINAL] phone start in {project}: {error}");
        }
        Ok(start)
    }

    /// Builds the terminal's command. What it holds is let go when that fails.
    async fn prepare_command(
        &self,
        starting: &Starting<'_>,
        held: &mut Held,
    ) -> Result<TerminalCommand, Failure> {
        let parts = &self.parts;
        let agent = starting.agent;
        let project_root = starting.project_root;
        let platform = parts.disk.platform;
        let session_dir =
            platform.join(&[project_root, ".kangentic", "sessions", starting.session_id]);
        let files = parts.disk.files.clone();
        let made = session_dir.clone();
        tokio::task::spawn_blocking(move || files.create_directories(&made)).await??;

        let agent_files = agent.remote_files();
        held.host_files = parts
            .hosts
            .pull_files(agent_files, project_root, starting.place())
            .await?;
        agent
            .ensure_trust(project_root, starting.cli.cli_target.as_ref())
            .await?;
        let prompt = starting
            .restore
            .and_then(|restore| restore.prompt.as_deref());
        let shell = Some(starting.shell);
        let launch = parts
            .shims
            .resolve(&starting.cli.cli_path, shell, prompt)
            .await;
        let mut options = self.command_options(starting, &launch, &session_dir).await;
        let input_in_alternate_screen = agent.first_prompt_may_be_typed(&options);
        let mut typed_opening = None;
        if let Some(prompt) = starting.board_prompt
            && self.is_typed(starting, prompt, &launch, input_in_alternate_screen)
        {
            if agent.tells_if_first_prompt_may_be_typed() && !input_in_alternate_screen {
                let text = "This agent cannot receive the prompt safely with its current terminal settings.";
                return Err(RefusalError::new(text).into());
            }
            typed_opening = Some(prompt.to_owned());
            options.prompt = None;
        }
        let fresh = self.fresh_conversation(starting, &options).await;
        let created = fresh
            .as_ref()
            .and_then(|fresh| fresh.agent_session_id.clone());
        if let Some(created) = created.filter(|id| !id.is_empty()) {
            options.session_id = Some(created);
            options.resume = false;
        }

        // A failure here lets go of nothing, as in the original.
        let command = agent.build_terminal_command(&options)?;
        let mut prepared = TerminalCommand {
            options,
            command,
            env: None,
            typed_opening,
            input_in_alternate_screen,
            fresh,
        };
        let mut finished = self
            .finish_command(starting, &mut prepared)
            .map_err(Failure::from);
        if finished.is_ok()
            && let Some(files) = &held.host_files
        {
            finished = files.push(starting.session_id).await.map_err(Failure::from);
        }
        if let Err(error) = finished {
            self.release_command(starting);
            return Err(error);
        }
        Ok(prepared)
    }

    /// `releaseCommandHold`, for a command that no terminal runs.
    fn release_command(&self, starting: &Starting<'_>) {
        let parser = starting.agent.parser();
        let holds = &self.parts.holds;
        holds.release(Some(&*parser), starting.project_root, starting.session_id);
    }

    pub(super) async fn command_options(
        &self,
        starting: &Starting<'_>,
        launch: &ShimLaunch,
        session_dir: &str,
    ) -> SpawnCommandOptions {
        let parts = &self.parts;
        let Starting {
            project,
            restore,
            project_root,
            config,
            resume,
            resume_id,
            ..
        } = *starting;
        let in_session_dir = |name| parts.disk.platform.join(&[session_dir, name]);
        let server = parts.tool_server.connection(&project.id);
        let server_url = server.as_ref().map(|server| server.url.as_str());
        let account = if starting.cli.cli_target.is_some() {
            None
        } else {
            let chosen = restore.and_then(|restore| restore.account_id.as_deref());
            let resumed = resume_id.map(|agent_session_id| ResumedConversation {
                agent_session_id,
                cwd: project_root,
            });
            parts
                .accounts
                .resolve(self.agent_name(starting), chosen, None, resumed)
                .await
        };
        let of_conversation = |of: fn(&CommandTerminalHistoryRow) -> &Option<String>| {
            resume.and_then(|row| of(row).clone())
        };
        SpawnCommandOptions {
            agent_path: launch.agent_path.clone(),
            task_id: starting.tag.to_owned(),
            prompt: starting
                .board_prompt
                .map(str::to_owned)
                .or_else(|| launch.prompt.clone()),
            cwd: project_root.to_owned(),
            permission_mode: config.agent.permission_mode.clone(),
            project_root: Some(project_root.to_owned()),
            session_id: resume_id.map(str::to_owned),
            resume: resume_id.is_some(),
            non_interactive: false,
            status_output_path: in_session_dir("status.json"),
            // Not where a task's agent writes them: `sessionOutputPaths` says `events.jsonl`.
            events_output_path: in_session_dir("activity.json"),
            shell: starting.shell.to_owned(),
            mcp_server_enabled: Some(config.mcp_server.enabled),
            browser_automation_enabled: Some(
                resolve_browser_automation_config(config.browser_automation.as_ref()).enabled,
            ),
            // The server knows by the session in it that this terminal's agent asks.
            mcp_server_url: append_caller_session(server_url, starting.session_id),
            mcp_server_token: server.map(|server| server.token),
            model: of_conversation(|row| &row.model).or_else(|| project.default_model.clone()),
            effort: of_conversation(|row| &row.effort).or_else(|| project.default_effort.clone()),
            execution_target: None,
            launch_options: None,
            // For an agent that takes the variables of the app out of its shells. What the terminal leaves running is
            // known by it.
            task_process_tag: starting.tag.to_owned(),
            pty_session_id: starting.session_id.to_owned(),
            bypass_available: false,
            keep_session_permission_mode: false,
            cli_target: starting.cli.cli_target.clone(),
            account,
            session_start_context: restore
                .and_then(|restore| given(restore.session_start_context.as_ref()))
                .map(str::to_owned),
        }
    }

    /// The name the project or the conversation calls the agent by.
    fn agent_name<'a>(&self, starting: &Starting<'a>) -> &'a str {
        match starting.resume {
            Some(row) => &row.agent_name,
            None if starting.project.default_agent.is_empty() => DEFAULT_AGENT,
            None => &starting.project.default_agent,
        }
    }

    /// Whether the saved prompt cannot be on the command line.
    fn is_typed(
        &self,
        starting: &Starting<'_>,
        prompt: &str,
        launch: &ShimLaunch,
        may_be_typed: bool,
    ) -> bool {
        let shell = starting.shell;
        let parts = &self.parts;
        needs_literal_paste(prompt, launch.strategy, shell)
            || !prompt_rides_command_line(
                &*parts.is_slash_command,
                starting.launch_agent(),
                prompt,
                false,
                &PromptLaunch {
                    agent_path: &launch.agent_path,
                    shell,
                    launch_strategy: launch.strategy,
                    may_be_typed,
                    on_host: starting.cli.remote.is_some(),
                    platform: parts.disk.platform,
                },
            )
    }

    /// A conversation made before the agent starts, for one that never tells its id. An agent on a host is given
    /// one it chose itself, so that the app knows it again after the link was down.
    async fn fresh_conversation(
        &self,
        starting: &Starting<'_>,
        options: &SpawnCommandOptions,
    ) -> Option<FreshAgentSessionId> {
        let agent = starting.agent;
        if starting.resume.is_some()
            || (agent.supports_caller_session_id() && starting.cli.remote.is_none())
        {
            return None;
        }
        let signal = CancellationToken::new();
        let fresh = agent.fresh_session_id(FreshConversation {
            cli_path: &starting.cli.cli_path,
            working_directory: starting.project_root,
            permission_mode: &options.permission_mode,
            non_interactive: None,
            prompt: options.prompt.as_deref(),
            place: starting.place(),
            server: None,
            signal: &signal,
        });
        Some(fresh.await)
    }

    /// The environment, and the prompt off a command line that Windows would cut.
    fn finish_command(
        &self,
        starting: &Starting<'_>,
        prepared: &mut TerminalCommand,
    ) -> Result<(), Caught> {
        let parts = &self.parts;
        let agent = starting.agent;
        let own_env = agent.build_env(&prepared.options)?;
        let account = prepared.options.account.as_ref();
        prepared.env = parts.accounts.session_env(own_env, account);
        let Some(prompt) = starting
            .board_prompt
            .filter(|_| prepared.typed_opening.is_none())
        else {
            return Ok(());
        };
        let may_be_typed = prepared.input_in_alternate_screen;
        if !prompt_may_be_typed_instead(&*parts.is_slash_command, prompt, false, may_be_typed) {
            return Ok(());
        }
        let parser = agent.parser();
        let source = TypedLaunchSource {
            agent: Some(&*parser),
            env: prepared.env.as_ref(),
            status_output_path: Some(&prepared.options.status_output_path),
            events_output_path: Some(&prepared.options.events_output_path),
        };
        let platform = parts.disk.platform;
        let shims = NpmShims::new(&*parts.disk.files, platform);
        let on_host = starting.cli.remote.is_some();
        let command = &prepared.command;
        if source
            .unread_shim_start(command, starting.shell, on_host, platform, &shims)
            .is_some()
        {
            prepared.typed_opening = Some(prompt.to_owned());
            prepared.options.prompt = None;
            prepared.command = agent.build_terminal_command(&prepared.options)?;
        }
        Ok(())
    }

    /// Opens the terminal. One whose shell does not start is ended here, because its window would wait for it.
    async fn spawn(
        &self,
        starting: &Starting<'_>,
        command: TerminalCommand,
        branch: &str,
        reservation: &SlotReservation,
        held: &mut Held,
    ) -> Result<Session, Failure> {
        let parts = &self.parts;
        let input = session_input(starting, command, branch, &reservation.slot);
        if starting.cli.remote.is_some() {
            match parts.remotes.record(&input) {
                Ok(Some(launch)) => held.on_host = Some((starting.session_id.to_owned(), launch)),
                Ok(None) => {}
                Err(error) => {
                    self.release_command(starting);
                    return Err(error);
                }
            }
        }
        let request = SpawnRequest {
            input,
            agent: Some(starting.agent.parser()),
        };
        let session = parts.sessions.spawn(request).await?;
        if session.status == SessionStatus::Exited {
            parts.sessions.end_terminal(&session.id, false);
            let text = if starting.cli.remote.is_some() {
                "The project host could not start the Command Terminal. Check the host connection and shell."
                    .to_owned()
            } else {
                let shell = starting.shell;
                format!(
                    "The terminal's shell \"{shell}\" did not start; check it in Settings > Terminal."
                )
            };
            return Err(CommandTerminalStartError::SpawnFailed(text).into());
        }
        Ok(session)
    }

    /// What the app knows of the terminal before its agent says anything.
    fn name_and_announce(&self, starting: &Starting<'_>, session: &Session, created: Option<&str>) {
        let parts = &self.parts;
        let id = &session.id;
        if let Some(row) = starting.resume {
            // A name that the user gave, or took away, stays the user's. No other name replaces it.
            if row.named_by_user {
                parts.sessions.rename_terminal(id, row.label.as_deref());
            } else if let Some(label) = given(row.label.as_ref()) {
                parts.sessions.set_command_terminal_label(id, label);
            }
        }
        if let Some(agent_session_id) = created {
            parts
                .sessions
                .announce_agent_session_id(AgentSessionReport {
                    session_id: id,
                    task_id: starting.tag,
                    project_id: &starting.project.id,
                    agent_session_id,
                });
        }
        if let Some(row) = starting.resume {
            let [model, effort] = [&row.model, &row.effort].map(Option::as_deref);
            parts.history.record_runtime_settings(id, model, effort);
        }
    }

    /// Types the saved prompt once the agent runs, and answers with the terminal as it is then.
    async fn type_opening(
        &self,
        tag: &str,
        prompt: &str,
        result: &mut SpawnTransientSessionResult,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let session_id = result.session.id.clone();
        let has_started = result.session.status != SessionStatus::Queued
            || parts.openings.queued_started(&session_id).await;
        if !has_started || !parts.openings.deliver(tag, &session_id, prompt).await {
            result.prompt_delivery_error = Some(true);
        }
        let current = parts.sessions.get(&session_id);
        let Some(current) = current.filter(|session| session.status != SessionStatus::Exited)
        else {
            let text = "The Command Terminal closed before its prompt could be confirmed.";
            return Err(RefusalError::new(text).into());
        };
        result.session = current;
        Ok(())
    }
}

/// The terminal to open.
pub(super) fn session_input(
    starting: &Starting<'_>,
    command: TerminalCommand,
    branch: &str,
    slot: &str,
) -> SpawnSessionInput {
    let created = command.created_conversation().map(str::to_owned);
    let Starting {
        input,
        restore,
        resume_id,
        ..
    } = *starting;
    let options = command.options;
    let (account_id, account_kind) = match options.account {
        Some(account) => (Some(account.id), Some(account.kind.into())),
        None => (None, None),
    };
    let opening_prompt = if command.typed_opening.is_some() {
        OpeningPromptDelivery::Typed
    } else if given(options.prompt.as_ref()).is_some() {
        OpeningPromptDelivery::CommandLine
    } else {
        OpeningPromptDelivery::None
    };
    let session_id_creation = command
        .fresh
        .map_or(SessionIdCreationOutcome::NotAsked, |fresh| {
            fresh.session_id_creation
        });
    let secret = |(name, value)| (name, Secret(value));
    SpawnSessionInput {
        id: Some(starting.session_id.to_owned()),
        task_id: starting.tag.to_owned(),
        project_id: input.project_id.clone(),
        command: command.command,
        cwd: options.cwd,
        start_path: start_path(input, restore),
        opening_prompt: Some(opening_prompt),
        session_id_creation: Some(session_id_creation),
        minted_agent_session_id: None,
        agent_cli_version: Some(starting.cli.version.clone()),
        agent_cli_path: Some(Some(options.agent_path)),
        resume_evidence: None,
        env: command.env.map(|env| env.into_iter().map(secret).collect()),
        status_output_path: Some(options.status_output_path),
        events_output_path: Some(options.events_output_path),
        resuming: resume_id.map(|_| true),
        resumed_by: None,
        transient: Some(true),
        workflow_id: None,
        shell_for: None,
        design_agent_for: None,
        design_agent_last_turn_ms: None,
        process_tag: None,
        command_terminal_slot: Some(Some(slot.to_owned())),
        command_terminal_branch: Some(Some(branch.to_owned())),
        agent_name: Some(starting.agent.name().to_owned()),
        account_id: Some(account_id),
        account_kind: Some(account_kind),
        permission_mode: Some(Some(options.permission_mode)),
        exit_sequence: Some(starting.agent.exit_sequence()),
        agent_session_id: resume_id.map(str::to_owned).or(created).map(Some),
        isolated_swimlane_id: None,
        cols: input.cols,
        rows: input.rows,
        restored_grid: restore.and_then(|restore| restore.grid),
        has_user_input: (resume_id.is_some() || starting.board_prompt.is_some()).then_some(true),
        shell: Some(options.shell),
        cli_target: Some(
            options
                .cli_target
                .map(|target| to_stored_cli_target(target.place())),
        ),
        remote: starting.cli.remote.clone(),
        seed_idle: None,
        hidden_until_adopted: None,
        input_in_alternate_screen: Some(command.input_in_alternate_screen),
        renderer_from: None,
    }
}
