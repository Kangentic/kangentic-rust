//! What a terminal's start and end ask of the agent that runs in it.

use std::rc::Rc;

use crate::Platform;
use crate::lifecycle::session_id_manager::SessionIdStrategy;
use crate::readers::session_history_reader::SessionHistoryHook;
use crate::readers::status_file_reader::StatusFileHook;

/// The part of an agent's adapter this crate reads. No code here asks which agent it is.
pub trait AgentParser {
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
}
