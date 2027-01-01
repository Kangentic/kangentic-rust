//! `child-env.ts`: the environment a child process gets.
//!
//! Chromium names its crash pipe in an environment variable, and a child that inherits it and is Chromium
//! itself reports its crashes into the app. On Linux the installed package names its sandbox helper to a version in the
//! home folder, and no other Chromium may run that one. Every child is started without the two.

use std::sync::{PoisonError, RwLock};

use indexmap::IndexMap;

use crate::Platform;

/// Environment variables in the order they were set. Two names that differ only in case can both be here,
/// as they can in the original.
pub type Environment = IndexMap<String, String>;

/// The variable Chromium sets in the app's main process on Windows.
pub const CRASHPAD_PIPE_NAME_ENV_KEY: &str = "CHROME_CRASHPAD_PIPE_NAME";

/// Where Chromium on Linux looks for the program that shuts its pages in.
pub const SANDBOX_HELPER_ENV_KEY: &str = "CHROME_DEVEL_SANDBOX";

/// Whether the path names the helper of this app or of the Electron app. The first has it beside its browser, the second beside
/// its program. A build under another name has a name that begins in the same way.
#[must_use]
pub fn is_own_sandbox_helper(path: &str) -> bool {
    let Some(folder) = path.strip_suffix("/chrome-sandbox") else {
        return false;
    };
    let folder = folder.strip_suffix("/chromium").unwrap_or(folder);
    let name = folder.rsplit_once('/').map(|(_, name)| name);
    let rest = name.and_then(|name| name.strip_prefix("Kangentic"));
    rest.is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_alphabetic()))
}

/// `withoutOwnProcessVariables(environment)`: a copy without the pipe's name, in any spelling, and without our own sandbox
/// helper. One that the user named for a browser of their own stays.
#[must_use]
pub fn without_own_process_variables(environment: &Environment) -> Environment {
    let mut kept = environment.clone();
    kept.retain(|key, value| {
        key.to_uppercase() != CRASHPAD_PIPE_NAME_ENV_KEY
            && !(key == SANDBOX_HELPER_ENV_KEY && is_own_sandbox_helper(value))
    });
    kept
}

/// `childProcessEnv(overrides)` over a given environment. An override of `None` takes the variable away.
#[must_use]
pub fn child_process_env_over<'a>(
    environment: &Environment,
    overrides: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Environment {
    let mut merged = environment.clone();
    for (key, value) in overrides {
        match value {
            Some(value) => {
                merged.insert(key.to_owned(), value.to_owned());
            }
            None => {
                merged.shift_remove(key);
            }
        }
    }
    without_own_process_variables(&merged)
}

/// `childProcessEnv(overrides)`: this process's environment with the overrides on top.
#[must_use]
pub fn child_process_env<'a>(
    overrides: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Environment {
    child_process_env_over(&process_environment(), overrides)
}

/// What the app made of its variables. `None` until it changes one.
static CHANGED: RwLock<Option<Environment>> = RwLock::new(None);

/// `process.env`, without the entries Windows keeps for itself, whose names start with `=`.
#[must_use]
pub fn process_environment() -> Environment {
    let changed = CHANGED.read().unwrap_or_else(PoisonError::into_inner);
    changed.clone().unwrap_or_else(started_with)
}

/// `process.env[name] = value` and `delete process.env[name]`, for all that asks [`process_environment`]. The variables
/// of the process itself stay, because no other thread may read them while they change.
pub fn change_process_environment(change: impl FnOnce(&mut Environment)) {
    let mut changed = CHANGED.write().unwrap_or_else(PoisonError::into_inner);
    let mut environment = changed.take().unwrap_or_else(started_with);
    change(&mut environment);
    *changed = Some(environment);
}

fn started_with() -> Environment {
    std::env::vars_os()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .filter(|(key, _)| !key.starts_with('='))
        .collect()
}

/// `process.env[name]`, which on Windows finds a name in any case.
#[must_use]
pub fn variable<'a>(
    environment: &'a Environment,
    name: &str,
    platform: Platform,
) -> Option<&'a str> {
    let exact = environment.get(name).map(String::as_str);
    if !platform.is_windows() {
        return exact;
    }
    let in_any_case = || {
        let mut entries = environment.iter();
        let found = entries.find(|(key, _)| key.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    };
    exact.or_else(in_any_case)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_there_for_everybody_who_asks_later() {
        const NAME: &str = "KANGENTIC_TEST_OF_A_CHANGE";
        assert_eq!(process_environment().get(NAME), None);
        change_process_environment(|environment| {
            drop(environment.insert(NAME.to_owned(), "one".to_owned()))
        });
        assert_eq!(process_environment()[NAME], "one");
        change_process_environment(|environment| drop(environment.shift_remove(NAME)));
        assert_eq!(process_environment(), started_with());
    }

    #[test]
    fn drops_the_pipe_name_as_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "without-crashpad-pipe-name")
        {
            // A value that is not set arrives as a missing key, and the original drops it as well.
            case.assert_returns(&without_own_process_variables(&case.argument(0)));
        }
    }

    #[test]
    fn no_child_gets_our_own_sandbox_helper() {
        const NAME: &str = "newer/without-own-process-variables";
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), NAME) {
            case.assert_returns(&without_own_process_variables(&case.argument(0)));
        }
        // The Electron app knows none of these.
        for ours in [
            "/usr/lib/Kangentic/chromium/chrome-sandbox",
            "/usr/lib/KangenticPort/chromium/chrome-sandbox",
        ] {
            assert!(is_own_sandbox_helper(ours), "{ours}");
        }
        for other in [
            "/usr/lib/chromium/chromium/chrome-sandbox",
            "/home/dev/Kangentic-fork/chromium/chrome-sandbox",
            "/usr/lib/Kangentic/chromium",
            "chrome-sandbox",
        ] {
            assert!(!is_own_sandbox_helper(other), "{other}");
        }
    }

    #[test]
    fn lays_the_overrides_over_the_environment_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "child-process-env") {
            let overrides: Vec<(String, Option<String>)> = case.argument(1);
            let overrides = overrides
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_deref()));
            case.assert_returns(&child_process_env_over(&case.argument(0), overrides));
        }
    }
}
