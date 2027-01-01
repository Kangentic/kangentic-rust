//! The environment of a terminal on this computer.

use std::collections::HashSet;

use kangentic_agent_common::agent::hooks::hook_utils::EVENTS_PATH_ENVIRONMENT_VARIABLE as EVENTS_PATH_ENV;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WSL_HOOK_DIRECTORY_ENV, wsl_hook_paths,
};
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_pty_output::process_tag::tag::{
    TASK_PROCESS_TAG_ENV, add_task_process_tag, list_in_wslenv,
};

use crate::Platform;
use crate::spawn::pty_spawn::{SPAWN_SETTABLE_KEYS, build_spawn_env};

/// `HYPERLINK_ENV_KEY`
const HYPERLINK_ENV_KEY: &str = "FORCE_HYPERLINK";
const WSLENV: &str = "WSLENV";

pub(super) struct LocalEnvironment<'a> {
    /// The app's own.
    pub inherited: &'a Environment,
    /// What the adapter sets for this session.
    pub own: Option<&'a Environment>,
    /// What the agent's `.cmd` sets, when its program is started without it.
    pub shim: Option<&'a Environment>,
    pub shim_unset: Option<&'a [String]>,
    pub events_path: Option<&'a str>,
    pub process_tag: &'a str,
    pub is_wsl_shell: bool,
    /// The agent's CLI is installed in the distro, and is not a Windows one started from its shell.
    pub is_cli_in_distro: bool,
    pub platform: Platform,
}

/// `isKangenticPtyName(name)`: a shim may not change these.
fn is_kangentic_name(name: &str) -> bool {
    [TASK_PROCESS_TAG_ENV, EVENTS_PATH_ENV].contains(&name.to_uppercase().as_str())
}

pub(super) fn local_environment(start: &LocalEnvironment<'_>) -> Environment {
    let shim: Environment = start
        .shim
        .into_iter()
        .flatten()
        .filter(|(name, _)| !is_kangentic_name(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let unset: HashSet<String> = start
        .shim_unset
        .into_iter()
        .flatten()
        .filter(|name| !is_kangentic_name(name))
        .map(|name| name.to_uppercase())
        .collect();
    // Windows reads a name in any case, so a name the shim has a say in goes in any case.
    let shim_names: HashSet<String> = shim.keys().map(|name| name.to_uppercase()).collect();
    let is_shims = |name: &str| {
        let name = name.to_uppercase();
        shim_names.contains(&name) || unset.contains(&name)
    };
    let own = start.own.into_iter().flatten();
    let mut environment: Environment = own
        .filter(|(name, _)| !is_shims(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let shim_keys: Vec<String> = shim.keys().cloned().collect();
    environment.extend(shim);

    if let Some(events_path) = start.events_path {
        environment.insert(EVENTS_PATH_ENV.to_owned(), events_path.to_owned());
    }
    let inherited_wslenv = variable(start.inherited, WSLENV, start.platform);
    add_task_process_tag(
        &mut environment,
        start.process_tag,
        start.is_wsl_shell,
        inherited_wslenv,
    );
    if start.is_wsl_shell {
        share_with_distro(&mut environment, start, inherited_wslenv);
    }

    let mut environment = build_spawn_env(start.inherited, Some(&environment), &shim_keys);
    if !unset.is_empty() {
        environment.retain(|name, _| !unset.contains(&name.to_uppercase()));
    }
    environment
}

/// Lists what the agent needs in `WSLENV`. A variable that is not in it stays on the Windows side.
fn share_with_distro(
    environment: &mut Environment,
    start: &LocalEnvironment<'_>,
    inherited_wslenv: Option<&str>,
) {
    let renderer_keys = SPAWN_SETTABLE_KEYS.into_iter().chain([HYPERLINK_ENV_KEY]);
    let renderer_keys: Vec<&str> = renderer_keys
        .filter(|key| environment.contains_key(*key))
        .collect();
    list_in_wslenv(environment, &renderer_keys, inherited_wslenv, "u");
    if !start.is_cli_in_distro {
        return;
    }
    let own_keys = start.own.into_iter().flat_map(Environment::keys);
    let own_keys: Vec<&str> = own_keys
        .map(String::as_str)
        .filter(|key| *key != WSLENV)
        .collect();
    list_in_wslenv(environment, &own_keys, inherited_wslenv, "u");
    if let Some(events_path) = start.events_path {
        let session_directory = start.platform.dirname(events_path);
        let hooks = wsl_hook_paths(&session_directory, start.platform).directory;
        environment.insert(WSL_HOOK_DIRECTORY_ENV.to_owned(), hooks);
        // Paths, which the distro reads in its own form.
        let paths = [EVENTS_PATH_ENV, WSL_HOOK_DIRECTORY_ENV];
        list_in_wslenv(environment, &paths, inherited_wslenv, "up");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows reads a variable in any case, and a recording cannot hold one: it depends on the computer it is
    /// made on.
    #[test]
    fn what_the_app_shares_with_a_distro_is_found_in_any_case() {
        for (platform, expected) in [(Platform::Windows, "OUTER/u:"), (Platform::Linux, "")] {
            let inherited = Environment::from([("WslEnv".to_owned(), "OUTER/u".to_owned())]);
            let environment = local_environment(&LocalEnvironment {
                inherited: &inherited,
                own: None,
                shim: None,
                shim_unset: None,
                events_path: None,
                process_tag: "task-1",
                is_wsl_shell: true,
                is_cli_in_distro: false,
                platform,
            });
            let shared = format!("{expected}{TASK_PROCESS_TAG_ENV}/u");
            assert_eq!(environment[WSLENV], shared, "{platform:?}");
        }
    }
}
