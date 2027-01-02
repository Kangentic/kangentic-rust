//! What the session manager asks of an agent, beyond what the start of its terminal needs.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_shared_types::{
    AgentStartupScreen, Number, SessionIdHookLoadEvidence, SessionIdHookLoadPhase,
    SessionIdLoginEvidence, SessionIdStoreEvidence, SessionUsagePatch, StartupScreenFacts,
    StoredCliTarget,
};
use regex::Regex;

/// The arguments of `sessionId.storeEvidence`.
#[derive(Debug, Clone)]
pub struct StoreQuery {
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    /// Milliseconds since 1970.
    pub spawned_at: Option<f64>,
    /// Conversations that other sessions have.
    pub claimed_session_ids: HashSet<String>,
}

/// The arguments of `sessionId.loginEvidence`.
#[derive(Debug, Clone)]
pub struct LoginQuery {
    pub cli_path: Option<String>,
    pub cli_target: Option<StoredCliTarget>,
    pub account_home: Option<String>,
}

/// The arguments of `sessionId.hookLoadEvidence`.
#[derive(Debug, Clone)]
pub struct HookLoadQuery {
    pub cwd: String,
    pub events_output_path: Option<String>,
    pub cli_target: Option<StoredCliTarget>,
    /// Milliseconds since 1970.
    pub spawned_at: Option<f64>,
    pub phase: SessionIdHookLoadPhase,
}

/// Looks for evidence in the agent's own files.
pub type Look<Query, Evidence> = Rc<dyn Fn(Query) -> LocalBoxFuture<'static, Evidence>>;

/// Reads something from what is on the screen.
pub type ReadScreen<T> = Rc<dyn Fn(&str) -> Option<T>>;

/// The conversation of a session, for a look into its transcript.
#[derive(Debug, Clone, Copy)]
pub struct Conversation<'a> {
    pub cwd: &'a str,
    pub agent_session_id: &'a str,
    pub cli_target: Option<&'a StoredCliTarget>,
    /// The file the agent itself named.
    pub transcript_path: Option<&'a str>,
}

/// The arguments of `statusFile.confirmsBackgroundMove`.
#[derive(Debug, Clone)]
pub struct BackgroundMove {
    pub cwd: String,
    pub from_agent_session_id: String,
    pub to_agent_session_id: String,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
}

/// `longPasteShownAs`: how an agent shows a paste that is longer than this.
#[derive(Debug, Clone)]
pub struct LongPaste {
    /// In UTF-16 units.
    pub over_characters: usize,
    pub pattern: Regex,
}

/// The parts of `AgentParser` that this crate reads and `pty-lifecycle` does not. An agent that lacks one
/// keeps the default.
pub trait SessionAgent: AgentParser {
    /// `identifyUserSetupFailure`: its own words for a failure that is the user's to fix.
    fn identify_user_setup_failure(&self, _final_output: &str) -> Option<UserSetupMatch> {
        None
    }

    /// `namesMissingConversation`: it says that it does not have the conversation it was to go on with.
    fn names_missing_conversation(&self, _final_output: &str, _agent_session_id: &str) -> bool {
        false
    }

    /// `namesStartupScreen`: the screen it shows before it takes a prompt.
    fn names_startup_screen(&self, _final_output: &str) -> Option<AgentStartupScreen> {
        None
    }

    /// `startupScreenWaitsOnUser`
    fn startup_screen_waits_on_user(
        &self,
        _screen: AgentStartupScreen,
        _facts: &StartupScreenFacts,
    ) -> bool {
        false
    }

    /// `runtime.streamOutput.recordsEveryTurn`: a version of it that notes each turn in its records, so none
    /// noted means none ran.
    fn records_every_turn(&self, _cli_version: Option<&str>) -> bool {
        false
    }

    /// `runtime.streamOutput.suppressesPtyFallback`: what it reports in its output makes a guess from the
    /// output needless.
    fn stream_suppresses_output_guess(&self) -> bool {
        true
    }

    /// `runtime.sessionHistory.suppressesPtyFallback`
    fn history_suppresses_output_guess(&self) -> bool {
        true
    }

    /// `runtime.sessionId.storeEvidence`
    fn session_id_store(&self) -> Option<Look<StoreQuery, SessionIdStoreEvidence>> {
        None
    }

    /// `runtime.sessionId.loginEvidence`
    fn session_id_login(&self) -> Option<Look<LoginQuery, SessionIdLoginEvidence>> {
        None
    }

    /// `runtime.sessionId.hookLoadEvidence`
    fn session_id_hook_load(&self) -> Option<Look<HookLoadQuery, SessionIdHookLoadEvidence>> {
        None
    }

    /// `runtime.backgroundShells.resolveOutputFile`. `reported_path` is what the agent itself said, as it wrote it.
    fn background_shell_output_file(
        &self,
        _cwd: &str,
        _shell_id: &str,
        _cli_target: Option<&StoredCliTarget>,
        _reported_path: Option<&str>,
    ) -> Option<PathBuf> {
        None
    }

    /// `runtime.backgroundShells.reportTerminatedShells`: which of these shells its transcript says ended.
    fn terminated_shells(
        &self,
        _conversation: Conversation<'_>,
        _shell_ids: &[String],
    ) -> Vec<String> {
        Vec::new()
    }

    /// `runtime.backgroundShells.reportTerminatedShells` is there: the agent's transcript tells of the end of each shell.
    fn reports_shell_ends(&self) -> bool {
        false
    }

    /// `runtime.permissionPrompts.reportRejectedPromptTools`: which of these tool calls the user refused.
    fn rejected_prompt_tools(
        &self,
        _conversation: Conversation<'_>,
        _tool_ids: &[&str],
        _since_ms: Number,
    ) -> Vec<String> {
        Vec::new()
    }

    /// `runtime.statusFile.confirmsBackgroundMove`. A look that fails answers `false`.
    fn confirm_background_move(
        &self,
        _moved: BackgroundMove,
    ) -> Option<LocalBoxFuture<'static, bool>> {
        None
    }

    /// `runtime.pasteQueuesMidTurn`
    fn paste_queues_mid_turn(&self) -> bool {
        false
    }

    /// `runtime.longPasteShownAs`
    fn long_paste_shown_as(&self) -> Option<LongPaste> {
        None
    }

    /// `usageFromOutput`
    fn usage_reader(&self) -> Option<ReadScreen<SessionUsagePatch>> {
        None
    }

    /// `promptEndKeys`: what moves the cursor to the end of its prompt.
    fn prompt_end_keys(&self) -> String {
        String::new()
    }

    /// `promptHoldingKeys`: tells from the screen why keys would not reach the prompt.
    fn screen_blocker(&self) -> Option<ReadScreen<String>> {
        None
    }

    /// `mayApprovePlanTool`
    fn may_approve_plan_tool(&self, _tool: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::{AgentStartupScreen, Number, StartupScreenFacts};

    use super::*;

    /// An adapter that declares nothing beyond its name.
    struct Bare;

    impl AgentParser for Bare {}

    impl SessionAgent for Bare {}

    #[test]
    fn an_agent_that_declares_nothing_has_nothing_blamed_on_it_and_nothing_read_for_it() {
        let conversation = Conversation {
            cwd: "/project",
            agent_session_id: "agent-1",
            cli_target: None,
            transcript_path: None,
        };

        assert!(
            Bare.identify_user_setup_failure("command not found")
                .is_none()
        );
        assert!(!Bare.names_missing_conversation("No conversation found", "agent-1"));
        assert!(
            Bare.names_startup_screen("Do you trust this folder?")
                .is_none()
        );
        let facts = StartupScreenFacts { hook_trust: None };
        assert!(!Bare.startup_screen_waits_on_user(AgentStartupScreen::TrustPrompt, &facts));
        // Without records of its own a turn that is not noted may still have run.
        assert!(!Bare.records_every_turn(Some("1.0.0")));
        assert!(Bare.stream_suppresses_output_guess());
        assert!(Bare.history_suppresses_output_guess());
        assert!(Bare.session_id_store().is_none());
        assert!(Bare.session_id_login().is_none());
        assert!(Bare.session_id_hook_load().is_none());
        assert!(
            Bare.background_shell_output_file("/project", "shell-1", None, None)
                .is_none()
        );
        assert!(
            Bare.terminated_shells(conversation, &["shell-1".to_owned()])
                .is_empty()
        );
        assert!(!Bare.reports_shell_ends());
        let refused = Bare.rejected_prompt_tools(conversation, &["tool-1"], Number::new(0.0));
        assert!(refused.is_empty());
        let moved = BackgroundMove {
            cwd: "/project".to_owned(),
            from_agent_session_id: "agent-1".to_owned(),
            to_agent_session_id: "agent-2".to_owned(),
            cli_target: None,
            transcript_path: None,
        };
        assert!(Bare.confirm_background_move(moved).is_none());
        assert!(!Bare.paste_queues_mid_turn());
        assert!(Bare.long_paste_shown_as().is_none());
        assert!(Bare.usage_reader().is_none());
        assert!(Bare.prompt_end_keys().is_empty());
        assert!(Bare.screen_blocker().is_none());
        assert!(!Bare.may_approve_plan_tool("ExitPlanMode"));
    }
}
