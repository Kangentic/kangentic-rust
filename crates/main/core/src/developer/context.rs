//! What the inspection server asks beside the window and the sessions: the commands of agents, the start of a workflow's
//! agent, the cookie jars, the time of each process, and the marks of the start.

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_agent_core::project_context::ToolContexts;
use kangentic_agent_mcp_http::request::caller_url::append_workflow_agent_caller;
use kangentic_agent_mcp_http::{CallFacts, CommandResponse};
use kangentic_browser_sessions::cookies::jar_seeder::CookieJars as _;
use kangentic_browser_sessions::cookies::pane_jars::PaneCookieJars;
use kangentic_browser_sessions::cookies::{CookieJar, CookieJarError};
use kangentic_config::config::ConfigManager;
use kangentic_devtools::cookie_jars::BrowserProfiles;
use kangentic_devtools::lag::host::{StartupTimeline, StartupTimelineSink};
use kangentic_devtools::reply::Unexpected;
use kangentic_devtools::scroll_latency::ProcessorTimes;
use kangentic_devtools::server::app::{AppCommands, CommandOutcome};
use kangentic_devtools::workflow_launch::{McpAddress, WorkflowAgentStart};
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_shared_types::Workflow;
use kangentic_startup::start::StartupTimer;
use serde_json::{Value, json};

use super::inspected::OnDesk;
use crate::agent::tools_here::CoreItself;

/// The commands that agents call, in the context of a project.
pub struct CommandsOfAgents(pub ToolContexts);

#[async_trait]
impl AppCommands for CommandsOfAgents {
    async fn run(&self, project_id: &str, command: &str, params: Value) -> CommandOutcome {
        let context = match self.0.of(project_id) {
            Ok(Some(context)) => context,
            Ok(None) => return CommandOutcome::UnknownProject,
            Err(error) => return CommandOutcome::Failed(error.to_string()),
        };
        let params = match params {
            Value::Object(params) => params,
            _ => serde_json::Map::new(),
        };
        let Some(answering) = context.run(command, params, CallFacts::default()) else {
            return CommandOutcome::UnknownCommand;
        };
        match answering.await {
            Ok(answer) => CommandOutcome::Answered(Some(as_json(answer))),
            Err(error) => CommandOutcome::Failed(error.to_string()),
        }
    }
}

/// `CommandResponse` as the original writes it: what it does not have is not there.
fn as_json(answer: CommandResponse) -> Value {
    let mut fields =
        serde_json::Map::from_iter([("success".to_owned(), Value::Bool(answer.success))]);
    if !answer.data.is_null() {
        fields.insert("data".to_owned(), answer.data);
    }
    for (name, text) in [("error", answer.error), ("message", answer.message)] {
        if let Some(text) = text {
            fields.insert(name.to_owned(), Value::String(text));
        }
    }
    if let Some(picture) = answer.picture {
        let picture = json!({ "base64": picture.base64, "mimeType": picture.mime_type });
        fields.insert("picture".to_owned(), picture);
    }
    Value::Object(fields)
}

/// What a workflow's agent is started with.
pub struct StartOfWorkflowAgents {
    pub desk: AppThread<OnDesk>,
    pub settings: ConfigManager,
}

impl WorkflowAgentStart for StartOfWorkflowAgents {
    fn mcp_server(&self, project_id: &str, workflow_id: &str) -> Option<McpAddress> {
        let id = project_id.to_owned();
        let server = self.desk.ask(move |here| here.connection(&id)).flatten()?;
        Some(McpAddress {
            url: append_workflow_agent_caller(Some(&server.url), workflow_id)?,
            token: server.token.0,
        })
    }

    fn agent_prompt(&self) -> Option<String> {
        let settings = kangentic_config::config::app_config(&self.settings.load());
        settings.workflows?.agent_prompt.flatten()
    }

    fn first_message(
        &self,
        project_id: &str,
        workflow: &Workflow,
        template: &str,
    ) -> Result<String, Unexpected> {
        let (id, workflow, template) =
            (project_id.to_owned(), workflow.clone(), template.to_owned());
        let made = self.desk.ask(move |here| {
            let made = here
                .workflows
                .agent_first_message(&id, &workflow, &template, 0);
            made.map_err(|error| Unexpected(error.to_string()))
        });
        made.unwrap_or_else(|| Err(Unexpected("The app is closing".to_owned())))
    }
}

/// The jars of the browser panes.
pub struct JarsOfPanes(pub Arc<PaneCookieJars>);

impl BrowserProfiles for JarsOfPanes {
    fn open(&self, partition: &str) -> Result<Arc<dyn CookieJar>, CookieJarError> {
        Ok(self.0.jar(partition))
    }
}

/// The processor time of the app's processes.
pub struct TimesOfTheApp(pub Arc<CoreItself>);

impl ProcessorTimes for TimesOfTheApp {
    fn read(&self) -> IndexMap<String, f64> {
        self.0.processes.processor_times()
    }
}

/// The timer of the start, which the program makes after the tools.
#[derive(Default)]
pub struct TimerLater(OnceLock<Arc<StartupTimer>>);

impl TimerLater {
    /// The first one given stays.
    pub fn is(&self, timer: &Arc<StartupTimer>) {
        let _ = self.0.set(Arc::clone(timer));
    }
}

impl StartupTimeline for TimerLater {
    fn set_sink(&self, sink: Option<StartupTimelineSink>) {
        if let Some(timer) = self.0.get() {
            timer.set_sink(sink);
        }
    }
}
