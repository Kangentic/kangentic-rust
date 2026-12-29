//! What the running app is made of, for whoever joins it: the server and the messages of its agents, the updater's look at
//! the sessions, the tools for developers, and the way of other threads to the main one.

pub mod developer;
pub mod hops;
pub mod outside;
pub mod sessions;
pub mod tasks_of_app;
pub mod tool_server;
pub mod updates;

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_config::config::Values;
use serde_json::Value;

use crate::shell_env::ShellEnv;

/// The identity of an installed port. It is never the one of the app it is measured against.
pub const APP_ID: &str = "com.kangentic.port";

/// `ABANDONED_LAUNCHES_FILE_PATH`
pub const ABANDONED_LAUNCHES_FILE: &str = "abandoned-launches.json";

/// A setting that is on unless the user turned it off.
fn is_on(settings: &Values, key: &str) -> bool {
    settings.get(key) != Some(&Value::Bool(false))
}

/// `process.env.PATH = path`, and the homes the shell names.
pub fn take_shell(
    environment: &mut Environment,
    shell: ShellEnv,
    adopt_homes: impl FnOnce(&mut Environment, &Environment),
) {
    if let Some(path) = shell.path {
        environment.insert("PATH".to_owned(), path);
    }
    adopt_homes(environment, &shell.variables);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_accounts::inherited_home::{HomeVariables, InheritedHomes};
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::files::SystemFiles as NodeFiles;
    use serde_json::json;

    #[test]
    fn the_shell_gives_its_path_and_the_homes_only_it_names() {
        let mut environment = Environment::from([("PATH".to_owned(), "/usr/bin".to_owned())]);
        let sources = [HomeVariables {
            agent: "claude".to_owned(),
            variables: vec!["CLAUDE_CONFIG_DIR".to_owned()],
        }];
        let shell = ShellEnv {
            path: Some("/opt/bin:/usr/bin".to_owned()),
            variables: [(
                "CLAUDE_CONFIG_DIR".to_owned(),
                "/home/dev/claude".to_owned(),
            )]
            .into_iter()
            .collect(),
        };
        let mut homes = InheritedHomes::default();
        take_shell(&mut environment, shell, |environment, values| {
            homes.adopt_shell_homes(
                &NodeFiles,
                Platform::Linux,
                environment,
                values,
                "/home/dev/app/accounts",
                &sources,
            );
        });
        assert_eq!(environment["PATH"], "/opt/bin:/usr/bin");
        assert_eq!(environment["CLAUDE_CONFIG_DIR"], "/home/dev/claude");

        // A shell that answered nothing changes nothing.
        let before = environment.clone();
        let silent = ShellEnv {
            path: None,
            variables: [].into_iter().collect(),
        };
        take_shell(&mut environment, silent, |_, _| {});
        assert_eq!(environment, before);
    }

    #[test]
    fn a_setting_is_on_until_the_user_turns_it_off() {
        let settings = |value: Value| value.as_object().unwrap().clone();
        assert!(is_on(&settings(json!({})), "stayAwake"));
        assert!(is_on(&settings(json!({ "stayAwake": null })), "stayAwake"));
        assert!(!is_on(
            &settings(json!({ "stayAwake": false })),
            "stayAwake"
        ));
    }
}
