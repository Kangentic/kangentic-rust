//! The start of a workflow's agent, from the settings to the session.

use std::rc::Rc;

use crate::app::{Database, KeptDatabase};
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, serialize_cli_target, shell_for_target, to_stored_cli_target,
};
use kangentic_agent_launch::launch::{ShimLaunchStrategy, can_be_workflow_agent};
use kangentic_db_repositories::{RepositoryError, WorkflowAgentConversation};
use kangentic_i18n::t;
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    workflow_agent_choice, workflow_agent_prompt_template, workflow_agent_setup_gap,
};
use kangentic_shared_types::{
    ExitSequenceStep, LaunchStartPath, OpeningPromptDelivery, PermissionMode, Secret,
    SessionIdCreationOutcome, SessionStatus, SpawnSessionInput, Workflow, WorkflowAgentStatus,
    WorkflowState,
};

use super::{AgentGrid, ResumedConversation, status};
use crate::agent::agent_app::{
    AccountResume, AgentCommand, AgentFacts, AgentMessage, BuiltCommand, HostFileSync,
    McpConnection, PromptLaunch, SpawnCli,
};
use crate::agent::agent_prompt::WorkflowAgentContinueReason;
use crate::error::{Result, WorkflowError};
use crate::service::home::given;
use crate::workflows::Workflows;

type SharedStart =
    Shared<LocalBoxFuture<'static, std::result::Result<WorkflowAgentStatus, Rc<WorkflowError>>>>;

/// A start that is under way.
pub(super) struct Opening {
    pub(super) home_project_id: String,
    start: SharedStart,
}

pub(super) struct StartRequest {
    pub(super) home_project_id: String,
    pub(super) workflow_id: String,
    pub(super) grid: AgentGrid,
    /// What an agent that Kangentic started again is told.
    pub(super) continuation: Option<String>,
    pub(super) account_id: Option<String>,
    pub(super) session_start_context: Option<String>,
}

impl StartRequest {
    pub(super) fn new(home_project_id: &str, workflow_id: &str, grid: AgentGrid) -> Self {
        Self {
            home_project_id: home_project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            grid,
            continuation: None,
            account_id: None,
            session_start_context: None,
        }
    }
}

/// Why a start ends before there is a session.
enum Stop {
    /// It has an answer all the same: what the agent's pane shows.
    Answer(Box<WorkflowAgentStatus>),
    Failed(WorkflowError),
}

impl From<WorkflowError> for Stop {
    fn from(error: WorkflowError) -> Self {
        Self::Failed(error)
    }
}

impl From<RepositoryError> for Stop {
    fn from(error: RepositoryError) -> Self {
        Self::Failed(error.into())
    }
}

type Step<T> = std::result::Result<T, Stop>;

fn unavailable(reason: String) -> Stop {
    Stop::Answer(Box::new(WorkflowAgentStatus {
        unavailable: Some(reason),
        ..status(None)
    }))
}

fn no_workflow() -> Stop {
    unavailable(t!("This workflow no longer exists."))
}

/// What was settled before anything was written.
struct Plan {
    database: KeptDatabase,
    workflow: Workflow,
    project_root: String,
    agent: String,
    facts: AgentFacts,
    mcp_server: McpConnection,
    cli: SpawnCli,
    grid: AgentGrid,
    has_browser_automation: bool,
    /// Only for the agent they were chosen for.
    model: Option<String>,
    effort: Option<String>,
}

impl Plan {
    const fn target(&self) -> Option<&CliTarget> {
        self.cli.cli_target.as_ref()
    }

    fn place(&self) -> Option<&CliPlace> {
        self.target().map(CliTarget::place)
    }
}

struct Conversation {
    is_resuming: bool,
    /// There was an agent before, and its conversation cannot be resumed.
    starts_over: bool,
    agent_session_id: Option<String>,
    id_creation: SessionIdCreationOutcome,
}

/// A command that is ready to run.
struct ReadyCommand {
    options: AgentCommand,
    line: String,
    env: Option<IndexMap<String, Secret>>,
    prompt: Option<String>,
    /// The prompt, when it is typed in once the agent runs.
    typed: Option<String>,
    may_be_typed: bool,
    is_on_host: bool,
}

impl Workflows {
    /// The start of the workflow's agent that is under way.
    pub(super) fn opening(
        &self,
        workflow_id: &str,
    ) -> Option<LocalBoxFuture<'static, Result<WorkflowAgentStatus>>> {
        let openings = self.agent.openings.borrow();
        let start = openings.get(workflow_id)?.start.clone();
        Some(
            start
                .map(|started| started.map_err(WorkflowError::Shared))
                .boxed_local(),
        )
    }

    /// `startOnce`: a second caller gets the start of the first.
    pub(super) fn start_agent_once(
        self: &Rc<Self>,
        request: StartRequest,
    ) -> LocalBoxFuture<'static, Result<WorkflowAgentStatus>> {
        if let Some(opening) = self.opening(&request.workflow_id) {
            return opening;
        }
        let workflows = self.clone();
        let workflow_id = request.workflow_id.clone();
        let home_project_id = request.home_project_id.clone();
        let start = async move {
            // It lies where it stays before it is reported, because that is how its report is known again.
            let started = workflows.start_agent(&request).await.map_err(Rc::new);
            if let Err(error) = &started {
                workflows.app.reports.report_preflight_failure(error);
            }
            let opening = workflows
                .agent
                .openings
                .borrow_mut()
                .shift_remove(&request.workflow_id);
            drop(opening);
            started
        };
        let start = start.boxed_local().shared();
        self.agent.openings.borrow_mut().insert(
            workflow_id,
            Opening {
                home_project_id,
                start: start.clone(),
            },
        );
        // It goes on when nobody waits for it.
        self.detach(start.clone().map(|_| ()));
        start
            .map(|started| started.map_err(WorkflowError::Shared))
            .boxed_local()
    }

    /// `startWorkflowAgent`: files that were brought from a host are forgotten when nothing starts.
    async fn start_agent(self: &Rc<Self>, request: &StartRequest) -> Result<WorkflowAgentStatus> {
        let mut host_files = None;
        let stop = match self.start_with_host_files(request, &mut host_files).await {
            Ok(status) => return Ok(status),
            Err(stop) => stop,
        };
        if let Some(host_files) = &host_files {
            host_files.abandon();
        }
        match stop {
            Stop::Answer(status) => Ok(*status),
            Stop::Failed(error) => Err(error),
        }
    }

    /// `startWorkflowAgentWithPull`
    async fn start_with_host_files(
        self: &Rc<Self>,
        request: &StartRequest,
        host_files: &mut Option<Box<dyn HostFileSync>>,
    ) -> Step<WorkflowAgentStatus> {
        let app = &self.app;
        let plan = self.plan_start(request).await?;
        let conversation = self.open_conversation(&plan).await?;
        let prompt = self.opening_prompt(request, &plan, &conversation)?;
        let readable = if plan.facts.supports_readable_directories {
            let readable = self.readable_projects(&request.home_project_id, &plan.workflow)?;
            readable.into_iter().map(|readable| readable.path).collect()
        } else {
            Vec::new()
        };
        let shell = match shell_for_target(plan.place()) {
            Some(shell) => shell,
            None => app.sessions.shell().await?,
        };
        let files_folder = self.agent_files_folder(&plan.project_root, &plan.workflow.id);
        app.folders
            .create(&files_folder)
            .map_err(|error| WorkflowError::App(Box::new(error)))?;
        let (agent, root) = (plan.agent.as_str(), plan.project_root.as_str());
        *host_files = app.hosts.pull_files(agent, root, plan.target()).await?;
        app.adapters
            .ensure_trust(agent, root, plan.target())
            .await?;
        let shim = app
            .launch_rules
            .shim(&plan.cli.cli_path, &shell, prompt.as_deref())
            .await;
        let session_id = app.stamps.new_id();
        // Read again after the waits above: the server may have started anew, with another address.
        let mcp_server = app
            .mcp_server
            .connection(&request.home_project_id, &plan.workflow.id)
            .unwrap_or_else(|| plan.mcp_server.clone());
        let account = if plan.target().is_some() {
            None
        } else {
            let resumed_id = conversation.agent_session_id.as_deref();
            let resume = resumed_id.filter(|id| conversation.is_resuming && !id.is_empty());
            let resume = resume.map(|agent_session_id| AccountResume {
                agent_session_id,
                cwd: root,
            });
            let accounts = &app.accounts;
            accounts
                .for_spawn(agent, request.account_id.as_deref(), resume)
                .await
        };
        let options = AgentCommand {
            agent_path: shim.agent_path,
            task_id: plan.workflow.id.clone(),
            prompt: shim.prompt,
            cwd: root.to_owned(),
            permission_mode: PermissionMode::Default,
            project_root: root.to_owned(),
            session_id: conversation.agent_session_id.clone(),
            resume: conversation.is_resuming,
            status_output_path: app.platform.join(&[&files_folder, "status.json"]),
            events_output_path: app.platform.join(&[&files_folder, "activity.json"]),
            shell,
            mcp_server_enabled: true,
            browser_automation_enabled: plan.has_browser_automation,
            mcp_server,
            model: plan.model.clone(),
            effort: plan.effort.clone(),
            read_only: plan.facts.supports_read_only_launch,
            readable_directories: readable,
            pty_session_id: session_id.clone(),
            cli_target: plan.cli.cli_target.clone(),
            account,
            session_start_context: request
                .session_start_context
                .clone()
                .filter(|context| !context.is_empty()),
        };
        let mut command = self.build_agent_command(&plan, options, prompt, shim.strategy)?;
        let release = || app.adapters.release_command_hold(agent, root, &session_id);
        let replaced = match self.finish_agent_command(request, &plan, &mut command) {
            Ok(replaced) => replaced,
            Err(stop) => {
                // With an answer the files go first, and after a failure they go last.
                if matches!(stop, Stop::Answer(_))
                    && let Some(host_files) = host_files.take()
                {
                    host_files.abandon();
                }
                release();
                return Err(stop);
            }
        };
        if let Some(host_files) = host_files
            && let Err(error) = host_files.push(&session_id).await
        {
            release();
            return Err(error.into());
        }
        self.spawn_agent(request, &plan, conversation, command, &replaced)
            .await
    }

    /// Everything that can keep an agent from starting before something is done for it.
    async fn plan_start(&self, request: &StartRequest) -> Step<Plan> {
        let app = &self.app;
        let (home, workflow_id) = (&request.home_project_id, &request.workflow_id);
        let (database, workflow, grid) = {
            let database = self.existing_database(home)?.ok_or_else(no_workflow)?;
            let repository = self.workflows_in(&database);
            let workflow = repository.get_by_id(workflow_id)?.ok_or_else(no_workflow)?;
            if workflow.state == WorkflowState::Done {
                return Err(unavailable(t!(
                    "{workflowTitle} is complete.",
                    workflowTitle = workflow.title.as_str()
                )));
            }
            let mut grid = request.grid;
            if grid.cols.is_none() || grid.rows.is_none() {
                let recorded = repository
                    .get_agent_grid(workflow_id)?
                    .map(|grid| AgentGrid {
                        cols: Some(grid.cols),
                        rows: Some(grid.rows),
                    });
                let known = recorded.or_else(|| self.agent.grid(workflow_id));
                grid = known
                    .filter(|known| known.cols.is_some() && known.rows.is_some())
                    .unwrap_or(grid);
            }
            (database.keep(), workflow, grid)
        };
        let project = app
            .projects
            .get(home)?
            .ok_or_else(|| unavailable(t!("This workflow's project is no longer in Kangentic.")))?;
        let project_root = resolve_project_root(&project.path).to_owned();
        let config = app.settings.effective(&project_root);
        let choice = workflow_agent_choice(config.workflows.as_ref());
        let agents = app.adapters.list(&config.agent.cli_paths).await?;
        let is_complete = workflow_agent_setup_gap(&agents, &choice).is_none();
        let chosen = given(choice.agent.as_ref()).filter(|_| is_complete);
        let Some(chosen) = chosen else {
            return Err(Stop::Answer(Box::new(WorkflowAgentStatus {
                setup_needed: true,
                ..status(None)
            })));
        };
        // A conversation stays with the agent it was held with.
        let recorded = given(workflow.agent_name.as_ref())
            .filter(|_| workflow.agent_session_id.is_some())
            .filter(|agent| {
                let facts = app.adapters.facts(agent);
                facts.is_some_and(|facts| can_be_workflow_agent(facts.workflow_agent))
            });
        let agent = recorded.unwrap_or(chosen).to_owned();
        let Some(facts) = app.adapters.facts(&agent) else {
            return Err(unavailable(t!(
                "Kangentic does not know the agent \"{agentName}\".",
                agentName = agent.as_str()
            )));
        };
        let mcp_server = app.mcp_server.connection(home, workflow_id);
        let Some(mcp_server) = mcp_server.filter(|_| config.mcp_server.enabled) else {
            return Err(unavailable(t!(
                "The workflow agent works through Kangentic's MCP server, which is off. Turn it on in Settings, MCP Server."
            )));
        };
        let cli_path = config
            .agent
            .cli_paths
            .get(&agent)
            .and_then(Option::as_deref);
        let cli = app
            .hosts
            .resolve_cli(&project.path, &project_root, &agent, cli_path)
            .await
            .map_err(|error| unavailable(error.to_string()))?;
        let Some(cli) = cli else {
            return Err(unavailable(t!(
                "Kangentic cannot find {agentName} on this machine.",
                agentName = facts.display_name.as_str()
            )));
        };
        let blocked =
            app.adapters
                .mcp_blocked_reason(&agent, &project_root, cli.cli_target.as_ref());
        if let Some(reason) = blocked.filter(|reason| !reason.is_empty()) {
            return Err(unavailable(reason));
        }
        let choice_applies = agent == chosen;
        Ok(Plan {
            model: choice.model.clone().filter(|_| choice_applies),
            effort: choice.effort.clone().filter(|_| choice_applies),
            has_browser_automation: resolve_browser_automation_config(
                config.browser_automation.as_ref(),
            )
            .enabled,
            database,
            workflow,
            project_root,
            agent,
            facts,
            mcp_server,
            cli,
            grid,
        })
    }

    async fn open_conversation(&self, plan: &Plan) -> Step<Conversation> {
        let workflow = &plan.workflow;
        let is_same_agent = workflow.agent_name.as_ref() == Some(&plan.agent);
        let is_resuming = workflow.agent_session_id.is_some() && is_same_agent;
        let mut conversation = Conversation {
            is_resuming,
            starts_over: !is_resuming && workflow.agent_name.is_some(),
            agent_session_id: None,
            id_creation: SessionIdCreationOutcome::NotAsked,
        };
        let recorded = given(workflow.agent_session_id.as_ref()).filter(|_| is_resuming);
        let abilities = plan.facts.workflow_agent.resume;
        if let Some(recorded) = recorded {
            conversation.agent_session_id = Some(recorded.to_owned());
        } else if abilities.supports_caller_session_id {
            conversation.agent_session_id = Some(self.app.stamps.new_id());
        } else if abilities.creates_session_id {
            let adapters = &self.app.adapters;
            let created = adapters
                .create_session_id(
                    &plan.agent,
                    &plan.cli.cli_path,
                    &plan.project_root,
                    plan.target(),
                )
                .await?;
            conversation.agent_session_id = created.agent_session_id;
            conversation.id_creation = created.session_id_creation;
        }
        Ok(conversation)
    }

    /// What the agent is told first. An agent that goes on with its conversation is told only what Kangentic has
    /// to say, if anything.
    fn opening_prompt(
        &self,
        request: &StartRequest,
        plan: &Plan,
        conversation: &Conversation,
    ) -> Result<Option<String>> {
        if conversation.is_resuming {
            return Ok(request.continuation.clone());
        }
        let config = self.app.settings.global();
        let stored = config.workflows.as_ref();
        let stored = stored.and_then(|workflows| workflows.agent_prompt.as_ref()?.as_deref());
        let template = workflow_agent_prompt_template(stored);
        let reason = if conversation.starts_over {
            WorkflowAgentContinueReason::NotResumed
        } else {
            WorkflowAgentContinueReason::SavedElsewhere
        };
        let (home, workflow) = (&request.home_project_id, &plan.workflow);
        let prompt = self.agent_continue_message(home, workflow, template, reason)?;
        match prompt {
            Some(prompt) => Ok(Some(prompt)),
            None => Ok(Some(self.agent_first_message(home, workflow, template, 0)?)),
        }
    }

    fn build_agent_command(
        &self,
        plan: &Plan,
        mut options: AgentCommand,
        prompt: Option<String>,
        strategy: ShimLaunchStrategy,
    ) -> Result<ReadyCommand> {
        let adapters = &self.app.adapters;
        let may_be_typed = adapters.first_prompt_may_be_typed(&plan.agent, &options);
        let is_on_host = plan.place().is_some_and(CliPlace::is_ssh);
        let typed = prompt.clone().filter(|prompt| {
            !self.app.launch_rules.rides_command_line(PromptLaunch {
                prompt,
                is_resuming: options.resume,
                agent: &plan.agent,
                strategy,
                agent_path: &options.agent_path,
                shell: &options.shell,
                may_be_typed,
                is_on_host,
            })
        });
        if typed.is_some() {
            options.prompt = None;
        }
        Ok(ReadyCommand {
            line: adapters.build_command(&plan.agent, &options)?,
            env: None,
            options,
            prompt,
            typed,
            may_be_typed,
            is_on_host,
        })
    }

    /// The last look before the session: the sessions that the new one takes the place of.
    fn finish_agent_command(
        &self,
        request: &StartRequest,
        plan: &Plan,
        command: &mut ReadyCommand,
    ) -> Step<Vec<String>> {
        let adapters = &self.app.adapters;
        let rules = &self.app.launch_rules;
        let options = &mut command.options;
        command.env = adapters.session_env(&plan.agent, options)?;
        let on_the_line = command
            .prompt
            .as_deref()
            .filter(|_| command.typed.is_none());
        if let Some(prompt) = on_the_line
            && rules.may_be_typed_instead(prompt, options.resume, command.may_be_typed)
            && rules.is_cut_short(BuiltCommand {
                agent: &plan.agent,
                command: &command.line,
                shell: &options.shell,
                env: command.env.as_ref(),
                status_output_path: &options.status_output_path,
                events_output_path: &options.events_output_path,
                is_on_host: command.is_on_host,
            })?
        {
            command.typed.clone_from(&command.prompt);
            options.prompt = None;
            command.line = adapters.build_command(&plan.agent, options)?;
        }
        let workflow_id = &request.workflow_id;
        if !self.is_workflow_open(&request.home_project_id, workflow_id)? {
            return Err(no_workflow());
        }
        let is_restart = request.continuation.is_some() || request.account_id.is_some();
        if is_restart && self.agent.is_paused_by_user(workflow_id) {
            return Err(Stop::Answer(Box::new(status(
                self.agent_session(workflow_id),
            ))));
        }
        let mut sessions = self.app.sessions.list();
        sessions.retain(|session| {
            session.workflow_id.as_ref().and_then(Option::as_ref) == Some(workflow_id)
        });
        Ok(sessions.into_iter().map(|session| session.id).collect())
    }

    /// `workflowStillOpen`
    fn is_workflow_open(&self, home_project_id: &str, workflow_id: &str) -> Result<bool> {
        if self.app.projects.get(home_project_id)?.is_none() {
            return Ok(false);
        }
        let read = || -> Result<Option<Workflow>> {
            let database = self.database(home_project_id)?;
            Ok(self.workflows_in(&database).get_by_id(workflow_id)?)
        };
        Ok(match read() {
            Ok(workflow) => workflow.is_some_and(|workflow| workflow.state != WorkflowState::Done),
            Err(error) => {
                self.report_unless_closed(&error, "agent_db_read");
                false
            }
        })
    }

    async fn spawn_agent(
        &self,
        request: &StartRequest,
        plan: &Plan,
        conversation: Conversation,
        command: ReadyCommand,
        replaced: &[String],
    ) -> Step<WorkflowAgentStatus> {
        let app = &self.app;
        let workflow_id = plan.workflow.id.as_str();
        let Conversation {
            is_resuming,
            starts_over,
            agent_session_id,
            id_creation,
        } = conversation;
        let ReadyCommand {
            options,
            line,
            env,
            prompt,
            typed,
            may_be_typed,
            ..
        } = command;
        let exit_sequence = app.adapters.exit_sequence(&plan.agent);
        let exit_sequence =
            exit_sequence.unwrap_or_else(|| vec![ExitSequenceStep::Keys("\u{3}".to_owned())]);
        let input = SpawnSessionInput {
            id: Some(options.pty_session_id),
            task_id: workflow_id.to_owned(),
            project_id: request.home_project_id.clone(),
            command: line,
            cwd: plan.project_root.clone(),
            remote: plan.cli.remote.clone(),
            start_path: LaunchStartPath::Workflow,
            opening_prompt: Some(match (&prompt, &typed) {
                (None, _) => OpeningPromptDelivery::None,
                (Some(_), None) => OpeningPromptDelivery::CommandLine,
                (Some(_), Some(_)) => OpeningPromptDelivery::Typed,
            }),
            session_id_creation: Some(id_creation),
            agent_cli_version: Some(plan.cli.version.clone()),
            agent_cli_path: Some(Some(options.agent_path)),
            env,
            status_output_path: Some(options.status_output_path),
            events_output_path: Some(options.events_output_path),
            resuming: Some(is_resuming),
            transient: Some(true),
            workflow_id: Some(Some(workflow_id.to_owned())),
            agent_session_id: Some(agent_session_id.clone()),
            agent_name: Some(plan.agent.clone()),
            account_id: Some(options.account.as_ref().map(|account| account.id.clone())),
            account_kind: Some(options.account.map(|account| account.kind)),
            exit_sequence: Some(exit_sequence),
            input_in_alternate_screen: Some(may_be_typed),
            renderer_from: None,
            cols: plan.grid.cols,
            rows: plan.grid.rows,
            shell: Some(options.shell),
            cli_target: Some(plan.place().map(to_stored_cli_target)),
            minted_agent_session_id: None,
            resume_evidence: None,
            resumed_by: None,
            shell_for: None,
            design_agent_for: None,
            design_agent_last_turn_ms: None,
            process_tag: None,
            command_terminal_slot: None,
            command_terminal_branch: None,
            permission_mode: None,
            isolated_swimlane_id: None,
            restored_grid: None,
            has_user_input: None,
            seed_idle: None,
            hidden_until_adopted: None,
        };
        let session = app.sessions.spawn(input).await?;
        self.agent.with(workflow_id, |remembered| {
            remembered.granted = options.readable_directories.into_iter().collect();
            remembered.grid = Some(plan.grid);
        });
        for replaced in replaced.iter().filter(|replaced| **replaced != session.id) {
            self.efforts().forget(replaced);
            self.agent.activity.borrow_mut().remove(replaced);
            self.agent.resumed.borrow_mut().remove(replaced);
        }
        self.efforts()
            .record(&session.id, options.effort.as_deref());
        let is_told_nothing = is_resuming && prompt.as_deref().is_none_or(str::is_empty);
        if is_told_nothing || typed.is_some() {
            app.sessions.mark_idle(&session.id);
        }
        if let Some(message) = typed {
            self.type_opening_message(workflow_id, &session.id, message);
        }
        if is_resuming {
            let resumed = ResumedConversation {
                home_project_id: request.home_project_id.clone(),
                workflow_id: workflow_id.to_owned(),
                grid: plan.grid,
            };
            self.agent
                .resumed
                .borrow_mut()
                .insert(session.id.clone(), resumed);
            self.agent.with(workflow_id, |remembered| {
                remembered.started_over_session_id = None
            });
        } else if starts_over {
            let session_id = Some(session.id.clone());
            self.agent.with(workflow_id, |remembered| {
                remembered.started_over_session_id = session_id;
            });
            self.notify_changed(&request.home_project_id, workflow_id);
        }
        let known_id = agent_session_id.or_else(|| {
            let session = app.sessions.get(&session.id);
            session.and_then(|session| session.agent_session_id)
        });
        let conversation = WorkflowAgentConversation {
            agent_name: plan.agent.clone(),
            agent_session_id: known_id,
            cwd: plan.project_root.clone(),
            cli_target: serialize_cli_target(plan.place()),
        };
        let record = |database: Database| -> Result<()> {
            let repository = self.workflows_in(&database);
            repository.set_agent_conversation(workflow_id, Some(&conversation))?;
            Ok(())
        };
        let recorded = plan.database.again().and_then(record);
        self.honor_pause_pressed_during_start(workflow_id, &session.id)
            .await;
        recorded?;
        Ok(status(Some(
            app.sessions.get(&session.id).unwrap_or(session),
        )))
    }

    fn type_opening_message(&self, workflow_id: &str, session_id: &str, message: String) {
        let message = AgentMessage {
            task_id: workflow_id.to_owned(),
            session_id: session_id.to_owned(),
            message,
        };
        let workflow = js::first_units(workflow_id, 8).to_owned();
        let on_missed = move |reason: &str| {
            tracing::warn!(
                "[workflow-agent] The message for workflow {workflow} was not typed in: {reason}"
            );
        };
        self.app.messages.paste(message, Box::new(on_missed));
    }

    /// `honorPausePressedDuringSpawn`
    async fn honor_pause_pressed_during_start(&self, workflow_id: &str, session_id: &str) {
        if !self.agent.is_paused_by_user(workflow_id) {
            return;
        }
        let Some(started) = self.app.sessions.get(session_id) else {
            return;
        };
        if matches!(
            started.status,
            SessionStatus::Suspended | SessionStatus::Exited
        ) {
            return;
        }
        self.capture_spend(&started);
        if let Err(error) = self.app.sessions.suspend(&started.id).await {
            self.report(&error, "agent_pause_mid_start");
            tracing::error!(
                "[WORKFLOW-AGENT] Could not pause the agent a Pause reached while it started: {error}"
            );
        }
    }
}
