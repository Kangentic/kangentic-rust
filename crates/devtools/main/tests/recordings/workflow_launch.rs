//! The cases of `tests/unit/workflow-agent-launch-route.test.ts`, over real databases in a folder of the test.

use std::sync::Mutex;

use kangentic_config::databases::debug_assert_none_held;
use kangentic_db_repositories::{WorkflowCreateInput, WorkflowRepository};
use kangentic_devtools::reply::{Reply, Unexpected};
use kangentic_devtools::workflow_launch::{
    McpAddress, WorkflowAgentStart, respond_workflow_agent_launch,
};
use kangentic_shared_domain::workflows::DEFAULT_WORKFLOW_AGENT_PROMPT;
use kangentic_shared_types::Workflow;
use serde_json::{Value, json};

use crate::fakes::TestData;

#[derive(Default)]
struct Start {
    is_off: bool,
    prompt: Option<String>,
    fails: bool,
    templates: Mutex<Vec<String>>,
}

impl WorkflowAgentStart for Start {
    // The app's own asks its thread in both, as the check here says.
    fn mcp_server(&self, project_id: &str, workflow_id: &str) -> Option<McpAddress> {
        debug_assert_none_held();
        (!self.is_off).then(|| McpAddress {
            url: format!("http://127.0.0.1:5555/mcp/{project_id}/workflow-{workflow_id}"),
            token: "per-launch-token".to_owned(),
        })
    }

    fn agent_prompt(&self) -> Option<String> {
        self.prompt.clone()
    }

    fn first_message(
        &self,
        _: &str,
        workflow: &Workflow,
        template: &str,
    ) -> Result<String, Unexpected> {
        debug_assert_none_held();
        self.templates.lock().unwrap().push(template.to_owned());
        match self.fails {
            true => Err(Unexpected("database is locked".to_owned())),
            false => Ok(format!("first message for {}", workflow.title)),
        }
    }
}

fn refusal(reply: &Reply) -> (u16, &str, &str) {
    let error = &reply.body.as_ref().unwrap()["error"];
    let text = |key: &str| error[key].as_str().unwrap();
    (reply.status, text("kind"), text("detail"))
}

#[test]
fn describes_the_launch_of_a_workflows_agent() {
    let test = TestData::new();
    let project = test.add_project("contoso-web");
    let no_database = test.add_project("spring-petclinic");
    let workflow = {
        let database = test.data.databases.project(&project.id).unwrap();
        let workflows = WorkflowRepository::new(&database, &*test.data.stamps, &*test.data.log);
        let input = WorkflowCreateInput {
            title: Some("Invoice PDF export".to_owned()),
            brief: None,
            source_task_id: None,
        };
        workflows.create(&input).unwrap()
    };
    let ask = |body: Value, start: &Start| {
        respond_workflow_agent_launch(&body, Some((&test.data, start)))
    };
    let whole = || json!({ "projectId": project.id, "workflowId": workflow.id });

    let start = Start::default();
    let reply = ask(whole(), &start).unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.body.unwrap(),
        json!({
            "cwd": project.path,
            "prompt": "first message for Invoice PDF export",
            "mcpServerUrl": format!("http://127.0.0.1:5555/mcp/{}/workflow-{}", project.id, workflow.id),
            "mcpServerToken": "per-launch-token",
        })
    );
    assert_eq!(
        *start.templates.lock().unwrap(),
        [DEFAULT_WORKFLOW_AGENT_PROMPT]
    );
    let own = Start {
        prompt: Some("Plan {{projectName}} briefly.".to_owned()),
        ..Start::default()
    };
    ask(whole(), &own).unwrap();
    assert_eq!(
        *own.templates.lock().unwrap(),
        ["Plan {{projectName}} briefly."]
    );

    for (body, field) in [
        (json!({ "workflowId": "one" }), "projectId"),
        (json!({ "projectId": project.id }), "workflowId"),
        (json!({ "projectId": "", "workflowId": "one" }), "projectId"),
        (Value::Null, "projectId"),
        (json!("text"), "projectId"),
    ] {
        let reply = ask(body, &start).unwrap();
        let detail = format!("Provide \"{field}\".");
        assert_eq!(refusal(&reply), (400, "missing-field", detail.as_str()));
    }
    for project_id in [&project.id, &no_database.id] {
        let reply = ask(
            json!({ "projectId": project_id, "workflowId": "gone" }),
            &start,
        )
        .unwrap();
        let detail = format!("Project {project_id} has no workflow gone.");
        assert_eq!(refusal(&reply), (404, "unknown-workflow", detail.as_str()));
    }
    for project_id in ["gone", "../outside"] {
        let reply = ask(
            json!({ "projectId": project_id, "workflowId": "one" }),
            &start,
        )
        .unwrap();
        let detail = format!("No project {project_id}.");
        assert_eq!(refusal(&reply), (404, "unknown-project", detail.as_str()));
    }

    let off = Start {
        is_off: true,
        ..Start::default()
    };
    let reply = ask(whole(), &off).unwrap();
    let detail = "The MCP server is off. Turn it on in Settings, MCP Server.";
    assert_eq!(refusal(&reply), (503, "mcp-server-off", detail));
    assert!(off.templates.lock().unwrap().is_empty());
    let failing = Start {
        fails: true,
        ..Start::default()
    };
    assert_eq!(
        ask(whole(), &failing),
        Err(Unexpected("database is locked".to_owned()))
    );
    let reply = respond_workflow_agent_launch(&whole(), None).unwrap();
    let detail = "The app has not finished starting.";
    assert_eq!(refusal(&reply), (503, "no-ipc-context", detail));
}
