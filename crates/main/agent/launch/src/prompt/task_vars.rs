//! What each `{{variable}}` of a prompt stands for.

use std::borrow::Cow;

use kangentic_shared_content::artifacts::platforms::{artifact_platform_of, parse_artifact_url};
use kangentic_shared_content::artifacts::task_artifacts::artifact_display_name;
use kangentic_shared_domain::issue_links::{IssueLinkServers, is_pull_request_link};
use kangentic_shared_domain::templates::{TASK_TEMPLATE_VARS, TaskTemplateVarName};
use kangentic_shared_domain::utils::sanitize_for_pty;
use kangentic_shared_types::{
    AutomationTrigger, OrUnknown, StringEnum, Task, TaskArtifact, TaskIssueLink,
};

use super::{
    TaskXmlArtifact, TaskXmlInput, TemplateVars, WorkflowLines, WorkflowXmlInput, build_task_xml,
    build_workflow_xml,
};

/// The move a column's automation runs for.
#[derive(Debug, Clone)]
pub struct TemplateMove {
    pub column: String,
    pub from_column: Option<String>,
    pub to_column: Option<String>,
    pub trigger: AutomationTrigger,
}

#[derive(Debug, Clone)]
pub struct TaskVarsInput<'a> {
    pub task: &'a Task,
    pub default_base_branch: &'a str,
    pub attachment_paths: &'a [String],
    pub dev_port: Option<u16>,
    pub project_path: Option<&'a str>,
    pub project_name: Option<&'a str>,
    /// `None` outside an automation.
    pub task_move: Option<&'a TemplateMove>,
    pub agent_reply: Option<&'a str>,
    pub workflow: Option<&'a WorkflowXmlInput>,
    pub design_guide: Option<&'a str>,
}

/// Where the agents of a project on another computer work.
pub trait RemoteAgentPaths {
    /// The project's folder there.
    fn project_folder(&self) -> String;

    /// A path of this computer as the agent has it.
    fn to_agent(&self, path: &str) -> String;
}

/// What the variables need from the rest of the app.
pub trait TaskVarsHost {
    /// `agentPathsForProjectPath`, or `None` for a project whose agents work on this computer.
    fn remote_paths(&self, project_path: &str) -> Option<Box<dyn RemoteAgentPaths + '_>>;

    /// `issueLinkServers()`
    fn issue_link_servers(&self) -> IssueLinkServers;

    /// `designGuideBlock(guide)`
    fn design_guide_block(&self, guide: &str) -> String;

    fn workflow_lines(&self) -> WorkflowLines<'_>;
}

/// The first of these texts that is not empty.
fn first_filled<const COUNT: usize>(texts: [Option<&str>; COUNT]) -> String {
    let mut filled = texts.into_iter().flatten().filter(|text| !text.is_empty());
    filled.next().unwrap_or_default().to_owned()
}

fn first_issue_link<'a>(task: &'a Task, host: &impl TaskVarsHost) -> Option<&'a TaskIssueLink> {
    if task.issue_links.is_empty() {
        return None;
    }
    let servers = host.issue_link_servers();
    task.issue_links
        .iter()
        .find(|link| !is_pull_request_link(&link.url, &servers, parse_artifact_url))
}

fn describe_artifacts(task: &Task) -> Vec<TaskXmlArtifact> {
    let describe = |artifact: &TaskArtifact| TaskXmlArtifact {
        url: artifact.url.clone(),
        name: sanitize_for_pty(&artifact_display_name(artifact)),
        platform: artifact_platform_of(&artifact.url).map(|platform| platform.name.to_owned()),
    };
    task.artifacts.iter().map(describe).collect()
}

/// The value of every variable of a prompt for this task. One that has nothing to say is empty.
#[must_use]
pub fn resolve_task_template_vars(
    input: &TaskVarsInput<'_>,
    host: &impl TaskVarsHost,
) -> TemplateVars {
    let remote = input
        .project_path
        .filter(|path| !path.is_empty())
        .and_then(|path| host.remote_paths(path));
    let seen_by_agent = |path: &str| match &remote {
        Some(remote) => remote.to_agent(path),
        None => path.to_owned(),
    };
    let task = input.task;
    let value = |name: TaskTemplateVarName| -> String {
        match name {
            TaskTemplateVarName::TaskXml => build_task_xml(&TaskXmlInput {
                title: sanitize_for_pty(&task.title),
                description: task.description.clone(),
                artifacts: describe_artifacts(task),
            }),
            TaskTemplateVarName::WorkflowXml => {
                input.workflow.map_or_else(String::new, |workflow| {
                    format!("\n{}", build_workflow_xml(workflow, host.workflow_lines()))
                })
            }
            TaskTemplateVarName::Title => sanitize_for_pty(&task.title),
            TaskTemplateVarName::Description => match sanitize_for_pty(&task.description) {
                clean if clean.is_empty() => clean,
                clean => format!(": {clean}"),
            },
            TaskTemplateVarName::TaskId => task.id.clone(),
            TaskTemplateVarName::TaskNumber => task.display_id.to_string(),
            TaskTemplateVarName::ProjectPath => match &remote {
                Some(remote) => remote.project_folder(),
                None => input.project_path.unwrap_or_default().to_owned(),
            },
            TaskTemplateVarName::ProjectName => input.project_name.unwrap_or_default().to_owned(),
            TaskTemplateVarName::WorktreePath => {
                let worktree = task
                    .worktree_path
                    .as_deref()
                    .filter(|path| !path.is_empty());
                worktree.map_or_else(String::new, seen_by_agent)
            }
            TaskTemplateVarName::BranchName => first_filled([task.branch_name.as_deref()]),
            TaskTemplateVarName::BaseBranch => first_filled([
                task.base_branch.as_deref(),
                Some(input.default_base_branch),
                Some("main"),
            ]),
            TaskTemplateVarName::PrUrl => first_filled([task.pr_url.as_deref()]),
            TaskTemplateVarName::PrNumber => {
                let number = task.pr_number.filter(|number| *number != 0.0);
                number.map_or_else(String::new, |number| number.to_string())
            }
            TaskTemplateVarName::PrState => {
                first_filled([task.pr_state.as_ref().map(OrUnknown::as_str)])
            }
            TaskTemplateVarName::IssueKey => match first_filled([task.external_id.as_deref()]) {
                key if key.is_empty() => {
                    first_issue_link(task, host).map_or(key, |link| link.issue_id.clone())
                }
                key => key,
            },
            TaskTemplateVarName::IssueUrl => match first_filled([task.external_url.as_deref()]) {
                url if url.is_empty() => {
                    first_issue_link(task, host).map_or(url, |link| link.url.clone())
                }
                url => url,
            },
            TaskTemplateVarName::Labels => task.labels.join(", "),
            TaskTemplateVarName::Attachments => lines_below(
                input
                    .attachment_paths
                    .iter()
                    .map(|path| Cow::Owned(seen_by_agent(path))),
            ),
            TaskTemplateVarName::Artifacts => lines_below(
                describe_artifacts(task)
                    .into_iter()
                    .map(|artifact| Cow::Owned(format!("{}: {}", artifact.name, artifact.url))),
            ),
            TaskTemplateVarName::Port => input
                .dev_port
                .map_or_else(String::new, |port| port.to_string()),
            TaskTemplateVarName::DesignGuide => {
                let guide = input.design_guide.filter(|guide| !guide.is_empty());
                guide.map_or_else(String::new, |guide| host.design_guide_block(guide))
            }
            TaskTemplateVarName::Column => {
                first_filled([input.task_move.map(|task_move| task_move.column.as_str())])
            }
            TaskTemplateVarName::FromColumn => first_filled([input
                .task_move
                .and_then(|task_move| task_move.from_column.as_deref())]),
            TaskTemplateVarName::ToColumn => first_filled([input
                .task_move
                .and_then(|task_move| task_move.to_column.as_deref())]),
            TaskTemplateVarName::Trigger => {
                first_filled([input.task_move.map(|task_move| task_move.trigger.as_str())])
            }
            TaskTemplateVarName::AgentReply => input.agent_reply.unwrap_or_default().to_owned(),
            // Only a workflow's own agent has these two.
            TaskTemplateVarName::Columns | TaskTemplateVarName::BriefXml => String::new(),
        }
    };
    TASK_TEMPLATE_VARS
        .iter()
        .map(|info| (info.name.as_str().to_owned(), value(info.name)))
        .collect()
}

/// Each text on a line of its own, below what stands before them.
fn lines_below<'a>(texts: impl Iterator<Item = Cow<'a, str>>) -> String {
    texts.fold(String::new(), |lines, text| lines + "\n" + &text)
}
