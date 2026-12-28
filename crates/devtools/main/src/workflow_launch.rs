//! What the agent of a workflow would start with, for the recording of the web demo.

use kangentic_db_repositories::WorkflowRepository;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::workflows::workflow_agent_prompt_template;
use kangentic_shared_types::Workflow;
use serde::Serialize;
use serde_json::Value;

use crate::app_data::AppData;
use crate::reply::{Reply, Unexpected};

/// The app's own MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpAddress {
    /// The address of the project with the workflow as its caller: `appendWorkflowAgentCaller`.
    pub url: String,
    /// The secret of this launch.
    pub token: String,
}

/// What a workflow's agent is started with, apart from the databases.
pub trait WorkflowAgentStart: Send + Sync {
    /// `None` while the MCP server is off.
    fn mcp_server(&self, project_id: &str, workflow_id: &str) -> Option<McpAddress>;

    /// `workflows.agentPrompt` of the user's settings.
    fn agent_prompt(&self) -> Option<String>;

    /// `buildWorkflowAgentFirstMessage(context, projectId, workflow, template)`
    ///
    /// # Errors
    /// With whatever stopped it.
    fn first_message(
        &self,
        project_id: &str,
        workflow: &Workflow,
        template: &str,
    ) -> Result<String, Unexpected>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkflowAgentLaunch<'text> {
    cwd: &'text str,
    prompt: String,
    mcp_server_url: String,
    mcp_server_token: String,
}

/// `POST /workflow-agent-launch` with `{ projectId, workflowId }`. It answers with the secret of the MCP
/// server, so the server asks it only while unsafe operations are allowed. It blocks.
///
/// # Errors
/// When a database or the message fails.
pub fn respond_workflow_agent_launch(
    body: &Value,
    app: Option<(&AppData, &dyn WorkflowAgentStart)>,
) -> Result<Reply, Unexpected> {
    let Some((data, start)) = app else {
        return Ok(Reply::error(
            503,
            "no-ipc-context",
            "The app has not finished starting.",
        ));
    };
    let field = |key: &str| {
        let value = body.get(key).and_then(Value::as_str);
        let missing = || Reply::error(400, "missing-field", &format!("Provide \"{key}\"."));
        value.filter(|value| !value.is_empty()).ok_or_else(missing)
    };
    let (project_id, workflow_id) = match (field("projectId"), field("workflowId")) {
        (Ok(project_id), Ok(workflow_id)) => (project_id, workflow_id),
        (Err(missing), _) | (_, Err(missing)) => return Ok(missing),
    };
    // The registry first: the id names a file, and one the app does not know never reaches the disk.
    let project = data.with_projects(|projects| projects.get_by_id(project_id));
    let Some(project) = project.map_err(Unexpected::from)? else {
        let detail = format!("No project {project_id}.");
        return Ok(Reply::error(404, "unknown-project", &detail));
    };
    let database = (data.databases.existing_project(project_id)).map_err(Unexpected::from)?;
    let workflow = match &database {
        None => None,
        Some(database) => WorkflowRepository::new(database, &*data.stamps, &*data.log)
            .get_by_id(workflow_id)
            .map_err(Unexpected::from)?,
    };
    // What comes next asks the app's thread, which may be waiting for it.
    drop(database);
    let Some(workflow) = workflow else {
        let detail = format!("Project {project_id} has no workflow {workflow_id}.");
        return Ok(Reply::error(404, "unknown-workflow", &detail));
    };
    let Some(server) = start.mcp_server(project_id, &workflow.id) else {
        let detail = "The MCP server is off. Turn it on in Settings, MCP Server.";
        return Ok(Reply::error(503, "mcp-server-off", detail));
    };
    let agent_prompt = start.agent_prompt();
    let template = workflow_agent_prompt_template(agent_prompt.as_deref());
    Ok(Reply::ok(&WorkflowAgentLaunch {
        cwd: resolve_project_root(&project.path),
        prompt: start.first_message(project_id, &workflow, template)?,
        mcp_server_url: server.url,
        mcp_server_token: server.token,
    }))
}
