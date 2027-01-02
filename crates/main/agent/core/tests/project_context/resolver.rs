//! The resolver of a request, against the one the original made, and what the tools read of the app's databases.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kangentic_agent_core::project_context::{RequestResolvers, ToolContexts};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::reports::ToolReports;
use kangentic_agent_mcp_http::request::context::CommandContext;
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_app_traits::{PartError, Projects};
use kangentic_port_fixtures::load;
use kangentic_project_boards::NamedBoard;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_types::{AppConfig, Project, ProjectGroup};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::rows::project;
use super::threads::contexts_of;

/// The projects as each read finds them. The last state stays.
struct States(Mutex<VecDeque<Value>>);

impl Projects for States {
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError> {
        let mut states = self.0.lock().unwrap();
        let state = if states.len() > 1 {
            states.pop_front()
        } else {
            states.front().cloned()
        };
        let row = state.unwrap().get(project_id).cloned();
        Ok(row.map(|row| project(project_id, &row)))
    }

    fn has_any(&self) -> Result<bool, PartError> {
        panic!("only one project is asked for")
    }

    fn current(&self) -> Option<String> {
        panic!("only one project is asked for")
    }
}

/// Making a resolver asks nothing of it.
struct NoApp;

impl ToolApp for NoApp {
    fn projects(&self) -> Result<Vec<Project>, ToolError> {
        panic!("the resolver is only made")
    }

    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError> {
        panic!("the resolver is only made")
    }

    fn named_boards(&self, _: &str) -> Result<Vec<NamedBoard>, ToolError> {
        panic!("the resolver is only made")
    }

    fn config(&self) -> Result<AppConfig, ToolError> {
        panic!("the resolver is only made")
    }

    fn command_context(&self, _: &str) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        panic!("the resolver is only made")
    }

    fn with_project_database(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError> {
        panic!("the resolver is only made")
    }

    fn default_base_branch(&self, _: &str) -> Result<String, ToolError> {
        panic!("the resolver is only made")
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        panic!("the resolver is only made")
    }
}

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        panic!("nothing fails here")
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn resolvers_of(contexts: ToolContexts) -> RequestResolvers {
    let reports: Arc<dyn ErrorReports> = Arc::new(NoReports);
    RequestResolvers {
        contexts,
        app: Arc::new(NoApp),
        reports: Arc::new(ToolReports::new(&reports)),
    }
}

#[test]
fn makes_a_resolver_for_a_project_that_is_there() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "request-resolver") {
        let scene: Value = case.argument(0);
        let calls: Vec<(String, String)> = case.argument(1);
        let states = serde_json::from_value(scene["projects"].clone()).unwrap();
        let (contexts, _work, _root) = contexts_of(Arc::new(States(Mutex::new(states))));
        let resolvers = resolvers_of(contexts);
        let answers = calls.iter().enumerate().map(|(index, (_, project_id))| {
            let Some(resolver) = resolvers.of(project_id).unwrap() else {
                return json!([["done", index]]);
            };
            let made = resolver.default_project();
            assert!(made.is_default);
            let path = made.context.agent_paths().project_folder;
            json!([["answer", index, { "id": made.project_id, "name": made.project_name, "path": path }]])
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}
