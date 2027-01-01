//! The home variables the app itself was started with.
//!
//! An app started from a session's terminal inherits the home of that session's account. The agent's own account
//! would then use that login, so such a variable is dropped before anything reads it.

use std::collections::HashSet;

use indexmap::IndexSet;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_agent_common::shared::path_containment::is_lexically_inside;
use kangentic_shared_domain::js;

use crate::homes::folder::is_inside_or_same;
use crate::words::words;

words! {
    /// Where the home of an agent's own account comes from.
    pub enum DefaultHomeOrigin {
        Builtin = "builtin",
        Inherited = "inherited",
        /// The variable named an account folder, so the usual home is used.
        InheritedIgnored = "inherited-ignored",
        LoginShell = "login-shell",
    }
}

/// An agent and the variables that name its home. Only an agent whose accounts are folders has any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeVariables {
    pub agent: String,
    pub variables: Vec<String>,
}

fn each_variable(sources: &[HomeVariables]) -> impl Iterator<Item = (&str, &str)> {
    sources.iter().flat_map(|source| {
        let variables = source.variables.iter();
        variables.map(|variable| (source.agent.as_str(), variable.as_str()))
    })
}

/// Every variable once.
#[must_use]
pub fn folder_home_variable_names(sources: &[HomeVariables]) -> Vec<String> {
    let names: IndexSet<&str> = each_variable(sources)
        .map(|(_, variable)| variable)
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

/// The value without the space around it, or `None` when nothing is left.
fn value_of<'value>(
    environment: &'value Environment,
    name: &str,
    platform: Platform,
) -> Option<&'value str> {
    variable(environment, name, platform)
        .map(js::trim)
        .filter(|value| !value.is_empty())
}

/// Deletes the variable, whose name has no case on Windows.
fn remove(environment: &mut Environment, name: &str, platform: Platform) {
    environment.retain(|key, _| {
        let is_it = if platform.is_windows() {
            key.eq_ignore_ascii_case(name)
        } else {
            key == name
        };
        !is_it
    });
}

fn names_account_folder(
    files: &(impl Files + ?Sized),
    platform: Platform,
    value: &str,
    accounts_root: &str,
) -> bool {
    is_inside_or_same(files, platform, value, accounts_root)
        || is_lexically_inside(value, accounts_root, platform)
}

/// What became of the home variables. The app makes one when it starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InheritedHomes {
    ignored_agents: HashSet<String>,
    login_shell_agents: HashSet<String>,
}

impl InheritedHomes {
    /// Takes each variable out that names an account folder of the app, and answers which those were. The app does
    /// this before it starts any process.
    pub fn drop_account_homes(
        &mut self,
        files: &(impl Files + ?Sized),
        platform: Platform,
        environment: &mut Environment,
        accounts_root: &str,
        sources: &[HomeVariables],
    ) -> Vec<String> {
        let mut dropped = Vec::new();
        for (agent, variable) in each_variable(sources) {
            let names_account = value_of(environment, variable, platform).is_some_and(|value| {
                platform.is_absolute(value)
                    && names_account_folder(files, platform, value, accounts_root)
            });
            if !names_account {
                continue;
            }
            remove(environment, variable, platform);
            dropped.push(variable.to_owned());
            self.ignored_agents.insert(agent.to_owned());
            tracing::warn!(
                "[ACCOUNTS] Ignoring an inherited {variable}: it names a Kangentic account folder, so {agent}'s own home is used"
            );
        }
        dropped
    }

    /// Takes over each variable that only the login shell sets, and answers which those were.
    pub fn adopt_shell_homes(
        &mut self,
        files: &(impl Files + ?Sized),
        platform: Platform,
        environment: &mut Environment,
        shell_values: &Environment,
        accounts_root: &str,
        sources: &[HomeVariables],
    ) -> Vec<String> {
        let mut adopted = Vec::new();
        for (agent, variable) in each_variable(sources) {
            let value = shell_values
                .get(variable)
                .map_or("", |value| js::trim(value));
            if value.is_empty()
                || value_of(environment, variable, platform).is_some()
                || !platform.is_absolute(value)
                || names_account_folder(files, platform, value, accounts_root)
            {
                continue;
            }
            // One that holds only space gives way.
            remove(environment, variable, platform);
            environment.insert(variable.to_owned(), value.to_owned());
            adopted.push(variable.to_owned());
            self.login_shell_agents.insert(agent.to_owned());
            tracing::info!(
                "[ACCOUNTS] Using {variable} from the login shell as {agent}'s own home, as its sessions do"
            );
        }
        adopted
    }

    #[must_use]
    pub fn origin(
        &self,
        agent: &str,
        home_variables: &[String],
        environment: &Environment,
        platform: Platform,
    ) -> DefaultHomeOrigin {
        let is_set = home_variables
            .iter()
            .any(|variable| value_of(environment, variable, platform).is_some());
        if is_set && self.login_shell_agents.contains(agent) {
            DefaultHomeOrigin::LoginShell
        } else if self.ignored_agents.contains(agent) {
            DefaultHomeOrigin::InheritedIgnored
        } else if is_set {
            DefaultHomeOrigin::Inherited
        } else {
            DefaultHomeOrigin::Builtin
        }
    }
}
