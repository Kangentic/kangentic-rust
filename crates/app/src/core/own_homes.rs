//! The variables that name the home of an agent's own account, and what the user's login shell sets.
//!
//! The original changes `process.env` as it starts. `change_process_environment` is that here, so each part of the core
//! that reads the variables later sees the same ones. A program gets them only when it is started with
//! `process_environment`, because the variables that the system keeps for this process do not change.
//!
//! The original waits for the login shell before it opens its window. Here the board does not wait, and
//! [`OwnHomes::settled`] holds what comes after it: the services, a look for an agent's program, a plain shell, the
//! accounts and the search's worker.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_accounts::folder::accounts_root_of;
use kangentic_accounts::inherited_home::{HomeVariables, InheritedHomes, folder_home_variable_names};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::{change_process_environment, process_environment};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_app_core::running::take_shell;
use kangentic_app_core::shell_env::{ShellEnv, restore_shell_env};
use tokio::sync::OnceCell;

#[derive(Clone)]
pub struct OwnHomes {
    /// What became of the variables. The accounts tell it.
    pub inherited: Arc<Mutex<InheritedHomes>>,
    accounts_root: String,
    variables: Arc<[HomeVariables]>,
    login_shell: Arc<LoginShell>,
}

/// The one question to the user's login shell.
struct LoginShell {
    /// Starts it. None where the core may start no such program.
    off_main: Option<Arc<OffMain>>,
    answered: OnceCell<()>,
}

impl OwnHomes {
    /// `dropInheritedAccountHomes`. An app that a session's terminal started has the home of that session's account.
    ///
    /// `login_shell` starts the shell. No other part has the same one, because theirs start programs in the terminals'
    /// process, which has to begin with what the shell says.
    pub fn at_the_start(
        registry: &AgentRegistry,
        data_folder: &Path,
        login_shell: Option<Arc<OffMain>>,
    ) -> Self {
        let platform = Platform::current();
        let homes = Self {
            inherited: Arc::default(),
            accounts_root: accounts_root_of(platform, &data_folder.to_string_lossy()),
            variables: home_variables(registry),
            login_shell: Arc::new(LoginShell {
                off_main: login_shell,
                answered: OnceCell::new(),
            }),
        };
        change_process_environment(|environment| {
            homes.lock().drop_account_homes(
                &SystemFiles,
                platform,
                environment,
                &homes.accounts_root,
                &homes.variables,
            );
        });
        homes
    }

    fn lock(&self) -> MutexGuard<'_, InheritedHomes> {
        self.inherited.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether nobody has to wait for the login shell.
    pub fn are_settled(&self) -> bool {
        self.login_shell.off_main.is_none() || self.login_shell.answered.initialized()
    }

    /// Comes back once the variables are the ones the app goes on with. The first to ask has the login shell asked, and
    /// all others wait for the same answer. A shell that fails or takes too long changes nothing.
    pub async fn settled(&self) {
        let Some(off_main) = &self.login_shell.off_main else {
            return;
        };
        let answer = self.login_shell.answered.get_or_init(|| async {
            let shell = self.ask_login_shell(off_main).await;
            self.adopt(shell);
        });
        answer.await;
    }

    /// `restoreShellEnv`, which does nothing on Windows.
    async fn ask_login_shell(&self, off_main: &OffMain) -> ShellEnv {
        let names = folder_home_variable_names(&self.variables);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let run = |program: String, arguments: Vec<String>, options| async move {
            off_main.exec_file_async(&program, &arguments, options).await
        };
        // The helper of `node-pty` keeps a shell away from Crashpad, and the port has neither.
        let no_helper = || None;
        restore_shell_env(
            &names,
            &process_environment(),
            Platform::current(),
            no_helper,
            run,
        )
        .await
    }

    /// `process.env.PATH = merged` and `adoptShellHomeVariables`.
    fn adopt(&self, shell: ShellEnv) {
        change_process_environment(|environment| {
            take_shell(environment, shell, |environment, variables| {
                self.lock().adopt_shell_homes(
                    &SystemFiles,
                    Platform::current(),
                    environment,
                    variables,
                    &self.accounts_root,
                    &self.variables,
                );
            });
        });
    }
}

/// Of each agent whose accounts are folders.
fn home_variables(registry: &AgentRegistry) -> Arc<[HomeVariables]> {
    let of_agent = |name: &str| match registry.get(name)?.accounts()? {
        AgentAccountSupport::Folder(support) => Some(HomeVariables {
            agent: name.to_owned(),
            variables: support.home_env_vars,
        }),
        AgentAccountSupport::KeyFile(_) => None,
    };
    registry.list().into_iter().filter_map(of_agent).collect()
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::shared::inherited_session::is_of_a_session;
    use kangentic_run_guard::RunGuard;

    use super::super::agents::{AgentSide, NothingStarts};
    use super::super::starting::Starting;
    use super::*;

    /// A preview is started from an agent's terminal, and its own agents must not get that agent's account.
    #[tokio::test]
    async fn a_preview_drops_the_home_of_every_agent() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
        let homes = home_variables(&known.registry);
        assert!(!homes.is_empty());
        for name in homes.iter().flat_map(|home| &home.variables) {
            assert!(is_of_a_session(name), "{name} stays");
        }
    }
}
