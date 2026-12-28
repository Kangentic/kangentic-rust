use std::sync::LazyLock;

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::StringEnum;
use regex::Regex;

use crate::js;
use crate::text_enum::text_enum;

/// The prompt a column starts its agent with until the user writes another.
pub const DEFAULT_SPAWN_PROMPT_TEMPLATE: &str = "{{task_xml}}{{workflow_xml}}{{attachments}}";

/// A variable in a template, with its name as group 1, known or not.
pub static TEMPLATE_VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| js::pattern(r"\{\{([0-9A-Za-z_]+)\}\}"));

text_enum! {
    pub enum TaskTemplateVarName {
        TaskXml = "task_xml",
        WorkflowXml = "workflow_xml",
        Title = "title",
        Description = "description",
        TaskId = "taskId",
        TaskNumber = "taskNumber",
        ProjectPath = "projectPath",
        ProjectName = "projectName",
        WorktreePath = "worktreePath",
        BranchName = "branchName",
        BaseBranch = "baseBranch",
        PrUrl = "prUrl",
        PrNumber = "prNumber",
        PrState = "prState",
        IssueKey = "issueKey",
        IssueUrl = "issueUrl",
        Labels = "labels",
        Attachments = "attachments",
        Artifacts = "artifacts",
        Port = "port",
        DesignGuide = "design_guide",
        Column = "column",
        FromColumn = "fromColumn",
        ToColumn = "toColumn",
        Trigger = "trigger",
        AgentReply = "agentReply",
        Columns = "columns",
        BriefXml = "brief_xml",
    }
}

impl TaskTemplateVarName {
    /// The variable as a template has it: `{{title}}`.
    #[must_use]
    pub fn chip(self) -> String {
        format!("{{{{{}}}}}", self.as_str())
    }
}

#[must_use]
pub fn template_uses_var(template: &str, name: TaskTemplateVarName) -> bool {
    template.contains(&name.chip())
}

text_enum! {
    /// What a template is for.
    pub enum TaskTemplateContext {
        Automation = "automation",
        Spawn = "spawn",
        /// The agent that plans a workflow, which has no task of its own.
        Workflow = "workflow",
    }
}

/// One variable as the editors list it.
#[derive(Debug, Clone, Copy)]
pub struct TaskTemplateVarInfo {
    pub name: TaskTemplateVarName,
    pub description: Message,
    /// The templates that can use it.
    pub contexts: &'static [TaskTemplateContext],
    /// When the variable is empty.
    pub availability: Option<Message>,
}

const EVERYWHERE: &[TaskTemplateContext] =
    &[TaskTemplateContext::Automation, TaskTemplateContext::Spawn];
const PROJECT_LEVEL: &[TaskTemplateContext] = &[
    TaskTemplateContext::Automation,
    TaskTemplateContext::Spawn,
    TaskTemplateContext::Workflow,
];
const MOVE_ONLY: &[TaskTemplateContext] = &[TaskTemplateContext::Automation];
const WORKFLOW_AGENT_ONLY: &[TaskTemplateContext] = &[TaskTemplateContext::Workflow];

const NO_WORKTREE: Message = msg!("Empty until the task has a worktree.");
const NO_BRANCH: Message = msg!("Empty until the task has a branch.");
const NO_PR: Message = msg!("Empty until a PR is linked.");
const NO_ISSUE: Message = msg!("Empty until the task is linked to a tracker issue.");

const fn variable(
    name: TaskTemplateVarName,
    contexts: &'static [TaskTemplateContext],
    description: Message,
) -> TaskTemplateVarInfo {
    TaskTemplateVarInfo {
        name,
        description,
        contexts,
        availability: None,
    }
}

const fn sometimes(
    name: TaskTemplateVarName,
    contexts: &'static [TaskTemplateContext],
    description: Message,
    availability: Message,
) -> TaskTemplateVarInfo {
    TaskTemplateVarInfo {
        name,
        description,
        contexts,
        availability: Some(availability),
    }
}

/// Every variable, in the order the editors list them.
pub const TASK_TEMPLATE_VARS: [TaskTemplateVarInfo; 28] = [
    variable(
        TaskTemplateVarName::TaskXml,
        EVERYWHERE,
        msg!(
            "Task title and description wrapped in a <task> XML envelope. Default seeded prompt template is '{{task_xml}}{{workflow_xml}}{{attachments}}'."
        ),
    ),
    sometimes(
        TaskTemplateVarName::WorkflowXml,
        EVERYWHERE,
        msg!(
            "A workflow task's <workflow> block: its route, its neighbours, and how its turns are judged."
        ),
        msg!("Empty for a task outside a workflow."),
    ),
    variable(
        TaskTemplateVarName::Title,
        EVERYWHERE,
        msg!("Task title (PTY-sanitized)."),
    ),
    variable(
        TaskTemplateVarName::Description,
        EVERYWHERE,
        msg!("Task description with a \": \" prefix when non-empty (PTY-sanitized)."),
    ),
    variable(TaskTemplateVarName::TaskId, EVERYWHERE, msg!("Task UUID.")),
    variable(
        TaskTemplateVarName::TaskNumber,
        EVERYWHERE,
        msg!("The task's #N, the number people say out loud."),
    ),
    variable(
        TaskTemplateVarName::ProjectPath,
        PROJECT_LEVEL,
        msg!(
            "Main project checkout path. Always the base repo, even when the task has a worktree."
        ),
    ),
    variable(
        TaskTemplateVarName::ProjectName,
        PROJECT_LEVEL,
        msg!("The project's name as it reads in the sidebar."),
    ),
    sometimes(
        TaskTemplateVarName::WorktreePath,
        EVERYWHERE,
        msg!("Worktree directory path (empty if the task has none)."),
        NO_WORKTREE,
    ),
    sometimes(
        TaskTemplateVarName::BranchName,
        EVERYWHERE,
        msg!("Git branch name (empty if the task has none)."),
        NO_BRANCH,
    ),
    variable(
        TaskTemplateVarName::BaseBranch,
        PROJECT_LEVEL,
        msg!("Effective base branch: the task's override, else the project's configured default."),
    ),
    sometimes(
        TaskTemplateVarName::PrUrl,
        EVERYWHERE,
        msg!("Pull request URL (empty if none)."),
        NO_PR,
    ),
    sometimes(
        TaskTemplateVarName::PrNumber,
        EVERYWHERE,
        msg!("Pull request number as a string (empty if none)."),
        NO_PR,
    ),
    sometimes(
        TaskTemplateVarName::PrState,
        EVERYWHERE,
        msg!("Pull request state: open, merged, closed or draft."),
        NO_PR,
    ),
    sometimes(
        TaskTemplateVarName::IssueKey,
        EVERYWHERE,
        msg!("The linked tracker issue's key, such as a Jira key or a GitHub issue number."),
        NO_ISSUE,
    ),
    sometimes(
        TaskTemplateVarName::IssueUrl,
        EVERYWHERE,
        msg!("The linked tracker issue's URL."),
        NO_ISSUE,
    ),
    variable(
        TaskTemplateVarName::Labels,
        EVERYWHERE,
        msg!("The task's labels, comma-separated."),
    ),
    variable(
        TaskTemplateVarName::Attachments,
        EVERYWHERE,
        msg!("Attached file paths, one per line (empty if none)."),
    ),
    sometimes(
        TaskTemplateVarName::Artifacts,
        EVERYWHERE,
        msg!(
            "The task's artifact links, one per line with its name. '{{task_xml}}' already includes them."
        ),
        msg!("Empty until the task has an artifact."),
    ),
    sometimes(
        TaskTemplateVarName::Port,
        EVERYWHERE,
        msg!(
            "Dev-server port this task reserved. Usually empty - one exists only once an agent asks for it."
        ),
        msg!("Empty until an agent reserves a port."),
    ),
    variable(
        TaskTemplateVarName::DesignGuide,
        EVERYWHERE,
        msg!(
            "The design guide from Settings > Artifacts, for a column whose agent draws a canvas."
        ),
    ),
    variable(
        TaskTemplateVarName::Column,
        MOVE_ONLY,
        msg!("The column this automation belongs to."),
    ),
    variable(
        TaskTemplateVarName::FromColumn,
        MOVE_ONLY,
        msg!("The column the task moved out of."),
    ),
    variable(
        TaskTemplateVarName::ToColumn,
        MOVE_ONLY,
        msg!("The column the task moved into."),
    ),
    variable(
        TaskTemplateVarName::Trigger,
        MOVE_ONLY,
        msg!("When this automation runs: enter, turn_end or exit."),
    ),
    sometimes(
        TaskTemplateVarName::AgentReply,
        MOVE_ONLY,
        msg!("The agent's reply at the end of its last turn in this column."),
        msg!("Empty on task enter, and for an agent whose transcript Kangentic cannot read."),
    ),
    variable(
        TaskTemplateVarName::Columns,
        WORKFLOW_AGENT_ONLY,
        msg!(
            "One line per column on every board its tasks are on: what it runs, its purpose, any sign-off gate, and recent use."
        ),
    ),
    sometimes(
        TaskTemplateVarName::BriefXml,
        WORKFLOW_AGENT_ONLY,
        msg!("What the workflow was made from, in a <brief> block with the source task's number."),
        msg!("Empty for a workflow made from nothing."),
    ),
];

/// The variables a template of this kind can use.
pub fn template_vars_for(
    context: TaskTemplateContext,
) -> impl Iterator<Item = TaskTemplateVarInfo> {
    TASK_TEMPLATE_VARS
        .into_iter()
        .filter(move |info| info.contexts.contains(&context))
}
