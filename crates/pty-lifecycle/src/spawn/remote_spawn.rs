//! `remote-spawn.ts`: what a terminal on an SSH host starts with. Nothing of this computer goes there.

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_pty_output::process_tag::tag::add_task_process_tag;
use kangentic_remote_link::protocol::messages::HOST_LOGIN_SHELL;
use kangentic_shared_types::SpawnRemote;
use serde::Serialize;

use super::typed_launch::{TypedLaunch, TypedLaunchInput, build_typed_launch};
use crate::Platform;
use crate::agent_parser::AgentParser;

/// `REMOTE_HOST_PLATFORM`: every host runs Linux.
pub const REMOTE_HOST_PLATFORM: Platform = Platform::Linux;

/// `RemoteSpawnPlan`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSpawnPlan {
    pub host_id: String,
    /// Stands for the user's login shell, which the host fills in.
    pub file: &'static str,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: Environment,
    pub shell_name: String,
    pub console_close_is_graceful: bool,
}

/// `planRemoteSpawn(input, remote)`. `process_tag` is the task the terminal belongs to when it is not
/// `task_id`.
#[must_use]
pub fn plan_remote_spawn(
    task_id: &str,
    process_tag: Option<&str>,
    env: Option<&Environment>,
    agent: Option<&dyn AgentParser>,
    remote: &SpawnRemote,
) -> RemoteSpawnPlan {
    let mut env = env.cloned().unwrap_or_default();
    add_task_process_tag(&mut env, process_tag.unwrap_or(task_id), false, None);
    if env.get("TERM").is_none_or(String::is_empty) {
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
    }
    RemoteSpawnPlan {
        host_id: remote.host_id.clone(),
        file: HOST_LOGIN_SHELL,
        args: Vec::new(),
        cwd: remote.cwd.clone(),
        env,
        shell_name: remote.shell_name.clone(),
        console_close_is_graceful: console_close_is_graceful_on_host(agent),
    }
}

impl RemoteSpawnPlan {
    /// `typedLaunch(command, hostSessionDirectory)`: the line typed into the host's shell.
    #[must_use]
    pub fn typed_launch(&self, command: &str, host_session_directory: Option<&str>) -> TypedLaunch {
        build_typed_launch(&TypedLaunchInput {
            command,
            shell: &self.shell_name,
            session_directory: host_session_directory,
            platform: REMOTE_HOST_PLATFORM,
            batch_shim_launch: &|_| None,
            reassert_env: None,
            raw_command: false,
        })
    }
}

/// `consoleCloseIsGracefulOnHost(agentParser)`
#[must_use]
pub fn console_close_is_graceful_on_host(agent: Option<&dyn AgentParser>) -> bool {
    agent.is_some_and(|agent| agent.console_close_is_graceful(REMOTE_HOST_PLATFORM))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;
    use crate::testing::text::{expand, fold_all};

    struct Closed(Vec<Platform>);

    impl AgentParser for Closed {
        fn console_close_is_graceful(&self, platform: Platform) -> bool {
            self.0.contains(&platform)
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Task {
        task_id: String,
        process_tag: Option<String>,
        env: Option<Environment>,
    }

    #[test]
    fn plans_a_start_on_a_host_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "remote-spawn") {
            let task: Task = case.argument(0);
            let agent = case.argument::<Option<Vec<Platform>>>(4).map(Closed);
            let remote = SpawnRemote {
                host_id: "host-a".to_owned(),
                cwd: "/home/dev/api".to_owned(),
                shell_name: case.argument(1),
            };
            let plan = plan_remote_spawn(
                &task.task_id,
                task.process_tag.as_deref(),
                task.env.as_ref(),
                agent.as_ref().map(|agent| agent as &dyn AgentParser),
                &remote,
            );
            let directory: Option<String> = case.argument(3);
            let command = expand(&case.argument::<String>(2));
            let mut recorded = json!(plan);
            recorded["launch"] = json!(plan.typed_launch(&command, directory.as_deref()));
            case.assert_returns(&fold_all(recorded));
        }
    }
}
