//! `shared/automation-adapter.ts`: what a row works with, and what each type of automation has to have.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_i18n::Locale;
use kangentic_shared_content::automations::describe::describe_automation;
use kangentic_shared_content::automations::manifest::{AutomationManifestEntry, automation_manifest};
use kangentic_shared_types::{
    AutoCommandMode, AutomationConfig, AutomationTrigger, AutomationType, NotificationInput, OrUnknown,
    Swimlane, Task,
};
use serde::Serialize;

use crate::abort::AbortSignal;
use crate::app::Failure;

/// A call of another part of the app that is waited for.
pub type Call<Input, Answer> = Rc<dyn Fn(Input) -> LocalBoxFuture<'static, Result<Answer, Failure>>>;

/// Hears a line about what runs.
pub type OnProgress = Rc<dyn Fn(&str)>;

/// A message a row sends to the task's agent.
#[derive(Debug, Clone)]
pub struct MessageDelivery {
    pub message: String,
    pub mode: OrUnknown<AutoCommandMode>,
    pub signal: AbortSignal,
    /// The run whose outcome is revised when the message never arrives.
    pub run_id: String,
}

/// A move a row asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveRequest {
    /// By its name. `None` is the next column.
    pub column: Option<String>,
    /// What the agent there gets.
    pub message: Option<String>,
    pub reason: String,
    pub run_id: String,
}

/// `HostScriptRun` of `src/main/remote/host-script.ts`
#[derive(Debug, Clone, PartialEq)]
pub struct HostScriptRun {
    pub script: String,
    pub environment: IndexMap<String, String>,
    pub timeout_ms: f64,
}

/// `HostScriptResult`
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostScriptResult {
    pub code: Option<i64>,
    pub timed_out: bool,
    /// Why the host could not run it.
    pub error: Option<String>,
    /// The variables that were left out for their size.
    pub omitted_variables: Vec<String>,
}

/// What every row of a group works with.
pub struct AutomationContext {
    pub task: Rc<Task>,
    pub column: Rc<Swimlane>,
    pub from_column: Option<Rc<Swimlane>>,
    pub to_column: Option<Rc<Swimlane>>,
    pub trigger: AutomationTrigger,
    /// The folder a script runs in.
    pub cwd: String,
    pub project_id: String,
    pub project_path: Option<String>,
    pub project_name: Option<String>,
    pub template_vars: TemplateVars,
    /// `hostScriptRunner(...)`, for a project on another computer.
    pub run_on_host: Option<Call<HostScriptRun, HostScriptResult>>,
    /// `sessionManager.getShell()`
    pub shell: Call<(), String>,
    /// Answers what the run says, when that is not the usual.
    pub deliver_to_agent: Call<MessageDelivery, Option<String>>,
    pub show_notification: Rc<dyn Fn(NotificationInput) -> Result<(), Failure>>,
    /// Only as a task enters a column.
    pub legacy_spawn_agent: Option<Call<AutomationConfig, ()>>,
    /// Only at a turn end and from Run again. Answers the name of the column.
    pub move_task: Option<Call<MoveRequest, String>>,
    /// Hears what runs now.
    pub on_progress: Option<OnProgress>,
}

impl fmt::Debug for AutomationContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutomationContext")
            .field("task", &self.task.id)
            .field("column", &self.column.id)
            .field("trigger", &self.trigger)
            .finish_non_exhaustive()
    }
}

/// What one run of a row works with.
#[derive(Debug, Clone)]
pub struct RunContext {
    pub group: Rc<AutomationContext>,
    pub run_id: String,
    /// Aborted when the move is superseded, and when the row ran out of time.
    pub signal: AbortSignal,
    pub automation_name: String,
}

/// What a run that went well says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationOutcome {
    pub detail: String,
}

impl AutomationOutcome {
    pub(crate) fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

/// A message that a start of the agent can open on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingPrompt {
    pub message: String,
    pub mode: OrUnknown<AutoCommandMode>,
}

/// One type of automation. Values are filled in, retried and timed by the runner, and never here.
pub trait AutomationAdapter {
    fn id(&self) -> AutomationType;

    fn manifest(&self) -> AutomationManifestEntry {
        *automation_manifest(self.id())
    }

    /// What a row with these fields does, in English.
    fn describe(&self, config: &AutomationConfig) -> String {
        describe_automation(self.id(), config, Locale::En)
    }

    /// Does it. When the signal says stop, the runner still waits for the answer.
    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>>;

    /// The message a start of the agent can open on, for a type that sends one.
    fn pending_prompt(&self, _config: &AutomationConfig) -> Option<PendingPrompt> {
        None
    }
}
