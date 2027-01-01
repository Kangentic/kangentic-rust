//! `typed-launch-input.ts`: the typed line of a start on this computer, from what the start was asked with.

use std::cell::OnceCell;

use kangentic_agent_common::agent::cli::npm_shim_target::{NpmShims, batch_shim_environment_of};
use kangentic_agent_common::shared::child_env::Environment;

use super::account_home_env::account_home_env_of;
use super::typed_launch::{TypedLaunch, TypedLaunchInput, build_typed_launch};
use crate::Platform;
use crate::agent_parser::AgentParser;

/// What a start was asked with, as far as its typed line depends on it.
#[derive(Clone, Copy)]
pub struct TypedLaunchSource<'a> {
    /// `None` for a command of the user's own, which is typed as they wrote it.
    pub agent: Option<&'a dyn AgentParser>,
    pub env: Option<&'a Environment>,
    pub status_output_path: Option<&'a str>,
    pub events_output_path: Option<&'a str>,
}

impl TypedLaunchSource<'_> {
    /// `buildTypedLaunch(typedLaunchInput(input, command, shell))`
    #[must_use]
    pub fn typed_launch(
        &self,
        command: &str,
        shell: &str,
        platform: Platform,
        shims: &NpmShims<'_>,
    ) -> TypedLaunch {
        let paths = [self.status_output_path, self.events_output_path];
        let output_path = paths.into_iter().flatten().find(|path| !path.is_empty());
        let session_directory = output_path.map(|path| platform.dirname(path));
        // Read once, and only for a start that has a shim to get past.
        let shim_environment = OnceCell::new();
        let batch_shim_launch = |shim_path: &str| {
            let environment = shim_environment.get_or_init(|| batch_shim_environment_of(self.env));
            shims.direct_launch_of_batch_shim(shim_path, environment)
        };
        build_typed_launch(&TypedLaunchInput {
            command,
            shell,
            session_directory: session_directory.as_deref(),
            platform,
            batch_shim_launch: &batch_shim_launch,
            reassert_env: account_home_env_of(self.agent, self.env).as_ref(),
            raw_command: self.agent.is_none(),
        })
    }

    /// `unreadShimStartOf(input)`: what becomes of a start whose `.cmd` cannot be read past, or `None` when
    /// that is not so.
    #[must_use]
    pub fn unread_shim_start(
        &self,
        command: &str,
        shell: &str,
        on_host: bool,
        platform: Platform,
        shims: &NpmShims<'_>,
    ) -> Option<UnreadShimStart> {
        if on_host {
            return None;
        }
        let typed_launch = self.typed_launch(command, shell, platform, shims);
        if typed_launch.refused_shim_path.is_some() {
            return Some(UnreadShimStart::Refused);
        }
        typed_launch
            .through_unread_shim
            .then_some(UnreadShimStart::Runs)
    }
}

/// `UnreadShimStart`
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UnreadShimStart {
    Refused,
    Runs,
}

#[cfg(test)]
mod tests {
    use crate::testing::disk::MemoryDisk;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;
    use crate::testing::text::{expand, fold_all};

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded {
        home_env_vars: Option<Vec<String>>,
        #[serde(default)]
        no_agent: bool,
        env: Option<Environment>,
        status_output_path: Option<String>,
        events_output_path: Option<String>,
        command: String,
        shell: String,
    }

    impl AgentParser for Recorded {
        fn account_home_env_vars(&self) -> Option<Vec<String>> {
            self.home_env_vars.clone()
        }
    }

    #[test]
    fn types_a_start_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "typed-launch-input")
        {
            let recorded: Recorded = case.argument(0);
            let source = TypedLaunchSource {
                agent: (!recorded.no_agent).then_some(&recorded),
                env: recorded.env.as_ref(),
                status_output_path: recorded.status_output_path.as_deref(),
                events_output_path: recorded.events_output_path.as_deref(),
            };
            let files = MemoryDisk::new(case.files());
            let shims = NpmShims::new(&files, Platform::Windows);
            let command = expand(&recorded.command);
            let built = source.typed_launch(&command, &recorded.shell, Platform::Windows, &shims);
            let unread = (!recorded.no_agent).then(|| {
                [false, true].map(|on_host| {
                    source.unread_shim_start(
                        &command,
                        &recorded.shell,
                        on_host,
                        Platform::Windows,
                        &shims,
                    )
                })
            });
            case.assert_returns(&fold_all(json!({ "built": built, "unread": unread })));
        }
    }
}
