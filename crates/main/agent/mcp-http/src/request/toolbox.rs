//! The tools of one caller, as they are registered.

use std::sync::Arc;

use kangentic_mcp_server::{Definition, DuplicateTool, ToolCall, ToolFailure, ToolResult, Tools};
use tokio::time::Instant;

use crate::blocking::steps_may_block;
use crate::error::ToolError;
use crate::reports::{ToolCaller, ToolReports};
use crate::request::workflow_agent_scope::scope_to_workflow_agent;

/// What a tool answers, or why it could not.
pub type Answer = Result<ToolResult, ToolError>;

/// Collects the tools of one caller. Each reports its failures, and for a workflow agent each is bound to
/// the workflow it plans.
pub struct Toolbox {
    tools: Tools,
    reports: Arc<ToolReports>,
    caller: ToolCaller,
    workflow_id: Option<String>,
    duplicate: Option<DuplicateTool>,
}

impl Toolbox {
    /// `instructions` is what the caller's agent reads first.
    #[must_use]
    pub fn new(
        instructions: impl Into<String>,
        reports: Arc<ToolReports>,
        caller: ToolCaller,
    ) -> Self {
        Self {
            tools: Tools::new(instructions),
            reports,
            caller,
            workflow_id: None,
            duplicate: None,
        }
    }

    /// The tools of the agent that plans one workflow. A tool it may not use is left out.
    #[must_use]
    pub fn for_workflow_agent(
        instructions: impl Into<String>,
        reports: Arc<ToolReports>,
        workflow_id: &str,
    ) -> Self {
        Self {
            workflow_id: Some(workflow_id.to_owned()),
            ..Self::new(instructions, reports, ToolCaller::WorkflowAgent)
        }
    }

    pub fn add<Run, Work>(&mut self, definition: Definition, run: Run)
    where
        Run: Fn(ToolCall) -> Work + Send + Sync + 'static,
        Work: Future<Output = Answer> + Send + 'static,
    {
        let (reports, caller) = (Arc::clone(&self.reports), self.caller);
        let (name, run): (Arc<str>, _) = (definition.name().into(), Arc::new(run));
        let tool = definition.run(move |call| {
            let (reports, name, run) = (Arc::clone(&reports), Arc::clone(&name), Arc::clone(&run));
            let started_at = Instant::now();
            async move {
                steps_may_block(|| run(call)).await.map_err(|error| {
                    reports.tool_failed(&name, caller, started_at.elapsed(), error.caught());
                    ToolFailure::new(error.to_string())
                })
            }
        });
        let tool = match &self.workflow_id {
            Some(workflow_id) => scope_to_workflow_agent(tool, workflow_id),
            None => Some(tool),
        };
        if let Some(Err(duplicate)) = tool.map(|tool| self.tools.add(tool)) {
            self.duplicate.get_or_insert(duplicate);
        }
    }

    /// Everything that was added.
    ///
    /// # Errors
    /// When two tools have one name.
    pub fn finish(self) -> Result<Tools, DuplicateTool> {
        match self.duplicate {
            Some(duplicate) => Err(duplicate),
            None => Ok(self.tools),
        }
    }
}
