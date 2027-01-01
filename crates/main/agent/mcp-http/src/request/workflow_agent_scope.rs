//! `workflow-agent-scope.ts`: the agent that plans a workflow reads the board, and changes only its own plan.

use kangentic_mcp_server::Tool;
use kangentic_mcp_server::schema::{ObjectSchema, SchemaExt, string};
use kangentic_shared_domain::js::trim;
use serde_json::Value;

use crate::js::Arguments;

/// The tools that change something and that a workflow agent may still use.
pub const WORKFLOW_AGENT_PLANNING_TOOLS: [&str; 7] = [
    "kangentic_save_workflow",
    "kangentic_add_workflow_task",
    "kangentic_link_workflow_tasks",
    "kangentic_unlink_workflow_tasks",
    "kangentic_set_task_route",
    "kangentic_remove_from_workflow",
    "kangentic_request_project_access",
];
/// The tool that reads any workflow, and the agent's own when it names none.
const OWN_WORKFLOW_READ: &str = "kangentic_get_workflow";
const EXCLUDED_PREFIX: &str = "kangentic_browser_";
const OWN_WORKFLOW_DESCRIPTION: &str =
    "Leave out: these tools act on the workflow you are planning.";
const OWN_WORKFLOW_READ_DESCRIPTION: &str = "The workflow's id, or its exact title (case-insensitive). Leave out to read the workflow you are planning.";

#[must_use]
pub fn workflow_agent_may_use(name: &str, is_read_only: bool) -> bool {
    !name.starts_with(EXCLUDED_PREFIX)
        && (is_read_only || WORKFLOW_AGENT_PLANNING_TOOLS.contains(&name))
}

fn with_workflow(arguments: ObjectSchema, description: &str) -> ObjectSchema {
    arguments.field("workflow", string().optional().describe(description))
}

fn redefined(tool: Tool, change: impl FnOnce(ObjectSchema) -> ObjectSchema) -> Tool {
    tool.redefine(|definition| match definition.argument_schema().cloned() {
        Some(arguments) => definition.arguments(change(arguments)),
        None => definition,
    })
}

/// The tool as the agent of `workflow_id` gets it, or `None` when it does not get it.
pub(crate) fn scope_to_workflow_agent(tool: Tool, workflow_id: &str) -> Option<Tool> {
    let name = tool.definition().name();
    if !workflow_agent_may_use(name, tool.definition().is_read_only()) {
        return None;
    }
    let reads_own = name == OWN_WORKFLOW_READ;
    if !reads_own && !WORKFLOW_AGENT_PLANNING_TOOLS.contains(&name) {
        return Some(tool);
    }
    let tool = redefined(tool, |arguments| {
        if reads_own {
            with_workflow(arguments, OWN_WORKFLOW_READ_DESCRIPTION)
        } else {
            with_workflow(arguments.omit("project"), OWN_WORKFLOW_DESCRIPTION)
        }
    });
    let workflow_id = workflow_id.to_owned();
    Some(tool.wrap(move |mut call, next| {
        let names_another = reads_own
            && call
                .arguments
                .text("workflow")
                .is_some_and(|workflow| !trim(workflow).is_empty());
        if !names_another {
            call.arguments
                .insert("workflow".to_owned(), Value::from(workflow_id.as_str()));
            call.arguments.shift_remove("project");
        }
        async move { next.run(call).await }
    }))
}
