//! What a move tells an agent of the task's attached files, when the agent works on a host.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_launch::board_prompts::{PromptProject, PromptVarsHost, VarsFailure};
use kangentic_agent_launch::prompt::{
    RemoteAgentPaths, TaskVarsHost, TemplateVars, WorkflowLines, WorkflowXmlInput,
};
use kangentic_remote_hosts::files::host_transfer::{HOST_NOT_AVAILABLE, ProjectHosts};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{ProjectRemote, Task};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::bench::Bench;
use super::world::{FakeApp, World};
use crate::task_move::outside::MoveVariables;
use crate::task_move::parts_in_app::AppMoveVariables;

/// What the variables of a move would ask. Nothing here asks.
struct NoVars;

impl TaskVarsHost for NoVars {
    fn remote_paths(&self, _: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        None
    }

    fn issue_link_servers(&self) -> IssueLinkServers {
        IssueLinkServers::default()
    }

    fn design_guide_block(&self, _: &str) -> String {
        String::new()
    }

    fn workflow_lines(&self) -> WorkflowLines<'_> {
        WorkflowLines {
            needs_owner: "",
            no_changes: "",
        }
    }
}

impl PromptVarsHost for NoVars {
    fn project(&self, _: &str) -> Result<Option<PromptProject>, VarsFailure> {
        Ok(None)
    }

    fn default_base_branch(&self, _: Option<&str>) -> String {
        String::new()
    }

    fn attachment_paths(&self, _: &str, _: &str) -> Result<Vec<String>, VarsFailure> {
        Ok(Vec::new())
    }

    fn dev_port(&self, _: &str) -> Option<u16> {
        None
    }

    fn workflow_facts(&self, _: &Task, _: &str) -> Option<WorkflowXmlInput> {
        None
    }

    fn design_guide(&self, _: Option<&str>) -> Option<String> {
        None
    }
}

/// `withAttachmentsOnHost` in a move: an agent on a host that cannot be reached is told which of the task's files it
/// cannot read. A project on this computer keeps the paths it has.
#[tokio::test]
async fn a_move_tells_an_agent_on_a_host_which_attachments_did_not_get_there() {
    let bench = Bench::new();
    let world: World = serde_json::from_value(json!({})).unwrap();
    let fake = FakeApp::new(&bench, world);
    let variables = AppMoveVariables {
        host: Rc::new(NoVars),
        repos: fake.repos(),
        hosts: ProjectHosts {
            platform: Platform::Linux,
            remote_of_project: Arc::new(|path: &str| {
                Ok((path == "/far").then(|| ProjectRemote {
                    host_id: "h".to_owned(),
                    path: "/srv/repo".to_owned(),
                }))
            }),
            access: Arc::new(|_| None),
        },
        disk: Arc::new(SystemFiles),
    };
    let files = ["/far/.kangentic/a.png".to_owned()];
    for (project, is_far) in [("/far", true), ("/here", false)] {
        // The prompt of an agent on the host names the file by the path it has there.
        let text = if is_far {
            "\n/srv/repo/.kangentic/a.png".to_owned()
        } else {
            "\n/far/.kangentic/a.png".to_owned()
        };
        let vars = TemplateVars::from_iter([("attachments".to_owned(), text.clone())]);
        let stop = CancellationToken::new();
        let told = variables
            .with_attachments_on_host(Some(project), &files, vars, &stop)
            .await
            .unwrap();
        let attachments = &told["attachments"];
        if is_far {
            let said = "(Not copied to this host, so not readable here: a.png.";
            assert!(attachments.contains(said), "{attachments}");
            assert!(attachments.contains(HOST_NOT_AVAILABLE), "{attachments}");
            // The path of the file that is not there is taken out.
            assert!(
                !attachments.contains("/srv/repo/.kangentic/a.png"),
                "{attachments}"
            );
        } else {
            assert_eq!(attachments, &text);
        }
    }
}
