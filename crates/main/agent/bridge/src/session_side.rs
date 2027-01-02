//! What a running terminal asks of its agent.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::SessionParser;
use kangentic_agent_core::adapter::{AgentAdapter, Feature, PromptDelivery, SessionAttachRequest};
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::SessionContext;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdStrategy;
use kangentic_pty_lifecycle::readers::session_history_reader::SessionHistoryHook;
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHook;
use kangentic_pty_sessions::agent::{
    BackgroundMove, Conversation, HookLoadQuery, LoginQuery, LongPaste, Look, ReadScreen,
    SessionAgent, StoreQuery,
};
use kangentic_shared_types::{
    AgentStartupScreen, Number, RemoteResumeSeed, SessionIdHookLoadEvidence,
    SessionIdLoginEvidence, SessionIdStoreEvidence, SessionUsageModel, SessionUsagePatch,
    SpawnFolderTrust, SpawnHookTrust, SpawnPluginMajor, StartupScreenFacts, StoredCliTarget,
};
use tokio::sync::mpsc;

use crate::runtime::AgentRuntime;

/// An adapter with its `runtime`, for the session manager.
pub struct SessionSide {
    pub(crate) adapter: Arc<dyn AgentAdapter>,
    pub(crate) runtime: Rc<dyn AgentRuntime>,
}

impl AgentParser for SessionSide {
    fn name(&self) -> Option<String> {
        Some(self.adapter.name().to_owned())
    }

    fn session_parser(&self) -> Option<Rc<dyn SessionParser>> {
        Some(self.runtime.session_parser())
    }

    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        self.runtime.session_id()
    }

    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        self.runtime.status_file()
    }

    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        self.runtime.session_history()
    }

    fn account_home_env_vars(&self) -> Option<Vec<String>> {
        match self.adapter.accounts()? {
            AgentAccountSupport::Folder(folder) => Some(folder.home_env_vars),
            AgentAccountSupport::KeyFile(_) => None,
        }
    }

    fn console_close_is_graceful(&self, platform: Platform) -> bool {
        self.adapter.console_close_is_graceful(platform)
    }

    fn pause_loses_conversation(&self) -> bool {
        self.adapter.facts().resume_prompt_delivery == PromptDelivery::NoResume
    }

    fn reports_background_commands(&self) -> bool {
        self.adapter.facts().background_commands.is_some()
    }

    fn reports_agent_start(&self) -> bool {
        self.adapter.has(Feature::ReportsAgentStart)
    }

    // `hooksRunNode` stays no: the hooks run the app's own program.

    fn take_spawn_hook_trust(&self, session_id: &str) -> Option<SpawnHookTrust> {
        self.adapter.take_spawn_hook_trust(session_id)
    }

    fn take_spawn_folder_trust(&self, session_id: &str) -> Option<SpawnFolderTrust> {
        self.adapter.take_spawn_folder_trust(session_id)
    }

    fn take_spawn_plugin_major(&self, session_id: &str) -> Option<SpawnPluginMajor> {
        self.adapter.take_spawn_plugin_major(session_id)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<SessionUsageModel> {
        let model = self.adapter.configured_model_from_command(command)?;
        Some(SessionUsageModel {
            id: model.id,
            display_name: model.display_name,
            effort: None,
            reported_by_agent: None,
        })
    }

    /// The adapter tells of usage from any thread, and the session's is changed on this one.
    fn attach_session(&self, context: SessionContext) -> Option<Box<dyn FnOnce()>> {
        let (tell, mut told) = mpsc::unbounded_channel::<SessionUsagePatch>();
        let attachment = self.adapter.attach_session(SessionAttachRequest {
            session_id: context.session_id,
            apply_usage: Arc::new(move |usage| {
                // Without a listener the session has ended.
                let _ = tell.send(usage);
            }),
            taking_back: context.taking_back,
        })?;
        let apply_usage = context.apply_usage;
        let listening = tokio::task::spawn_local(async move {
            while let Some(usage) = told.recv().await {
                apply_usage(usage);
            }
        });
        Some(Box::new(move || {
            listening.abort();
            drop(attachment);
        }))
    }

    fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
        self.adapter.remove_hooks(directory, Some(session_id));
        Ok(())
    }

    fn remote_session_files(&self) -> Vec<String> {
        let files = self.adapter.remote_session_files();
        files.iter().map(ToString::to_string).collect()
    }

    fn remote_resume_seed(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        self.adapter
            .remote_resume_seed(agent_session_id, cli_target, session_directory)
    }
}

impl SessionAgent for SessionSide {
    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        self.adapter.identify_user_setup_failure(final_output)
    }

    fn names_missing_conversation(&self, final_output: &str, agent_session_id: &str) -> bool {
        self.adapter
            .names_missing_conversation(final_output, agent_session_id)
    }

    fn names_startup_screen(&self, final_output: &str) -> Option<AgentStartupScreen> {
        self.adapter.names_startup_screen(final_output)
    }

    fn startup_screen_waits_on_user(
        &self,
        screen: AgentStartupScreen,
        facts: &StartupScreenFacts,
    ) -> bool {
        self.adapter
            .startup_screen_waits_on_user(screen, facts)
            .unwrap_or(false)
    }

    fn records_every_turn(&self, cli_version: Option<&str>) -> bool {
        self.runtime.records_every_turn(cli_version)
    }

    fn stream_suppresses_output_guess(&self) -> bool {
        self.runtime.stream_suppresses_output_guess()
    }

    fn history_suppresses_output_guess(&self) -> bool {
        self.runtime.history_suppresses_output_guess()
    }

    fn session_id_store(&self) -> Option<Look<StoreQuery, SessionIdStoreEvidence>> {
        self.runtime.session_id_store()
    }

    fn session_id_login(&self) -> Option<Look<LoginQuery, SessionIdLoginEvidence>> {
        self.runtime.session_id_login()
    }

    fn session_id_hook_load(&self) -> Option<Look<HookLoadQuery, SessionIdHookLoadEvidence>> {
        self.runtime.session_id_hook_load()
    }

    fn background_shell_output_file(
        &self,
        cwd: &str,
        shell_id: &str,
        cli_target: Option<&StoredCliTarget>,
        reported_path: Option<&str>,
    ) -> Option<PathBuf> {
        self.runtime
            .background_shell_output_file(cwd, shell_id, cli_target, reported_path)
    }

    fn terminated_shells(
        &self,
        conversation: Conversation<'_>,
        shell_ids: &[String],
    ) -> Vec<String> {
        self.runtime.terminated_shells(conversation, shell_ids)
    }

    fn reports_shell_ends(&self) -> bool {
        self.runtime.reports_shell_ends()
    }

    fn rejected_prompt_tools(
        &self,
        conversation: Conversation<'_>,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String> {
        self.runtime
            .rejected_prompt_tools(conversation, tool_ids, since_ms)
    }

    fn confirm_background_move(
        &self,
        moved: BackgroundMove,
    ) -> Option<LocalBoxFuture<'static, bool>> {
        self.runtime.confirm_background_move(moved)
    }

    fn paste_queues_mid_turn(&self) -> bool {
        self.runtime.paste_queues_mid_turn()
    }

    fn long_paste_shown_as(&self) -> Option<LongPaste> {
        self.runtime.long_paste_shown_as()
    }

    fn usage_reader(&self) -> Option<ReadScreen<SessionUsagePatch>> {
        let adapter = Arc::clone(&self.adapter);
        self.adapter
            .has(Feature::UsageFromOutput)
            .then(|| Rc::new(move |output: &str| adapter.usage_from_output(output)) as _)
    }

    fn prompt_end_keys(&self) -> String {
        self.adapter
            .facts()
            .prompt_end_keys
            .unwrap_or_default()
            .to_owned()
    }

    fn screen_blocker(&self) -> Option<ReadScreen<String>> {
        let adapter = Arc::clone(&self.adapter);
        self.adapter.has(Feature::PromptHoldingKeys).then(|| {
            Rc::new(move |screen: &str| adapter.prompt_holding_keys(screen).map(str::to_owned)) as _
        })
    }

    fn may_approve_plan_tool(&self, tool: &str) -> bool {
        self.adapter.may_approve_plan_tool(tool)
    }
}
