//! That the tools ask the Design agents of the app about the right task. The agents are the made-up ones of the
//! tests of the artifacts.

#[path = "../../../../artifacts/tests/design/artifact_app.rs"]
#[expect(dead_code, reason = "this test needs little of it")]
mod artifact_app;
#[path = "../../../../artifacts/tests/design/design_agent_app.rs"]
#[expect(dead_code, reason = "this test needs little of it")]
mod design_agent_app;
#[path = "../../../../diagnostics/tests/recordings/memory.rs"]
#[expect(dead_code, reason = "this test needs little of it")]
mod memory;

/// What the made-up agents take from the tests of the facts about a Design agent.
mod design_agent_facts {
    use std::sync::Arc;

    use kangentic_agent_common::Platform;
    use kangentic_agent_common::agent::cli_target::{CliTargets, WslShellSpec, WslTags};
    use kangentic_agent_common::agent::wsl_distro::WslDistros;
    use kangentic_agent_common::clock::SystemClock;
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_agent_common::shared::child_env::Environment;
    use kangentic_agent_common::utility_process::off_main_cli::OffMain;
    use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;

    /// Nothing here may start a program.
    pub(super) struct NoProcesses;

    impl Processes for NoProcesses {
        fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
            unreachable!("a test started {command}")
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            unreachable!("a test signalled a process")
        }
    }

    struct NoTags;

    impl WslTags for NoTags {
        fn list_in_wsl_env(
            &self,
            environment: Environment,
            _: &[String],
            _: Option<&str>,
        ) -> Environment {
            environment
        }

        fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
            None
        }

        fn parse_default_distro(&self, _output: &str) -> Option<String> {
            None
        }
    }

    /// The places of a CLI, with no distro running.
    pub(super) fn cli_targets() -> Arc<CliTargets> {
        let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), Platform::Windows, None));
        let nothing_runs = Arc::new(|_args, _timeout| {
            let none = ExecOutput {
                stdout: String::new(),
                stderr: String::new(),
            };
            Box::pin(async move { Ok(none) }) as _
        });
        let distros = Arc::new(WslDistros::new(nothing_runs, Arc::new(SystemClock)));
        Arc::new(CliTargets::new(
            off_main,
            distros,
            Arc::new(NoTags),
            Platform::Windows,
        ))
    }
}

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::{BoxFuture, ready};
use kangentic_agent_mcp_http::steering_tools::{DesignAgent, DesignPaste, PasteDesign};
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::design_agent::send::{DesignAgentGateway, DesignSend};
use kangentic_artifacts::artifacts::outside::{BriefAbout, DesignDeliveries, WireframeBoard};
use kangentic_shared_types::Project;
use tokio::sync::oneshot;

use self::artifact_app::PROJECT;
use self::design_agent_app::Rig;

/// A message is on its way to the Design agent of the task `waited-for` of the project, and to no other.
struct OneOnItsWay;

#[async_trait]
impl DesignDeliveries for OneOnItsWay {
    fn in_flight(&self, project_id: &str, task_id: &str) -> bool {
        (project_id, task_id) == (PROJECT, "waited-for")
    }

    fn take_turn(&self, _: &str, _: &str) -> BoxFuture<'static, Box<dyn Send>> {
        Box::pin(ready(Box::new(()) as Box<dyn Send>))
    }

    async fn kit_line(&self, _: &str) -> Option<String> {
        None
    }

    async fn serve_line(&self, _: &str, _: &str) -> Option<String> {
        None
    }

    async fn newest_wireframe_boards(
        &self,
        _: &Project,
        _: &str,
    ) -> Result<Vec<WireframeBoard>, ArtifactError> {
        Ok(Vec::new())
    }

    fn brief_message(&self, message: &str, _: &BriefAbout<'_>) -> String {
        message.to_owned()
    }

    fn close_task_builds(&self, _: &str, _: &str) {}
}

#[tokio::test]
async fn the_design_agent_is_asked_about_the_named_task_of_the_named_project() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let gateway = DesignAgentGateway::new(rig.agents.clone(), Arc::new(OneOnItsWay));
    let tools: &dyn DesignAgent = &gateway;

    assert!(tools.arriving(PROJECT, "waited-for"));
    assert!(!tools.arriving("waited-for", PROJECT));

    assert_eq!(tools.live_session(&task), None);
    let send = DesignSend {
        project_id: PROJECT.to_owned(),
        task_id: task.clone(),
        message: "Draw the settings page.".to_owned(),
    };
    let (pasted, session) = oneshot::channel();
    // The paste never ends, so the agent stays up while it is asked about.
    let paste: PasteDesign = Box::new(move |paste: DesignPaste| {
        pasted.send(paste.session_id).unwrap();
        Box::pin(std::future::pending())
    });
    let sending = tokio::spawn(tools.deliver(send, paste));
    let session = session.await.unwrap();
    assert_eq!(tools.live_session(&task), Some(session));
    assert_eq!(tools.live_session("another-task"), None);
    sending.abort();
}
