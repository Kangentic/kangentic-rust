//! The variables that name the home of an agent's own account, and what the user's login shell sets.
//!
//! The original changes `process.env` as it starts. `change_process_environment` is that here, so each part of the core
//! that reads the variables later sees the same ones, and so does each program it starts.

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
use kangentic_app_core::shell_env::{ShellEnv, restore_shell_env};

#[derive(Clone)]
pub struct OwnHomes {
    /// What became of the variables. The accounts tell it.
    pub inherited: Arc<Mutex<InheritedHomes>>,
    accounts_root: String,
    variables: Arc<[HomeVariables]>,
}

impl OwnHomes {
    /// `dropInheritedAccountHomes`. An app that a session's terminal started has the home of that session's account.
    pub fn at_the_start(registry: &AgentRegistry, data_folder: &Path) -> Self {
        let platform = Platform::current();
        let homes = Self {
            inherited: Arc::default(),
            accounts_root: accounts_root_of(platform, &data_folder.to_string_lossy()),
            variables: home_variables(registry),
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

    /// `restoreShellEnv`, which does nothing on Windows.
    pub async fn ask_login_shell(&self, off_main: &OffMain) -> ShellEnv {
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
    pub fn adopt(&self, shell: ShellEnv) {
        change_process_environment(|environment| {
            if let Some(path) = shell.path {
                environment.insert("PATH".to_owned(), path);
            }
            self.lock().adopt_shell_homes(
                &SystemFiles,
                Platform::current(),
                environment,
                &shell.variables,
                &self.accounts_root,
                &self.variables,
            );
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
