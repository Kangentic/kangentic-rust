//! What a terminal's start and end ask of the agent that runs in it.

use std::rc::Rc;

use kangentic_activity_tracking::SessionParser;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    RemoteResumeSeed, SessionUsageModel, SpawnFolderTrust, SpawnHookTrust, SpawnPluginMajor,
    StoredCliTarget,
};

use crate::Platform;
use crate::lifecycle::adapter_lifecycle::SessionContext;
use crate::lifecycle::session_id_manager::SessionIdStrategy;
use crate::readers::session_history_reader::SessionHistoryHook;
use crate::readers::status_file_reader::StatusFileHook;

/// The part of an agent's adapter this crate reads. No code here asks which agent it is.
pub trait AgentParser {
    /// `adapter.name`, for a start that did not name its agent.
    fn name(&self) -> Option<String> {
        None
    }

    /// The part of the adapter the session's telemetry reads.
    fn session_parser(&self) -> Option<Rc<dyn SessionParser>> {
        None
    }

    /// `runtime.sessionId`: how the agent's own session id is found. `None` when it has none to find.
    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        None
    }

    /// `runtime.statusFile`: how the files its hooks write are read. `None` when it has no such hooks.
    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        None
    }

    /// `runtime.sessionHistory`: how its own history file is read. `None` when that is not read.
    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        None
    }

    /// `accounts.homeEnvVars` of an agent whose accounts are folders: the variables that name an account's
    /// folder. `None` when its accounts are kept another way, or it has none.
    fn account_home_env_vars(&self) -> Option<Vec<String>> {
        None
    }

    /// `consoleCloseIsGraceful`: whether the agent ends cleanly on this platform when its console closes.
    /// Only a platform it was measured on answers yes.
    fn console_close_is_graceful(&self, _platform: Platform) -> bool {
        false
    }

    /// `resumePromptDelivery === 'no-resume'`: a pause ends the agent's conversation for good.
    fn pause_loses_conversation(&self) -> bool {
        false
    }

    /// `backgroundCommands !== undefined`
    fn reports_background_commands(&self) -> bool {
        false
    }

    fn reports_agent_start(&self) -> bool {
        false
    }

    /// Its hooks are run with the `node` on PATH.
    fn hooks_run_node(&self) -> bool {
        false
    }

    /// What was noted when the session's command was built. Each is read once.
    fn take_spawn_hook_trust(&self, _session_id: &str) -> Option<SpawnHookTrust> {
        None
    }

    fn take_spawn_folder_trust(&self, _session_id: &str) -> Option<SpawnFolderTrust> {
        None
    }

    fn take_spawn_plugin_major(&self, _session_id: &str) -> Option<SpawnPluginMajor> {
        None
    }

    /// The model a command asks for, which the session shows until the agent names one itself.
    fn configured_model_from_command(&self, _command: &str) -> Option<SessionUsageModel> {
        None
    }

    /// Starts what the adapter does beside a running session, and returns what ends it.
    fn attach_session(&self, _context: SessionContext) -> Option<Box<dyn FnOnce()>> {
        None
    }

    /// Takes the session's hooks out of the folder its command was built for.
    ///
    /// # Errors
    /// When a file could not be read or written.
    fn remove_hooks(&self, _directory: &str, _session_id: &str) -> Result<(), Caught> {
        Ok(())
    }

    /// The files beside the usual ones that an SSH host sends back while the session runs.
    fn remote_session_files(&self) -> Vec<String> {
        Vec::new()
    }

    /// The folder an SSH host copies before the agent resumes there.
    fn remote_resume_seed(
        &self,
        _agent_session_id: &str,
        _cli_target: &StoredCliTarget,
        _session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::AgentParser;

    struct Bare;

    impl AgentParser for Bare {}

    #[test]
    fn an_agent_that_declares_nothing_has_no_id_to_look_for_and_no_files_to_read() {
        assert!(Bare.session_parser().is_none());
        assert!(Bare.session_id().is_none());
        assert!(Bare.status_file().is_none());
        assert!(Bare.session_history().is_none());
        assert!(!Bare.pause_loses_conversation());
    }
}
