//! Starts one Design agent, up to the moment it can take a message.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, shell_for_target, to_stored_cli_target,
};
use kangentic_agent_launch::launch::{
    CreateSessionRequest, FreshAgentSessionId, FreshLaunch, FreshSessionAgent, SessionIdRead,
    resolve_fresh_agent_session_id,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_content::artifacts::design_agent_choice::{
    design_agent_choice, design_agent_permission,
};
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_types::{
    ExitSequenceStep, LaunchStartPath, OpeningPromptDelivery, OrUnknown, PermissionMode, Project,
    ResolvedExecutionTarget, SessionIdCreationOutcome, SessionStatus, SpawnSessionInput,
    SwimlaneRole, Task,
};
use uuid::Uuid;

use super::{
    Abort, DesignAgents, EXITED_AS_IT_STARTED, START_WAITS_ON_YOU, TaskRow, refused, short,
};
use crate::artifacts::design_agent_conversation::{DesignAgentConversation, report_warning};
use crate::artifacts::design_agent_prompt::DESIGN_AGENT_PROMPT;
use crate::artifacts::design_agent_resume_report::{
    DesignAgentResumeCause, DesignAgentResumeRejected,
};
use crate::artifacts::drawing_folder::drawing_folder_for;
use crate::artifacts::outside::{
    CliQuestion, CommandConversation, DesignAdapter, DesignCommand, HostFiles, ResumedOnAccount,
    SpawnCli, ToolServer,
};
use crate::lock;
use kangentic_app_traits::PartError;

/// Why a launch did not end in an agent.
enum LaunchError {
    /// The agent could not go on in its conversation: `ResumeFailedError`.
    ResumeFailed(DesignAgentResumeRejected),
    Failed(PartError),
}

impl From<PartError> for LaunchError {
    fn from(error: PartError) -> Self {
        Self::Failed(error)
    }
}

/// An adapter, as the one that names a new conversation.
struct Naming(Arc<dyn DesignAdapter>);

impl FreshSessionAgent for Naming {
    type Failure = PartError;

    fn supports_caller_session_id(&self) -> bool {
        self.0.conversation_resume().supports_caller_session_id
    }

    fn can_create_session_id(&self) -> bool {
        self.0.conversation_resume().creates_session_id
    }

    fn reports_launch_session_id(&self, launch: &FreshLaunch) -> bool {
        self.0.reports_launch_session_id(launch)
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<PartError> {
        self.0.create_session_id(request)
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.0.abandon_fresh_session(session_id, server);
    }
}

/// Everything about a launch that is settled before anything is written for it.
struct Plan {
    project_id: String,
    project: Project,
    task: Task,
    adapter: Arc<dyn DesignAdapter>,
    cli: SpawnCli,
    cwd: String,
    shell: String,
    permission_mode: OrUnknown<PermissionMode>,
    model: Option<String>,
    effort: Option<String>,
    browser_automation_enabled: bool,
    tool_server: ToolServer,
    resumed: Option<DesignAgentConversation>,
    session_id: String,
    session_folder: String,
}

/// What a launch that fails has to undo.
#[derive(Default)]
struct Undo {
    host_files: Option<Box<dyn HostFiles>>,
    was_spawned: bool,
}

impl DesignAgents {
    /// `startDesignAgent(context, projectId, taskId, signal)`: a conversation that is gone is dropped for a new
    /// one, once.
    pub(super) async fn start(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
        abort: &Abort,
    ) -> Result<String, PartError> {
        let rejected = match self.launch(project_id, task_id, abort, false).await {
            Ok(session_id) => return Ok(session_id),
            Err(LaunchError::Failed(error)) => return Err(error),
            Err(LaunchError::ResumeFailed(rejected)) => rejected,
        };
        let task = short(task_id);
        tracing::warn!(
            "[DESIGN-AGENT] Resume for task {task} found no conversation; starting a new one."
        );
        self.parts.resume_reports.report(&rejected);
        self.parts.conversations.store(project_id, task_id, None);
        let launched = self.launch(project_id, task_id, abort, true).await;
        launched.map_err(|error| match error {
            LaunchError::Failed(error) => error,
            // A new conversation is no resume.
            LaunchError::ResumeFailed(_) => refused(EXITED_AS_IT_STARTED),
        })
    }

    /// `launchDesignAgent(..)`
    async fn launch(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
        abort: &Abort,
        is_fresh: bool,
    ) -> Result<String, LaunchError> {
        let plan = self.plan(project_id, task_id, abort, is_fresh).await?;
        let (files, folder) = (Arc::clone(&self.parts.files), plan.session_folder.clone());
        let made = tokio::task::spawn_blocking(move || files.create_directories(&folder));
        made.await
            .unwrap_or_else(|error| Err(std::io::Error::other(error)))
            .map_err(|error| PartError::of_call(&error, "mkdir"))?;
        let mut undo = Undo::default();
        let launched = self.run(&plan, abort, &mut undo).await;
        if launched.is_err() {
            if let Some(host_files) = &undo.host_files {
                host_files.abandon();
            }
            if !undo.was_spawned {
                self.remove_session_folder(plan.session_folder).await;
            }
        }
        launched
    }

    async fn plan(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
        abort: &Abort,
        is_fresh: bool,
    ) -> Result<Plan, PartError> {
        let parts = &self.parts;
        let project = parts.projects.get(project_id)?;
        let project = project.ok_or_else(|| refused("That project is no longer open."))?;
        let row = self.task_row(project_id, task_id)?;
        let TaskRow { task, role } = row.ok_or_else(|| refused("That task is gone."))?;
        let closed_lane = match role {
            Some(SwimlaneRole::Done) => {
                Some("The Design agent does not run in Done. Move the task out of Done first.")
            }
            Some(SwimlaneRole::Todo) => {
                Some("The Design agent does not run in To Do. Move the task out of To Do first.")
            }
            None => None,
        };
        if let Some(refusal) = closed_lane {
            return Err(refused(refusal));
        }
        for stale in self.sessions_of(task_id) {
            self.end_session(&stale.id).await?;
        }
        let ending = lock(&self.state).ending.get(task_id).cloned();
        if let Some(mut ending) = ending {
            let exited = async move {
                // One that broke off has nothing left to wait for.
                let _ = ending.wait_for(|&has_exited| has_exited).await;
            };
            abort.until_ended(exited).await?;
        }
        // Whoever asked for the start goes on from here. The original waits at this point also for nothing.
        tokio::task::yield_now().await;
        abort.check()?;
        let project_root = resolve_project_root(&project.path).to_owned();
        let config = parts.settings.effective(Some(&project_root));
        let choice = design_agent_choice(config.artifacts.as_ref());
        let agent = choice.agent.filter(|agent| !agent.is_empty());
        let agent = agent
            .ok_or_else(|| refused("No Design agent is set. Choose one in Settings, Artifacts."))?;
        let adapter = parts.designers.designer(&agent).ok_or_else(|| {
            refused(format!(
                "Kangentic does not know the agent \"{agent}\". Choose another Design agent in Settings, Artifacts."
            ))
        })?;
        let session_id = Uuid::new_v4().to_string();
        let server = parts.host.tool_server(project_id, &session_id).await;
        let tool_server = server.filter(|_| config.mcp_server.enabled).ok_or_else(|| {
            refused(
                "The Design agent saves its pages through Kangentic's MCP server, which is off. Turn it on in Settings, MCP Server.",
            )
        })?;
        let cwd = task
            .worktree_path
            .clone()
            .unwrap_or_else(|| project_root.clone());
        let remote = project.remote.clone().flatten();
        let question = CliQuestion {
            agent: agent.clone(),
            project_path: project.path.clone(),
            cwd: cwd.clone(),
            cli_path_override: config.agent.cli_paths.get(&agent).cloned().flatten(),
            requires_remote: remote.is_some(),
        };
        let cli = parts.places.resolve_cli(&question).await?.ok_or_else(|| {
            let name = adapter.display_name();
            refused(format!(
                "Kangentic cannot find {name} on this machine. Choose another Design agent in Settings, Artifacts."
            ))
        })?;
        let place = cli.cli_target.as_ref().map(CliTarget::place);
        if let Some(reason) = adapter
            .tools_blocked_reason(&cwd, place)
            .filter(|reason| !reason.is_empty())
        {
            return Err(refused(reason));
        }
        let resumed = if is_fresh {
            None
        } else {
            self.conversation_to_resume(project_id, task_id, &*adapter, &cwd, place)
                .await?
        };
        if let (Some(resumed), Some(remote)) = (&resumed, &remote) {
            let (host_id, session_id) = (&remote.host_id, &resumed.session_id);
            let ended = parts
                .places
                .end_session_left_running(host_id, project_id, session_id);
            ended.await?;
        }
        self.write_canvas_sheet(&project.path, &task);
        let shell = match shell_for_target(place) {
            Some(shell) => shell,
            None => parts.sessions.shell().await,
        };
        let default_mode = adapter.default_permission().into();
        let permission_mode = design_agent_permission(
            choice.permission_mode.as_ref(),
            &adapter.permissions(),
            &default_mode,
        );
        Ok(Plan {
            project_id: project_id.to_owned(),
            model: choice.model.or_else(|| adapter.design_model()),
            effort: choice.effort.or_else(|| adapter.design_effort()),
            browser_automation_enabled: parts
                .host
                .browser_automation_enabled(config.browser_automation.as_ref()),
            session_folder: self.session_folder(&project, &session_id),
            project,
            task,
            adapter,
            cli,
            cwd,
            shell,
            permission_mode,
            tool_server,
            resumed,
            session_id,
        })
    }

    /// The conversation the task keeps, when the agent can go on in it.
    async fn conversation_to_resume(
        &self,
        project_id: &str,
        task_id: &str,
        adapter: &dyn DesignAdapter,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<DesignAgentConversation>, PartError> {
        let mut stored = Ok(None);
        self.parts
            .databases
            .with_project(project_id, &mut |connection| {
                let tasks = TaskRepository::new(connection, &SystemStamps);
                stored = tasks.get_design_agent_conversation(task_id);
            })?;
        let Some(conversation) = DesignAgentConversation::parse(stored?.as_deref()) else {
            return Ok(None);
        };
        let conversations = &self.parts.conversations;
        let resumes = conversations
            .can_resume(&conversation, adapter, cwd, place)
            .await;
        Ok(resumes.then_some(conversation))
    }

    /// The stylesheet the agent draws with. Nobody waits for it.
    fn write_canvas_sheet(self: &Arc<Self>, project_path: &str, task: &Task) {
        let (agents, project_path, task) =
            (Arc::clone(self), project_path.to_owned(), task.clone());
        self.parts.runtime.spawn(async move {
            if let Err(error) = agents
                .parts
                .host
                .write_canvas_sheet(&project_path, &task)
                .await
            {
                report_warning(&agents.parts.reporter, &error, "canvas_sheet");
            }
        });
    }

    /// Builds the command and spawns it, and waits until the agent takes a message.
    async fn run(
        self: &Arc<Self>,
        plan: &Plan,
        abort: &Abort,
        undo: &mut Undo,
    ) -> Result<String, LaunchError> {
        let sessions = &self.parts.sessions;
        let input = self.spawn_input(plan, abort, undo).await?;
        undo.was_spawned = true;
        let session = sessions.spawn(input).await?;
        undo.host_files = None;
        self.parts
            .usage
            .record_effort(&session.id, plan.effort.clone());
        if !plan.adapter.takes_system_prompt() && plan.resumed.is_none() {
            self.parts.briefs.brief_in_first_message(&session.id);
        }
        if plan.resumed.is_some() {
            sessions.mark_idle_authoritative(&session.id);
        }
        if session.status == SessionStatus::Exited {
            self.end_session(&session.id).await?;
            let shell = &plan.shell;
            let refusal = format!(
                "The Design agent's shell \"{shell}\" did not start. Check it in Settings, Terminal."
            );
            return Err(refused(refusal).into());
        }
        let mut is_stalled = false;
        let ready = self
            .until_ready(plan, &session.id, abort, &mut is_stalled)
            .await;
        if ready.is_err() && !is_stalled {
            self.end_session(&session.id).await?;
        }
        ready.map(|()| session.id)
    }

    async fn spawn_input(
        &self,
        plan: &Plan,
        abort: &Abort,
        undo: &mut Undo,
    ) -> Result<SpawnSessionInput, PartError> {
        let parts = &self.parts;
        let Plan {
            project,
            task,
            adapter,
            cli,
            cwd,
            shell,
            session_id,
            ..
        } = plan;
        let place = cli.cli_target.as_ref().map(CliTarget::place);
        undo.host_files = parts
            .places
            .pull_host_files(adapter.name(), cwd, place)
            .await?;
        adapter.ensure_trust(cwd, place).await?;
        let launch = parts.shims.resolve(&cli.cli_path, Some(shell), None).await;
        let resumed = plan.resumed.as_ref();
        let account = if place.is_some() {
            None
        } else {
            let account_id = resumed.and_then(|resumed| resumed.account_id.as_deref());
            let conversation = resumed.map(|resumed| ResumedOnAccount {
                agent_session_id: &resumed.agent_session_id,
                cwd,
            });
            let account = parts
                .host
                .resolve_account(adapter.name(), account_id, conversation);
            account.await
        };
        let fresh_id = match resumed {
            Some(_) => None,
            None => Some(name_conversation(plan).await),
        };
        let session_id_creation = fresh_id
            .as_ref()
            .map_or(SessionIdCreationOutcome::NotAsked, |fresh| {
                fresh.session_id_creation
            });
        let agent_session_id = match resumed {
            Some(resumed) => Some(resumed.agent_session_id.clone()),
            None => fresh_id.and_then(|fresh| fresh.agent_session_id),
        };
        let is_named = agent_session_id.clone().filter(|id| !id.is_empty());
        let outputs = parts.host.session_outputs(&plan.session_folder);
        let command = DesignCommand {
            agent_path: launch.agent_path,
            task_id: Uuid::new_v4().to_string(),
            cwd: cwd.clone(),
            permission_mode: plan.permission_mode.clone(),
            project_root: resolve_project_root(&project.path).to_owned(),
            outputs: outputs.clone(),
            task_process_tag: task.id.clone(),
            session_id: session_id.clone(),
            shell: shell.clone(),
            browser_automation_enabled: plan.browser_automation_enabled,
            tool_server: plan.tool_server.clone(),
            model: plan.model.clone(),
            effort: plan.effort.clone(),
            system_prompt: adapter.takes_system_prompt().then_some(DESIGN_AGENT_PROMPT),
            edit_folders: vec![drawing_folder_for(
                parts.platform,
                &task.id,
                task.worktree_path.as_deref(),
                &project.path,
            )],
            skips_bypass_warning: plan.permission_mode == PermissionMode::BypassPermissions,
            cli_target: cli.cli_target.clone(),
            account,
            conversation: is_named.map(|id| CommandConversation {
                id,
                resumes: resumed.is_some(),
            }),
        };
        let line = adapter.build_command(&command)?;
        let env = adapter
            .session_env(&command)
            .and_then(|env| abort.check().map(|()| env))
            .inspect_err(|_| adapter.release_command_hold(cwd, session_id))?;
        if let Some(host_files) = &undo.host_files {
            let pushed = host_files.push_for_spawn(session_id).await;
            pushed.inspect_err(|_| adapter.release_command_hold(cwd, session_id))?;
        }
        let input_in_alternate_screen = adapter.first_prompt_may_be_typed(&command);
        let renderer_from = adapter.renderer_choice_source(&command);
        let (account_id, account_kind) = command
            .account
            .map(|account| (account.id, account.kind))
            .unzip();
        let interrupt = || vec![ExitSequenceStep::Keys("\x03".to_owned())];
        Ok(SpawnSessionInput {
            id: Some(session_id.clone()),
            task_id: command.task_id,
            project_id: plan.project_id.clone(),
            command: line,
            cwd: cwd.clone(),
            start_path: LaunchStartPath::DesignAgent,
            opening_prompt: Some(OpeningPromptDelivery::None),
            session_id_creation: Some(session_id_creation),
            minted_agent_session_id: None,
            agent_cli_version: Some(cli.version.clone()),
            agent_cli_path: Some(Some(command.agent_path)),
            resume_evidence: None,
            env,
            status_output_path: Some(outputs.status),
            events_output_path: Some(outputs.events),
            resuming: resumed.map(|_| true),
            resumed_by: None,
            transient: Some(true),
            workflow_id: None,
            shell_for: None,
            design_agent_for: Some(Some(task.id.clone())),
            design_agent_last_turn_ms: resumed.map(|resumed| resumed.last_turn_ms),
            process_tag: Some(task.id.clone()),
            command_terminal_slot: None,
            command_terminal_branch: None,
            agent_name: Some(adapter.name().to_owned()),
            account_id: Some(account_id),
            account_kind: Some(account_kind),
            permission_mode: Some(Some(plan.permission_mode.clone())),
            exit_sequence: Some(adapter.exit_sequence().unwrap_or_else(interrupt)),
            agent_session_id: agent_session_id.map(Some),
            isolated_swimlane_id: None,
            cols: None,
            rows: None,
            restored_grid: None,
            has_user_input: resumed.map(|_| true),
            shell: Some(shell.clone()),
            cli_target: Some(place.map(to_stored_cli_target)),
            remote: cli.remote.clone(),
            seed_idle: None,
            hidden_until_adopted: None,
            input_in_alternate_screen: Some(input_in_alternate_screen),
            renderer_from: Some(renderer_from),
        })
    }

    /// Waits until the agent shows its input box. One that waits for an answer of the user is left running,
    /// and `is_stalled` says so.
    async fn until_ready(
        &self,
        plan: &Plan,
        session_id: &str,
        abort: &Abort,
        is_stalled: &mut bool,
    ) -> Result<(), LaunchError> {
        let sessions = &self.parts.sessions;
        let waits = self.parts.waits;
        let has_exited = || {
            let session = sessions.get(session_id);
            session.is_none_or(|session| session.status == SessionStatus::Exited)
        };
        let is_unwatched = || lock(&self.state).warmed.contains_key(&plan.task.id);
        let exited_as_it_started = || {
            sessions.note_exited_at_start(session_id, is_unwatched());
            refused(EXITED_AS_IT_STARTED)
        };
        abort.check()?;
        abort
            .until_ended(sessions.await_agent_ready(session_id, waits.agent_ready))
            .await?;
        self.check_resume(plan, session_id, abort).await?;
        let mut is_at_input = self.reach_input(plan, session_id, abort).await?;
        if has_exited() {
            return Err(exited_as_it_started().into());
        }
        // A slow shell that has not run the line yet looks like one whose agent is gone. Its agent starts once the
        // line runs, during this look or after it, so all of it is asked again then.
        // Kept from 0.74.0: this look finds no agent gone that is known by its hooks alone, or whose profile runs a
        // program such as git. Then the message is refused as if the agent waited for an answer.
        let was_pending = sessions.is_launch_line_pending(session_id);
        let mut has_left = abort
            .until_ended(sessions.has_agent_left(session_id))
            .await?;
        let may_run_late =
            was_pending && (has_left || !sessions.is_launch_line_pending(session_id));
        if may_run_late
            && abort
                .until_ended(sessions.await_late_launch_line(session_id))
                .await?
        {
            is_at_input = self.reach_input(plan, session_id, abort).await?;
            has_left = abort
                .until_ended(sessions.has_agent_left(session_id))
                .await?;
        }
        if has_left {
            return Err(match plan.resumed {
                Some(_) => plan.resume_failed(DesignAgentResumeCause::Exited),
                None => exited_as_it_started().into(),
            });
        }
        // It may have ended during that look.
        if has_exited() {
            return Err(exited_as_it_started().into());
        }
        if !is_at_input {
            let input = sessions.await_input_ready(session_id, Duration::ZERO);
            if !abort.until_ended(input).await? {
                *is_stalled = true;
                sessions.set_start_stalled(session_id, true);
                sessions.note_stalled_at_start(session_id, is_unwatched());
                return Err(refused(START_WAITS_ON_YOU).into());
            }
        }
        Ok(())
    }

    /// `reachInput()`: whether the agent shows its input box.
    async fn reach_input(
        &self,
        plan: &Plan,
        session_id: &str,
        abort: &Abort,
    ) -> Result<bool, LaunchError> {
        let sessions = &self.parts.sessions;
        let input = sessions.await_input_ready(session_id, self.parts.waits.opening_input);
        let is_at_input = abort.until_ended(input).await?;
        self.check_resume(plan, session_id, abort).await?;
        if is_at_input {
            let drawn = sessions.await_startup_drawn(session_id);
            abort.until_ended(drawn).await?;
        }
        Ok(is_at_input)
    }

    /// `failResume()`: fails when the agent could not go on in its conversation.
    async fn check_resume(
        &self,
        plan: &Plan,
        session_id: &str,
        abort: &Abort,
    ) -> Result<(), LaunchError> {
        let Some(resumed) = &plan.resumed else {
            // As the original does, whose wait for nothing still ends when the start is called off.
            return Ok(abort.check()?);
        };
        let sessions = &self.parts.sessions;
        let failure = async {
            let session = sessions.get(session_id);
            if session.is_none_or(|session| session.status == SessionStatus::Exited) {
                return Ok(Some(DesignAgentResumeCause::Exited));
            }
            let id = &resumed.agent_session_id;
            // An agent that cannot tell is not worth the read.
            if plan.adapter.names_missing_conversation("", id).is_none() {
                return Ok(None);
            }
            let output = sessions.raw_scrollback(session_id, None).await?;
            let is_missing = plan.adapter.names_missing_conversation(&output, id);
            Ok((is_missing == Some(true)).then_some(DesignAgentResumeCause::NoConversation))
        };
        match abort.until_ended(failure).await? {
            Ok(None) => Ok(()),
            Ok(Some(cause)) => Err(plan.resume_failed(cause)),
            Err(error) => Err(LaunchError::Failed(error)),
        }
    }
}

impl Plan {
    fn resume_failed(&self, cause: DesignAgentResumeCause) -> LaunchError {
        let place = match self.cli.cli_target.as_ref().map(CliTarget::place) {
            None => "local",
            Some(CliPlace::Wsl(_)) => "wsl",
            Some(CliPlace::Ssh(_)) => "ssh",
        };
        LaunchError::ResumeFailed(DesignAgentResumeRejected {
            agent: self.adapter.name().to_owned(),
            cause,
            place: place.to_owned(),
        })
    }
}

/// The id of a new conversation. The original gives this no way to be called off.
async fn name_conversation(plan: &Plan) -> FreshAgentSessionId {
    let known_mode = plan.permission_mode.known();
    let launch = FreshLaunch {
        permission_mode: known_mode.unwrap_or_else(|| plan.adapter.default_permission()),
        non_interactive: None,
        prompt: None,
    };
    let naming = Arc::new(Naming(Arc::clone(&plan.adapter)));
    let cli_path = &plan.cli.cli_path;
    let place = plan.cli.cli_target.as_ref().map(CliTarget::place);
    let never = std::future::pending();
    resolve_fresh_agent_session_id(&naming, &launch, cli_path, &plan.cwd, place, None, never).await
}
