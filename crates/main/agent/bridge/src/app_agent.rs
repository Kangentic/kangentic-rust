//! What the start of an agent, its messages and the cleanup after it ask of an adapter.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_core::adapter as core;
use kangentic_agent_core::adapter::{AgentAdapter, Feature};
use kangentic_agent_launch::launch::{
    ConversationResume, CreateSessionRequest, FreshAgentSessionId, FreshLaunch, FreshSessionAgent,
    RemoteFileDeclaration, SessionIdRead, can_resume_conversation_by_id,
    resolve_fresh_agent_session_id,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_ipc_handlers::command_terminals::TerminalAgent;
use kangentic_ipc_task_lifecycle::app::{BackgroundStop, BackgroundStopper, ServiceAgent};
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_sessions::agent as sessions;
use kangentic_shared_types::{
    AgentLaunchOptionInfo, ExitSequenceStep, PermissionMode, ResolvedExecutionTarget,
    ResumeTranscriptFacts, SessionIdCreation, SessionStartReport, SessionUsage,
    SubmissionContextType,
};
use kangentic_transition_engine::agent::{
    Agent, Asked, BackgroundMove, ConversationProof, GoneConversation, ResumePromptDelivery,
    StatusFile, SubmissionVerifier,
};
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, SpawnCommandOptions,
};

use crate::runtime::AgentRuntime;
use crate::session_side::SessionSide;

/// One adapter for the whole app.
pub struct AppAgent {
    adapter: Arc<dyn AgentAdapter>,
    side: Rc<SessionSide>,
    status_file: Option<StatusFiles>,
    /// Their names are in the language of the moment. A start reads the ids and the defaults alone.
    launch_options: Vec<AgentLaunchOptionInfo>,
}

impl AppAgent {
    #[must_use]
    pub fn new(adapter: Arc<dyn AgentAdapter>, runtime: Rc<dyn AgentRuntime>) -> Self {
        Self {
            launch_options: adapter.launch_options(),
            status_file: runtime
                .status_file()
                .is_some()
                .then(|| StatusFiles(Rc::clone(&runtime))),
            side: Rc::new(SessionSide {
                adapter: Arc::clone(&adapter),
                runtime,
            }),
            adapter,
        }
    }

    /// What the session manager holds.
    #[must_use]
    pub const fn session_side(&self) -> &Rc<SessionSide> {
        &self.side
    }

    fn command(
        &self,
        options: &SpawnCommandOptions,
        capture_prompt_text: bool,
    ) -> Result<String, Caught> {
        let mut options = whole_options(options);
        options.capture_prompt_text = capture_prompt_text;
        self.adapter.build_command(&options)
    }
}

/// `runtime.statusFile`, for a resume that reads what an earlier session left.
struct StatusFiles(Rc<dyn AgentRuntime>);

impl StatusFile for StatusFiles {
    fn parse_status(&self, status: &str) -> Option<SessionUsage> {
        self.0.status_file()?.parse_status(status).ok()?
    }

    fn reads_session_starts(&self) -> bool {
        self.0.session_start_parser().is_some()
    }

    fn parse_session_start(&self, hook_context: &str) -> Option<SessionStartReport> {
        self.0.session_start_parser()?(hook_context)
    }

    fn confirms_background_move<'a>(
        &'a self,
        moved: BackgroundMove<'a>,
    ) -> Option<Asked<'a, bool>> {
        let looked = self.0.confirm_background_move(sessions::BackgroundMove {
            cwd: moved.cwd.to_owned(),
            from_agent_session_id: moved.from_agent_session_id.to_owned(),
            to_agent_session_id: moved.to_agent_session_id.to_owned(),
            cli_target: moved.cli_target.cloned(),
            transcript_path: None,
        })?;
        Some(Box::pin(async move { Ok(looked.await) }))
    }
}

/// `SpawnCommandOptions` as the adapters take them. What a task's start does not fill in is missing in the original
/// too.
fn whole_options(options: &SpawnCommandOptions) -> core::SpawnCommandOptions {
    let options = options.clone();
    core::SpawnCommandOptions {
        prompt: options.prompt,
        permission_mode: options.permission_mode,
        project_root: options.project_root,
        session_id: options.session_id,
        resume: options.resume,
        non_interactive: options.non_interactive,
        status_output_path: Some(options.status_output_path),
        events_output_path: Some(options.events_output_path),
        shell: Some(options.shell),
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url,
        mcp_server_token: options.mcp_server_token.map(|token| token.0),
        browser_automation_enabled: options.browser_automation_enabled.unwrap_or(false),
        model: options.model,
        effort: options.effort,
        launch_options: options.launch_options,
        task_process_tag: Some(options.task_process_tag),
        pty_session_id: Some(options.pty_session_id),
        bypass_available: options.bypass_available,
        keep_session_permission_mode: options.keep_session_permission_mode,
        execution_target: options.execution_target,
        cli_target: options.cli_target,
        account: options
            .account
            .map(|account| kangentic_accounts::service::ResolvedAccount {
                id: account.id,
                agent: account.agent,
                kind: account.kind.into(),
                env: account.env,
            }),
        session_start_context: options.session_start_context,
        ..core::SpawnCommandOptions::new(
            options.agent_path,
            options.task_id,
            options.cwd,
            PermissionMode::Default,
        )
    }
}

fn conversation(agent_session_id: &str, cwd: &str, place: Option<&CliPlace>) -> core::Conversation {
    core::Conversation {
        place: place.cloned(),
        ..core::Conversation::new(agent_session_id, cwd)
    }
}

impl Agent for AppAgent {
    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        match self.adapter.facts().resume_prompt_delivery {
            core::PromptDelivery::CommandLine => ResumePromptDelivery::CommandLine,
            core::PromptDelivery::Typed => ResumePromptDelivery::Typed,
            core::PromptDelivery::NoResume => ResumePromptDelivery::NoResume,
        }
    }

    fn types_fresh_prompt(&self) -> bool {
        self.adapter.facts().fresh_prompt_delivery == Some(core::PromptDelivery::Typed)
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        self.adapter.has(Feature::StatedPermissionModeWinsOnResume)
    }

    fn resume_keeps_session_model(&self) -> bool {
        self.adapter.resume_keeps_session_model()
    }

    fn can_verify_slash_submission(&self) -> bool {
        self.adapter
            .facts()
            .can_verify_slash_submission
            .unwrap_or(true)
    }

    fn can_escalate_on_verification_failure(&self) -> bool {
        self.adapter
            .facts()
            .can_escalate_on_verification_failure
            .unwrap_or(true)
    }

    fn requires_agent_session_id_for_verification(&self) -> bool {
        self.adapter
            .facts()
            .requires_agent_session_id_for_verification
            .unwrap_or(true)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        let verifier = self.adapter.submission_verifier(kind)?;
        Some(Rc::new(move |context| verifier(context)))
    }

    fn status_file(&self) -> Option<&dyn StatusFile> {
        self.status_file
            .as_ref()
            .map(|files| files as &dyn StatusFile)
    }

    fn stops_background_sessions(&self) -> bool {
        self.adapter.has(Feature::StopsBackgroundSession)
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, String>> {
        let asked =
            self.adapter
                .resolve_resumable_session_id(conversation(agent_session_id, cwd, place));
        asked.map(|asked| asked as _)
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
        reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        self.adapter
            .locate_session_history_file(core::Conversation {
                reported_path: reported_path.map(str::to_owned),
                ..conversation(agent_session_id, cwd, place)
            })
    }

    fn locate_resume_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        let asked =
            self.adapter
                .locate_resume_history_file(conversation(agent_session_id, cwd, place));
        asked.map(|asked| asked as _)
    }

    fn on_project_relocated<'a>(
        &'a self,
        old_path: &'a str,
        new_path: &'a str,
    ) -> Option<Asked<'a, ()>> {
        let asked = self.adapter.on_project_relocated(old_path, new_path);
        asked.map(|asked| asked as _)
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        gone: GoneConversation<'a>,
    ) -> Option<Asked<'a, ConversationProof>> {
        let asked = self
            .adapter
            .prove_conversation_gone(core::GoneConversation {
                agent_session_id: gone.agent_session_id.to_owned(),
                reported_paths: gone.reported_paths.to_vec(),
                cwd: gone.cwd.to_owned(),
                place: gone.place.cloned(),
            })?;
        Some(Box::pin(async move {
            Ok(match asked.await? {
                core::ConversationProof::Gone => ConversationProof::Gone,
                core::ConversationProof::NotProven(refusal) => {
                    ConversationProof::NotProven(refusal)
                }
            })
        }))
    }

    fn proves_conversation_gone_without_reported_path(&self) -> bool {
        self.adapter
            .has(Feature::ProvesConversationGoneWithoutReportedPath)
    }

    fn prove_conversation_gone_on_host<'a>(
        &'a self,
        agent_session_id: &'a str,
        reported_host_paths: &'a [String],
        place: &'a SshCliPlace,
    ) -> Option<Asked<'a, bool>> {
        let asked = self
            .adapter
            .prove_conversation_gone_on_host(core::GoneConversationOnHost {
                agent_session_id: agent_session_id.to_owned(),
                reported_host_paths: reported_host_paths.to_vec(),
                place: place.clone(),
            });
        asked.map(|asked| asked as _)
    }

    fn describe_resume_transcript<'a>(
        &'a self,
        transcript_path: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ResumeTranscriptFacts>> {
        let asked = self
            .adapter
            .describe_resume_transcript(transcript_path, cwd, place);
        asked.map(|asked| asked as _)
    }
}

/// The adapter, for the function that finds the id of a new conversation.
struct Naming(Arc<dyn AgentAdapter>);

impl FreshSessionAgent for Naming {
    type Failure = Caught;

    fn supports_caller_session_id(&self) -> bool {
        self.0.has(Feature::SupportsCallerSessionId)
    }

    fn can_create_session_id(&self) -> bool {
        self.0.has(Feature::CreatesSessionId)
    }

    fn reports_launch_session_id(&self, launch: &FreshLaunch) -> bool {
        self.0.reports_launch_session_id(launch)
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<Caught> {
        self.0.create_session_id(request).unwrap_or_else(|| {
            let none: Result<SessionIdCreation, _> =
                Err(Caught::named("Error", "no createSessionId"));
            Box::pin(std::future::ready(none))
        })
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.0.abandon_fresh_session(session_id, server);
    }
}

impl LaunchAgent for AppAgent {
    fn name(&self) -> &str {
        self.adapter.name()
    }

    fn display_name(&self) -> &str {
        self.adapter.facts().display_name
    }

    fn session_type(&self) -> &str {
        self.adapter.facts().session_type
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::clone(&self.side) as _
    }

    fn supports_plan_auto_approval(&self) -> bool {
        self.adapter.has(Feature::SupportsPlanAutoApproval)
    }

    fn restores_permission_mode_on_resume(&self) -> bool {
        self.adapter.has(Feature::RestoresPermissionModeOnResume)
    }

    fn supports_wsl_cli(&self) -> bool {
        self.adapter.has(Feature::SupportsWslCli)
    }

    fn supports_caller_session_id(&self) -> bool {
        self.adapter.has(Feature::SupportsCallerSessionId)
    }

    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        self.adapter.has(Feature::FirstPromptMayBeTyped)
    }

    fn first_prompt_may_be_typed(&self, options: &SpawnCommandOptions) -> bool {
        self.adapter
            .first_prompt_may_be_typed(&whole_options(options))
    }

    fn launch_options(&self) -> &[AgentLaunchOptionInfo] {
        &self.launch_options
    }

    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        self.adapter.facts().exit_sequence.clone()
    }

    fn remote_cli_name(&self) -> Option<&str> {
        self.adapter.facts().remote_cli_name
    }

    fn remote_files(&self) -> Option<&RemoteFileDeclaration> {
        self.adapter.facts().remote_files.as_ref()
    }

    fn detect<'a>(&'a self, cli_path_override: Option<&'a str>) -> Asked<'a, AgentInfo> {
        let options = DetectOptions {
            allow_remembered: false,
            ..DetectOptions::default()
        };
        let detected = self.adapter.detect(cli_path_override, options);
        Box::pin(async move { Ok(AgentInfo::clone(&*detected.await?)) })
    }

    fn ensure_trust<'a>(&'a self, cwd: &'a str, target: Option<&'a CliTarget>) -> Asked<'a, ()> {
        self.adapter.ensure_trust(cwd, target.map(CliTarget::place))
    }

    fn fresh_session_id<'a>(
        &'a self,
        conversation: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        let launch = FreshLaunch {
            permission_mode: conversation
                .permission_mode
                .known()
                .unwrap_or(PermissionMode::Default),
            non_interactive: conversation.non_interactive,
            prompt: conversation.prompt.map(str::to_owned),
        };
        Box::pin(async move {
            resolve_fresh_agent_session_id(
                &Arc::new(Naming(Arc::clone(&self.adapter))),
                &launch,
                conversation.cli_path,
                conversation.working_directory,
                conversation.place,
                conversation.server,
                conversation.signal.cancelled(),
            )
            .await
        })
    }

    fn abandon_fresh_session(&self, agent_session_id: &str, server: &ResolvedExecutionTarget) {
        self.adapter.abandon_fresh_session(agent_session_id, server);
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        self.command(options, false)
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Environment>, Caught> {
        self.adapter.build_env(&whole_options(options))
    }
}

impl ServiceAgent for AppAgent {
    fn background_session_of<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        let asked = self
            .adapter
            .background_session_of(conversation(agent_session_id, cwd, place));
        asked.map(|asked| asked as _)
    }

    fn background_stopper(&self) -> Option<BackgroundStopper> {
        if !self.adapter.has(Feature::StopsBackgroundSession) {
            return None;
        }
        let adapter = Arc::clone(&self.adapter);
        Some(Arc::new(move |stop: BackgroundStop| {
            let stopped = adapter.stop_background_session(core::BackgroundSession {
                agent_session_id: stop.agent_session_id,
                cli_path: stop.cli_path,
                env: stop.env,
            });
            Box::pin(async move {
                match stopped {
                    Some(stopped) => Ok(stopped.await?),
                    None => Ok(false),
                }
            })
        }))
    }

    fn on_worktree_removed<'a>(
        &'a self,
        worktree_path: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ()>> {
        let asked = self.adapter.on_worktree_removed(worktree_path, place);
        asked.map(|asked| asked as _)
    }

    fn sweep_removed_folder_trust(&self) -> Option<Asked<'_, usize>> {
        self.adapter
            .sweep_removed_folder_trust()
            .map(|asked| asked as _)
    }

    fn has_tools_on_first_turn(&self) -> bool {
        self.adapter.facts().kangentic_mcp.is_some()
            && !self.adapter.has(Feature::KangenticMcpMissesFirstTurn)
    }
}

impl TerminalAgent for AppAgent {
    fn resumes_by_id(&self) -> bool {
        can_resume_conversation_by_id(ConversationResume {
            supports_caller_session_id: self.adapter.has(Feature::SupportsCallerSessionId),
            captures_interactive_session_id: self
                .adapter
                .has(Feature::CapturesInteractiveSessionId),
            creates_session_id: self.adapter.has(Feature::CreatesSessionId),
        })
    }

    fn creates_session_id(&self) -> bool {
        self.adapter.has(Feature::CreatesSessionId)
    }

    fn injection_sequence(&self, change: &core::SettingsChangeSpec) -> Vec<String> {
        self.adapter.injection_sequence(change).unwrap_or_default()
    }

    fn build_terminal_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        self.command(options, true)
    }
}
