use kangentic_agent_launch::prompt::*;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{AutomationTrigger, Task};
use serde::Deserialize;

use crate::each_case;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Context {
    task: Task,
    default_base_branch: String,
    attachment_paths: Vec<String>,
    dev_port: Option<u16>,
    project_path: Option<String>,
    project_name: Option<String>,
    r#move: Option<Move>,
    agent_reply: Option<String>,
    workflow: Option<Workflow>,
    design_guide: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Move {
    column: String,
    from_column: Option<String>,
    to_column: Option<String>,
    trigger: AutomationTrigger,
}

#[derive(Deserialize)]
struct Workflow {
    title: String,
    route: Vec<String>,
    column: Option<String>,
}

/// A project whose agents may work in `host_folder` of another computer.
struct Host {
    host_folder: Option<String>,
}

struct Paths<'a> {
    shell_folder: String,
    host_folder: &'a str,
}

impl RemoteAgentPaths for Paths<'_> {
    fn project_folder(&self) -> String {
        self.host_folder.to_owned()
    }

    fn to_agent(&self, path: &str) -> String {
        match path.strip_prefix(&self.shell_folder) {
            Some(rest) => format!("{}{}", self.host_folder, rest.replace('\\', "/")),
            None => path.to_owned(),
        }
    }
}

impl TaskVarsHost for Host {
    fn remote_paths(&self, project_path: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        let host_folder = self.host_folder.as_deref()?;
        Some(Box::new(Paths {
            shell_folder: project_path.to_owned(),
            host_folder,
        }))
    }

    fn issue_link_servers(&self) -> IssueLinkServers {
        IssueLinkServers::default()
    }

    /// `designGuideBlock`, which another crate ports.
    fn design_guide_block(&self, guide: &str) -> String {
        let guide = guide.trim().replace("<design_guide", "&lt;design_guide");
        let replaces = "This guide replaces any design guide you were given before it.";
        format!("<design_guide>\n{replaces}\n{guide}\n</design_guide>")
    }

    fn workflow_lines(&self) -> WorkflowLines<'_> {
        WorkflowLines {
            needs_owner: "Needs owner: <the question>",
            no_changes: "No changes needed: <why>",
        }
    }
}

#[test]
fn fills_in_every_variable_of_a_task() {
    each_case("resolve-task-template-vars", |case| {
        let context: Context = case.argument(0);
        let host = Host {
            host_folder: case.argument(1),
        };
        let task_move = context.r#move.map(|task_move| TemplateMove {
            column: task_move.column,
            from_column: task_move.from_column,
            to_column: task_move.to_column,
            trigger: task_move.trigger,
        });
        let workflow = context.workflow.map(|workflow| WorkflowXmlInput {
            title: workflow.title,
            route: workflow.route,
            column: workflow.column,
            plan_exit_to: None,
            own_conversation: Vec::new(),
            waits_for: Vec::new(),
            blocks: Vec::new(),
        });
        let vars = resolve_task_template_vars(
            &TaskVarsInput {
                task: &context.task,
                default_base_branch: &context.default_base_branch,
                attachment_paths: &context.attachment_paths,
                dev_port: context.dev_port,
                project_path: context.project_path.as_deref(),
                project_name: context.project_name.as_deref(),
                task_move: task_move.as_ref(),
                agent_reply: context.agent_reply.as_deref(),
                workflow: workflow.as_ref(),
                design_guide: context.design_guide.as_deref(),
            },
            &host,
        );
        case.assert_returns(&vars);
    });
}
