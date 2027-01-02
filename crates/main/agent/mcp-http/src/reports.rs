//! `tool-reporting.ts`: a tool that fails is reported, with its name and how long it ran.

use std::sync::Arc;
use std::time::Duration;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel, ran_for_bucket,
};

use crate::request::caller_task::McpCaller;

/// Where the failures of tools, of the commands behind them and of whole requests are reported.
pub struct ToolReports {
    pub tools: ChokepointReporter,
    pub commands: ChokepointReporter,
    pub requests: ChokepointReporter,
}

impl ToolReports {
    #[must_use]
    pub fn new(reports: &Arc<dyn ErrorReports>) -> Self {
        Self {
            tools: ChokepointReporter::new("mcp_tool", Arc::clone(reports)),
            commands: ChokepointReporter::new("mcp_command", Arc::clone(reports)),
            requests: ChokepointReporter::new("mcp_request", Arc::clone(reports)),
        }
    }

    pub(crate) fn command_failed(&self, command: &str, error: &Caught) {
        let details = ChokepointDetails {
            tags: tags([("command", command)]),
            ..ChokepointDetails::default()
        };
        self.commands.report(error, details);
    }

    /// A command leaves something out of its answer because it could not be read.
    pub(crate) fn command_degraded(&self, command: &str, error: &Caught) {
        let details = ChokepointDetails {
            tags: tags([("command", command)]),
            level: ReportLevel::Warning,
            ..ChokepointDetails::default()
        };
        self.commands.report(error, details);
    }

    /// One step of a command failed, and the command goes on.
    pub(crate) fn command_step_failed(&self, command: &str, step: &str, error: &Caught) {
        let details = ChokepointDetails {
            tags: tags([("command", command), ("step", step)]),
            ..ChokepointDetails::default()
        };
        self.commands.report(error, details);
    }

    /// One stage of a tool failed after its answer, or beside it.
    pub(crate) fn tool_stage_failed(&self, tool: &str, stage: &str, error: &Caught) {
        let details = ChokepointDetails {
            tags: tags([("tool", tool), ("stage", stage)]),
            ..ChokepointDetails::default()
        };
        self.tools.report(error, details);
    }

    pub(crate) fn tool_failed(
        &self,
        tool: &str,
        caller: ToolCaller,
        ran_for: Duration,
        error: &Caught,
    ) {
        let elapsed = i64::try_from(ran_for.as_millis()).unwrap_or(i64::MAX);
        let details = ChokepointDetails {
            tags: tags([("tool", tool)]),
            detail_tags: tags([
                ("caller", caller.as_str()),
                ("ran_for", ran_for_bucket(elapsed).as_str()),
            ]),
            ..ChokepointDetails::default()
        };
        self.tools.report(error, details);
    }
}

fn tags<const COUNT: usize>(tags: [(&str, &str); COUNT]) -> indexmap::IndexMap<String, String> {
    tags.into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// What kind of caller a tool ran for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolCaller {
    Task,
    CommandTerminal,
    WorkflowAgent,
    AnswerAgent,
    #[default]
    External,
}

impl ToolCaller {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::CommandTerminal => "command_terminal",
            Self::WorkflowAgent => "workflow_agent",
            Self::AnswerAgent => "answer_agent",
            Self::External => "external",
        }
    }
}

impl From<&McpCaller> for ToolCaller {
    fn from(caller: &McpCaller) -> Self {
        if caller.command_terminal_slot.is_some() {
            Self::CommandTerminal
        } else if caller.task_id.is_some() {
            Self::Task
        } else {
            Self::External
        }
    }
}
