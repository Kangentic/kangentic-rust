//! `task-tools.ts`: the tasks of a board, and its columns.

use std::sync::Arc;

use kangentic_database::SystemStamps;
use kangentic_db_repositories::SwimlaneRepository;
use kangentic_mcp_server::schema::{
    Schema, SchemaExt, array, boolean, literal, number, object, one_of, record, string, union,
    unknown,
};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_shared_content::artifacts::task_artifacts::MAX_TASK_ARTIFACTS;
use kangentic_shared_content::automations::final_line_match::AGENT_CONDITION_MAX_LENGTH;
use kangentic_shared_content::board::task_description_limit::TASK_DESCRIPTION_MAX_LENGTH;
use kangentic_shared_domain::agent::{resolve_effort_selector, resolve_spaced_model_name};
use kangentic_shared_domain::js::{length, stringify, trim};
use kangentic_shared_types::{OrUnknown, PlanApproval, SwimlaneRole};
use kangentic_workflows::PERSON_GATE_LINE;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::error::ToolError;
use crate::js::{Arguments, cut, filled, limit};
use crate::request::board_changes::BoardAsked;
use crate::request::context::{
    CallFacts, CommandContext, ProjectMove, ProjectMoveAsker, in_database,
};
use crate::request::forward::{Forward, board_selector, failed, project_selector};
use crate::request::handler_helpers::{
    Annotate, TaskCounter, append_notice_line, detect_cross_project_mention, sanitize_project_name,
    with_project,
};
use crate::request::owner_deed::{DeedCaller, owners_yes};
use crate::request::project_mention::{MentionSource, MentionStrength, ProjectMention};
use crate::request::project_resolver::{RequestResolver, ResolvedProject, Unresolved};
use crate::request::tool_call_logging::{InspectedTool, ToolArgumentNotices};
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::label_priority_schema::{
    PRIORITY_GUIDE, label_entry, label_entry_guide, priority,
};
use crate::tools::spawn_override_validation::{
    AgentInventory, SpawnOverrides, validate_spawn_overrides,
};

const PLAN_APPROVAL_DESCRIPTION: &str = "Who approves a plan when the agent in this column finishes planning. Only matters while \
    permissionMode is \"plan\". \"manual\" (default) waits for the user in the agent's terminal; \
    \"automatic\" has Kangentic approve it, so the task moves on to planExitTargetColumn by itself. Only \
    the plan prompt is answered: a question the agent asks the user still waits, and an agent that cannot \
    have its plans approved stays manual. A workflow task can override it for itself (planApproval on the \
    task).";
const TASK_PLAN_APPROVAL_DESCRIPTION: &str = "For a task in a workflow: \"automatic\" or \"manual\" sets who approves its plan, overriding its plan \
    column; null follows its plan column again. Refused once the task has passed its plan column, and for \
    a task in no workflow, whose column's Plan approval decides (kangentic_update_column).";
const ARTIFACT_GUIDE: &str = "An artifact is a link to something the task is built from or produces: a design (Figma, Penpot), a \
    diagram (Miro, Excalidraw, Mermaid), a requirements document (Google Docs, Notion, Confluence), a \
    generated page or app (a Claude artifact, v0, Lovable). The task shows them on its card and passes \
    them to every agent that works it. Add one when you are handed such a link, or make one somewhere \
    Kangentic does not see. A page published with a tool Kangentic watches (Claude's Artifact tool) is \
    linked by itself under the title it was published with: check kangentic_get_current_task before adding \
    it again. Name an artifact for what it is about (\"Checkout flow\"), not for what kind of thing it is \
    (\"Design canvas\"). Not for a pull request (prUrl for the task's own, kangentic_link_issue for any \
    other) or a local file (attachments). Any http or https link is accepted.";
const SESSION_TARGET_DESCRIPTION: &str = "Which session a task runs on in this column. \"main\" (default) continues the task's own \
    conversation, so the agent here remembers everything earlier columns did. \"isolated\" gives the \
    column its own separate conversation, keyed to the column, which is what makes a reviewer or tester \
    independent of the agent that wrote the code. Choosing \"isolated\" also switches the column to a \
    fresh session per entry unless sessionSpawnStrategy says otherwise.";
const SESSION_SPAWN_STRATEGY_DESCRIPTION: &str = "What this column does with that session when a task enters it. \"create_or_resume\" (the default for \
    a main-session column) picks the conversation back up; \"always_spawn_new\" (the default once \
    sessionTarget is \"isolated\") retires the previous one and starts fresh, so each entry is an \
    independent pass. Pass it explicitly only to break that pairing, e.g. an isolated column that should \
    accumulate one long side conversation.";
const AUTOMATIONS_DISABLED_DESCRIPTION: &str = "Pause (true) or resume (false) column automations for this task. While paused, no On task enter, On \
    agent turn end or On task exit automation runs for it in any column, moving it types no column \
    message, and Kangentic approves none of its plans (the user approves them), so the board stops \
    advancing it; manual moves, the column's agent settings and Run again still work. A task in a running \
    or paused workflow cannot be paused: to review its plan set planApproval to manual, to wait on \
    something outside end a turn on the \"Needs owner:\" line, and to stop work pause the workflow. \
    Setting it never restarts the session; resuming replays nothing that was skipped. Adding the task to a \
    workflow resumes automations. Moving it out of Done keeps them paused. Board tasks only.";
const FIRST_MESSAGE_ENABLED_DESCRIPTION: &str = "Whether the column's built-in \"Send first message\" row is on. It is what a task's first agent in \
    this column opens on (a task created or promoted into it, or moved in from To Do). Off, the column's \
    own first On enter message opens instead, a slash command included. Not settable on To Do or Done.";
const FIRST_MESSAGE_DESCRIPTION: &str = "The built-in row's message, with template variables (e.g. \"/opsx-apply {{title}}\"). Null restores \
    the default, {{task_xml}}{{workflow_xml}}{{attachments}}: the task, a workflow task's instructions, \
    and its attachments. Not settable on To Do or Done.";
const FIRST_MESSAGE_FILTER_DESCRIPTION: &str = "The built-in row's Condition Task lines: { \"priorities\": ..., \"labels\": ... }, each a list (the \
    task has any of them) or { \"with\": [...], \"without\": [...] } (without: it has none of them). \
    Priorities by level name. A task it misses gets no first message, so the column's first matching On \
    enter message opens its agent instead. Null clears. Not settable on To Do or Done.";
const FIRST_MESSAGE_CONDITION_DESCRIPTION: &str = "The built-in row's Agent evaluation: a statement the Automation agent judges before a task's first \
    agent starts (e.g. \"The task is a bug fix\"), with template variables. A no is a miss, as for \
    firstMessageFilter. Null clears. Not settable on To Do or Done.";

/// Who calls, and what these tools need of the app.
#[derive(Clone)]
pub struct TaskTools {
    /// The app has one of these.
    pub counter: Arc<TaskCounter>,
    pub agents: Arc<dyn AgentInventory>,
    /// What was noticed about the arguments of this request, before any tool ran.
    pub notices: Option<Arc<ToolArgumentNotices>>,
    /// The caller's own task.
    pub task_id: Option<String>,
    /// The caller's own session.
    pub session_id: Option<String>,
    /// `MOVE_MESSAGE_MAX_CHARS`
    pub move_message_max_length: usize,
}

fn permission_mode() -> Schema {
    one_of([
        "default",
        "plan",
        "acceptEdits",
        "dontAsk",
        "bypassPermissions",
        "auto",
    ])
}

fn run_mode() -> Schema {
    one_of(["column_settings", "agent_override"])
}

fn session_target() -> Schema {
    one_of(["main", "isolated"])
}

fn session_spawn_strategy() -> Schema {
    one_of(["create_or_resume", "always_spawn_new"])
}

fn auto_command_mode() -> Schema {
    one_of(["immediate", "deferred"])
}

fn plan_approval() -> Schema {
    one_of(["automatic", "manual"])
}

/// A file to attach, as the agent names it.
pub(crate) fn attachment() -> Schema {
    object()
        .field(
            "filePath",
            string().describe("Absolute path to the file to attach"),
        )
        .field(
            "filename",
            string().optional().describe("Override display filename"),
        )
        .into()
}

/// `ARTIFACT_ENTRY_SCHEMA`
fn artifact_entries() -> Schema {
    let entry = object()
        .field("url", string().describe("The link, http or https."))
        .field(
            "name",
            string().max(200).optional().describe(
                "What to call it, e.g. \"Checkout flow\". Omit it and the task shows the name in the \
                link, or the link cut short.",
            ),
        );
    array(entry).max(limit(MAX_TASK_ARTIFACTS)).into()
}

/// `FIRST_MESSAGE_FILTER_SCHEMA`
fn first_message_filter() -> Schema {
    record(string(), unknown())
}

/// What the agent reads about a description that is too long. The original says by how much too, and a schema
/// of `mcp-server` only takes words that are always the same.
fn description_too_long() -> String {
    format!(
        "The description is over the {TASK_DESCRIPTION_MAX_LENGTH} character limit. Shorten it, or attach the rest as a file."
    )
}

/// Where a new task goes, for what is said when its text names another project.
enum Destination {
    ToDo,
    Column(String),
    Backlog,
}

fn is_backlog(column: Option<&str>) -> bool {
    column.is_some_and(|column| trim(column).to_lowercase() == "backlog")
}

/// Without a board it goes to the backlog. A column that cannot be read counts as To Do. The command itself says what is
/// wrong.
fn destination_of(
    context: &dyn CommandContext,
    board_id: Option<&str>,
    column: Option<&str>,
) -> Destination {
    let Some(board_id) = board_id else {
        return Destination::Backlog;
    };
    let Some(name) = column.filter(|name| !name.is_empty()) else {
        return Destination::ToDo;
    };
    match context.column(board_id, Some(name)) {
        Ok(Some(column)) if column.role != Some(OrUnknown::Known(SwimlaneRole::Todo)) => {
            Destination::Column(column.name)
        }
        _ => Destination::ToDo,
    }
}

/// The strong mentions, then the weak ones.
fn in_order(mut mentions: Vec<ProjectMention>) -> Vec<ProjectMention> {
    mentions.sort_by_key(|mention| mention.strength != MentionStrength::Strong);
    mentions
}

fn describe_mentions(mentions: &[ProjectMention]) -> String {
    let describe = |mention: &ProjectMention| {
        let words = match mention.source {
            MentionSource::Title => "the title names",
            MentionSource::Phrase => "the description targets",
            MentionSource::Mention => "the description mentions",
        };
        format!("{words} \"{}\"", sanitize_project_name(&mention.name))
    };
    let mut parts: Vec<_> = mentions.iter().map(describe).collect();
    match parts.pop() {
        Some(last) if !parts.is_empty() => format!("{} and {last}", parts.join(", ")),
        last => last.unwrap_or_default(),
    }
}

/// A project's name the way an agent has to send it.
fn selector(name: &str) -> String {
    stringify(&Value::from(name))
}

/// A new task whose text names other projects than the one it goes to.
struct Misrouted {
    active: String,
    /// The strongest first. There is always one.
    mentions: Vec<ProjectMention>,
    destination: Destination,
}

impl Misrouted {
    /// Why no task is made. One that could not be moved to its project afterwards has to be confirmed first.
    fn refusal(&self) -> Option<String> {
        let first = self.mentions.first()?;
        if first.strength != MentionStrength::Strong {
            return None;
        }
        let (placement, reason) = match &self.destination {
            Destination::ToDo => return None,
            Destination::Backlog => (
                "in the backlog".to_owned(),
                "a backlog item cannot be moved to another project afterwards",
            ),
            Destination::Column(name) => (
                format!("in the \"{}\" column", sanitize_project_name(name)),
                "the column may start an agent, and moving a started task to another project needs the user's yes",
            ),
        };
        Some(format!(
            "Routing check: this task was about to be created {placement} of the active project \"{}\", but {}. \
            No task was created, because {reason}. Re-run kangentic_create_task with project: {} to file it there, \
            or with project: {} to confirm the active project.",
            sanitize_project_name(&self.active),
            describe_mentions(&self.mentions),
            selector(&first.registered_name),
            selector(&self.active),
        ))
    }

    /// What is said after the task was made.
    fn notice(&self) -> Option<String> {
        let first = self.mentions.first()?;
        let active = sanitize_project_name(&self.active);
        let target = selector(&first.registered_name);
        let tag = match first.strength {
            MentionStrength::Strong => "[Routing check]",
            MentionStrength::Weak => "[Routing note]",
        };
        let meant = match self.mentions.as_slice() {
            [only] => format!("\"{}\"", sanitize_project_name(&only.name)),
            _ => "one of them".to_owned(),
        };
        let relocate = format!(
            "call kangentic_move_task_to_project with the task id shown above and targetProject: {target}"
        );
        let fix = match self.destination {
            Destination::Backlog => format!(
                "delete this item with kangentic_delete_backlog_item and create it again with project: {target}"
            ),
            Destination::Column(_) | Destination::ToDo => relocate,
        };
        Some(format!(
            "{tag} Created in the active project \"{active}\", but {}. If {meant} was the target, {fix}. \
            If \"{active}\" was right, ignore this line.",
            describe_mentions(&self.mentions)
        ))
    }
}

/// ` [bug, frontend]`, or nothing for a task without labels.
fn label_suffix(labels: &[String]) -> String {
    if labels.is_empty() {
        String::new()
    } else {
        format!(" [{}]", labels.join(", "))
    }
}

/// The start of a description, for a line of a list.
fn preview(description: &str) -> String {
    if description.is_empty() {
        return String::new();
    }
    let more = if length(description) > 100 { "..." } else { "" };
    format!(" - {}{more}", cut(description, 100))
}

/// What a command answered, as a type of the tool's own.
fn read<T: DeserializeOwned>(data: Value) -> Result<T, ToolError> {
    serde_json::from_value(data).map_err(|error| ToolError::type_error(&error.to_string()))
}

/// The value of an argument an agent may clear with an empty text: `None` when it was left out.
fn cleared_or(text: Option<&str>, resolve: impl Fn(&str) -> String) -> Option<Option<String>> {
    text.map(|text| (!text.is_empty()).then(|| resolve(text)))
}

/// The agents in the task's own settings, and in its column's. Neither, when they cannot be read.
fn agents_of(context: &dyn CommandContext, task: &str) -> (Option<String>, Option<String>) {
    let Ok(Some(task)) = context.task(task) else {
        return (None, None);
    };
    let column = in_database(context, |connection| {
        SwimlaneRepository::new(connection, &SystemStamps).get_by_id(&task.swimlane_id)
    });
    match column {
        Ok(column) => (
            task.agent_override,
            column.and_then(|column| column.agent_override),
        ),
        Err(_) => (None, None),
    }
}

impl TaskTools {
    fn as_agent(&self) -> CallFacts {
        CallFacts {
            is_agent: true,
            task_id: self.task_id.clone(),
            session_id: self.session_id.clone(),
            ..CallFacts::default()
        }
    }

    /// Adds a line when the labels of this call may have been lost on their way here.
    fn with_labels_notice(
        &self,
        result: ToolResult,
        tool: InspectedTool,
        follow_up: &str,
    ) -> ToolResult {
        let notices = self.notices.as_ref();
        let Some(length) =
            notices.and_then(|notices| notices.labels_absent_with_large_description(tool))
        else {
            return result;
        };
        let without = match tool {
            InspectedTool::CreateTask => {
                "If the task should have no labels, pass labels: [] on a call like this one and this line will not appear."
            }
            InspectedTool::UpdateTask => {
                "To keep the task's labels, resend them with the description; labels: [] sets none. Either way this line will not appear."
            }
        };
        append_notice_line(
            result,
            &format!(
                "[Labels not received] This call arrived with no 'labels' argument alongside a {length}-char \
                description - the known large-payload drop upstream of Kangentic, in the MCP client's tool-call emission. \
                The write itself succeeded. If you meant to label this task, {follow_up} now. {without}"
            ),
        )
    }

    async fn create(
        &self,
        resolver: &RequestResolver,
        call: ToolCall,
        project: ResolvedProject,
    ) -> Answer {
        let given = &call.arguments;
        let has_pin = [
            "agentOverride",
            "modelOverride",
            "effortOverride",
            "permissionMode",
        ]
        .iter()
        .any(|name| given.contains_key(*name));
        let run_mode = given.text("runMode");
        if given.contains_key("profile") && (has_pin || run_mode == Some("agent_override")) {
            return Ok(ToolResult::error(
                "Pass either `profile` (per-column settings as the task moves) or the \
                agentOverride/modelOverride/effortOverride/permissionMode pins, or runMode: \
                \"agent_override\" (one set for the task's whole life), not both. No task was created.",
            ));
        }
        if run_mode == Some("column_settings") && has_pin {
            return Ok(ToolResult::error(
                "Pass either the agentOverride/modelOverride/effortOverride/permissionMode pins (which \
                already imply runMode: \"agent_override\") or runMode: \"column_settings\" (follow each \
                column, pinning nothing), not both. No task was created.",
            ));
        }
        let column = given.text("column");
        // First, before anything is compared with a column or counted.
        let board_id = if is_backlog(column) {
            None
        } else {
            let asked = BoardAsked {
                project_id: project.project_id.clone(),
                board: given.text("board").map(str::to_owned),
                own_task_id: project.own_board_task_id.clone(),
                consequence: "No task was created.",
            };
            match project.context.board(asked).await {
                Ok(board) => Some(board.id),
                Err(error) if error.is_refusal() => {
                    return Ok(ToolResult::error(error.to_string()));
                }
                Err(error) => return Err(error),
            }
        };
        let title = given.text("title").unwrap_or_default();
        let description = given.text("description").unwrap_or_default();
        let mut misrouted = None;
        if project.is_default && trim(given.text("project").unwrap_or_default()).is_empty() {
            let mentions = in_order(detect_cross_project_mention(resolver, title, description)?);
            if !mentions.is_empty() {
                misrouted = Some(Misrouted {
                    active: project.project_name.clone(),
                    mentions,
                    destination: destination_of(&*project.context, board_id.as_deref(), column),
                });
            }
        }
        if let Some(refusal) = misrouted.as_ref().and_then(Misrouted::refusal) {
            return Ok(ToolResult::error(refusal));
        }
        let agent = given
            .text("agentOverride")
            .filter(|agent| !agent.is_empty());
        let model = cleared_or(given.text("modelOverride"), resolve_spaced_model_name).flatten();
        let effort = cleared_or(given.text("effortOverride"), resolve_effort_selector).flatten();
        let is_set = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
        if let Some(board_id) = &board_id
            && (agent.is_some() || is_set(&model) || is_set(&effort))
        {
            let lane = project.context.column(board_id, filled(column));
            let lane = lane.ok().flatten();
            let project_agent = resolver.project_default_agent(&project.project_id)?;
            let overrides = SpawnOverrides {
                agent,
                model: model.as_deref(),
                effort: effort.as_deref(),
                task_agent: None,
                column_agent: lane
                    .as_ref()
                    .and_then(|lane| lane.agent_override.as_deref()),
                project_agent: project_agent.as_deref(),
            };
            let config = resolver.agent_validation_config();
            if let Some(rejection) =
                validate_spawn_overrides(&overrides, &config, &*self.agents).await
            {
                return Ok(ToolResult::error(format!(
                    "{rejection} No task was created."
                )));
            }
        }
        if !self.counter.try_reserve() {
            return Ok(ToolResult::error(format!(
                "Task-creation limit reached: this Kangentic MCP server already created its maximum of {} tasks \
                since the app launched (a runaway-loop safeguard). Restart Kangentic to reset.",
                self.counter.limit()
            )));
        }
        let mut params = Map::new();
        params.insert("title".to_owned(), json!(title));
        params.insert("description".to_owned(), json!(description));
        let names = [
            "column",
            "priority",
            "labels",
            "branchName",
            "baseBranch",
            "useWorktree",
            "attachments",
            "agentOverride",
            "modelOverride",
            "effortOverride",
            "permissionMode",
            "autoCommand",
            "profile",
            "runMode",
            "prUrl",
            "prNumber",
            "artifacts",
            "automationsDisabled",
        ];
        for name in names {
            let value = match name {
                "modelOverride" => json!(model),
                "effortOverride" => json!(effort),
                name => given.get(name).cloned().unwrap_or_default(),
            };
            params.insert(name.to_owned(), value);
            if name == "column" {
                params.extend(board_param(&call));
            }
        }
        let result = project
            .call(
                "create_task",
                params,
                CallFacts::default(),
                "Failed to create task",
            )
            .await;
        let follow_up = if is_backlog(column) {
            "send a labels-only kangentic_update_backlog_item for the backlog id shown above"
        } else {
            "send a labels-only kangentic_update_task for the task id shown above"
        };
        let result = self.with_labels_notice(result, InspectedTool::CreateTask, follow_up);
        Ok(match misrouted.as_ref().and_then(Misrouted::notice) {
            Some(notice) => append_notice_line(result, &notice),
            None => result,
        })
    }

    async fn update(
        &self,
        resolver: &RequestResolver,
        call: ToolCall,
        project: ResolvedProject,
    ) -> Answer {
        let given = &call.arguments;
        let task_id = given.text("taskId").unwrap_or_default();
        let model = cleared_or(given.text("model"), resolve_spaced_model_name);
        let effort = cleared_or(given.text("effort"), resolve_effort_selector);
        let agent = given.text("agent");
        let set = |text: Option<&Option<String>>| {
            let text = text.cloned().flatten();
            text.filter(|text| !text.is_empty())
        };
        let (new_model, new_effort) = (set(model.as_ref()), set(effort.as_ref()));
        if new_model.is_some()
            || new_effort.is_some()
            || agent.is_some_and(|agent| !agent.is_empty())
        {
            let (task_agent, column_agent) = agents_of(&*project.context, task_id);
            let project_agent = resolver.project_default_agent(&project.project_id)?;
            let overrides = SpawnOverrides {
                agent,
                model: new_model.as_deref(),
                effort: new_effort.as_deref(),
                // An empty text takes the pin off in this same call.
                task_agent: task_agent.as_deref().filter(|_| agent != Some("")),
                column_agent: column_agent.as_deref(),
                project_agent: project_agent.as_deref(),
            };
            let config = resolver.agent_validation_config();
            if let Some(rejection) =
                validate_spawn_overrides(&overrides, &config, &*self.agents).await
            {
                return Ok(ToolResult::error(format!(
                    "{rejection} The task was not updated."
                )));
            }
        }
        let mut params = Map::new();
        for name in UPDATED {
            let value = match name {
                "taskId" => Some(json!(task_id)),
                "model" => model.as_ref().map(|model| json!(model)),
                "effort" => effort.as_ref().map(|effort| json!(effort)),
                "permissionMode" | "profile" => {
                    let empty = given.text(name) == Some("");
                    given
                        .get(name)
                        .map(|value| if empty { Value::Null } else { value.clone() })
                }
                "runMode" | "planApproval" => given.get(name).cloned(),
                name => Some(given.get(name).cloned().unwrap_or_default()),
            };
            if let Some(value) = value {
                params.insert(name.to_owned(), value);
            }
        }
        let result = project
            .call(
                "update_task",
                params,
                self.as_agent(),
                "Failed to update task",
            )
            .await;
        let follow_up =
            format!("send a labels-only kangentic_update_task for taskId \"{task_id}\"");
        Ok(self.with_labels_notice(result, InspectedTool::UpdateTask, &follow_up))
    }
}

/// What `update_task` gets, in this order.
const UPDATED: [&str; 23] = [
    "taskId",
    "title",
    "description",
    "descriptionEdits",
    "appendDescription",
    "prUrl",
    "prNumber",
    "agent",
    "priority",
    "labels",
    "baseBranch",
    "useWorktree",
    "model",
    "effort",
    "permissionMode",
    "profile",
    "runMode",
    "attachments",
    "addArtifacts",
    "removeArtifacts",
    "renameArtifacts",
    "automationsDisabled",
    "planApproval",
];

/// Why an update makes no sense, whatever the task.
fn update_refusal(given: &Map<String, Value>) -> Option<&'static str> {
    let has = |name: &str| given.contains_key(name);
    let is_set = |name: &str| given.text(name).is_some_and(|text| !text.is_empty());
    if !UPDATED[1..].iter().any(|name| has(name)) {
        return Some("Provide at least one field to update.");
    }
    if has("description") && (has("descriptionEdits") || has("appendDescription")) {
        return Some(
            "Pass either `description` (full replace) or `descriptionEdits`/`appendDescription` \
            (in-place edits), not both.",
        );
    }
    let has_pin = is_set("model") || is_set("effort") || is_set("permissionMode");
    let run_mode = given.text("runMode");
    if is_set("profile") && (has_pin || run_mode == Some("agent_override")) {
        return Some(
            "Pass either `profile` (per-column settings as the task moves) or the \
            model/effort/permissionMode pins, or runMode: \"agent_override\" (one set for the task's \
            whole life), not both.",
        );
    }
    if run_mode == Some("column_settings") && has_pin {
        return Some(
            "Pass either the model/effort/permissionMode pins (which already imply runMode: \
            \"agent_override\") or runMode: \"column_settings\" (follow each column, clearing the \
            pins), not both.",
        );
    }
    None
}

/// A command's argument `board`, when the agent gave one.
fn board_param(call: &ToolCall) -> Option<(String, Value)> {
    let board = call.arguments.get("board")?;
    Some(("board".to_owned(), board.clone()))
}

/// The column of a listed task, behind its board when the list covers several.
fn column_on_board(board: Option<&str>, column: &str) -> String {
    board.map_or_else(|| column.to_owned(), |board| format!("{board} > {column}"))
}

async fn list_columns(call: ToolCall, project: ResolvedProject) -> Answer {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Column {
        name: String,
        board: Option<String>,
        role: Option<String>,
        #[serde(default)]
        task_count: u64,
        completed_count: Option<u64>,
        session_target: Option<String>,
        description: Option<String>,
        plan_approval: Option<PlanApproval>,
        #[serde(default)]
        person_gate: bool,
    }
    let response = project
        .run(
            "list_columns",
            board_param(&call).into_iter().collect(),
            CallFacts::default(),
        )
        .await;
    if !response.success {
        return Ok(failed("Failed to list columns", response.error));
    }
    let line = |column: &Column| {
        let role =
            filled(column.role.as_deref()).map_or_else(String::new, |role| format!(" ({role})"));
        let count = match column.completed_count {
            Some(count) => format!("{count} completed"),
            None => format!("{} task(s)", column.task_count),
        };
        let isolated = match column.session_target.as_deref() {
            Some("isolated") => " [isolated session]",
            _ => "",
        };
        let plan = match column.plan_approval {
            Some(PlanApproval::Manual) => " [plan approval: Manual]",
            Some(PlanApproval::Automatic) => " [plan approval: Automatic]",
            None => "",
        };
        let gate = if column.person_gate {
            format!("\n  {PERSON_GATE_LINE}")
        } else {
            String::new()
        };
        let purpose = filled(column.description.as_deref());
        let purpose = purpose.map_or_else(String::new, |purpose| format!("\n  Purpose: {purpose}"));
        format!(
            "- {}{role}: {count}{isolated}{plan}{gate}{purpose}",
            column.name
        )
    };
    let columns: Vec<Column> = read(response.data)?;
    let mut lines = Vec::new();
    let mut last_board = None;
    for column in &columns {
        // Two boards can have columns of the same names, so each board's come under its name.
        if let Some(board) = column.board.as_ref()
            && last_board != Some(board)
        {
            lines.push(format!("Board \"{board}\":"));
        }
        last_board = column.board.as_ref();
        lines.push(line(column));
    }
    Ok(ToolResult::text(lines.join("\n")))
}

async fn list_tasks(call: ToolCall, project: ResolvedProject) -> Answer {
    /// `ListedTask`
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Listed {
        id: String,
        display_id: i64,
        title: String,
        description: String,
        column: String,
        board: Option<String>,
        position: i64,
        labels: Vec<String>,
        agent_state: Option<String>,
    }
    let column = call.arguments.get("column").cloned().unwrap_or_default();
    let params = std::iter::once(("column".to_owned(), column)).chain(board_param(&call));
    let response = project
        .run("list_tasks", params.collect(), CallFacts::default())
        .await;
    if !response.success {
        return Ok(failed("Failed to list tasks", response.error));
    }
    let tasks: Vec<Listed> = read(response.data)?;
    if tasks.is_empty() {
        let column = call
            .arguments
            .text("column")
            .filter(|column| !column.is_empty());
        let place = column.map_or_else(String::new, |column| format!(" in \"{column}\""));
        return Ok(ToolResult::text(format!("No tasks found{place}.")));
    }
    let line = |task: &Listed| {
        let column = column_on_board(task.board.as_deref(), &task.column);
        format!(
            "- [{}] {}{}{} (#{}, id: {}, position: {})",
            project
                .context
                .column_with_agent_state(&column, task.agent_state.as_deref()),
            task.title,
            label_suffix(&task.labels),
            preview(&task.description),
            task.display_id,
            task.id,
            task.position,
        )
    };
    let lines: Vec<_> = tasks.iter().map(line).collect();
    Ok(ToolResult::text(lines.join("\n")))
}

async fn search_tasks(call: ToolCall, project: ResolvedProject) -> Answer {
    /// `BoardHit`
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct OnBoard {
        id: String,
        display_id: i64,
        title: String,
        description: String,
        column: String,
        board: Option<String>,
        status: String,
        labels: Vec<String>,
    }
    /// `BacklogHit`
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct InBacklog {
        id: String,
        title: String,
        description: String,
        priority_label: String,
        labels: Vec<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found {
        tasks: Vec<OnBoard>,
        backlog: Vec<InBacklog>,
        total_active: u64,
        total_completed: u64,
        total_backlog: u64,
        scope: String,
    }
    let given = &call.arguments;
    let query = given.text("query").unwrap_or_default();
    let scope = given.text("scope").unwrap_or("both");
    let mut params = Map::new();
    params.insert("query".to_owned(), json!(query));
    params.insert(
        "status".to_owned(),
        json!(given.text("status").unwrap_or("all")),
    );
    params.insert("scope".to_owned(), json!(scope));
    params.extend(board_param(&call));
    let response = project
        .run("search_tasks", params, CallFacts::default())
        .await;
    if !response.success {
        return Ok(failed("Failed to search tasks", response.error));
    }
    let found: Found = read(response.data)?;
    let (on_board, in_backlog) = (found.tasks.len(), found.backlog.len());
    if on_board + in_backlog == 0 {
        return Ok(ToolResult::text(format!(
            "No tasks matching \"{query}\" found (scope: {}).",
            found.scope
        )));
    }
    let (active, completed, backlog) = (
        found.total_active,
        found.total_completed,
        found.total_backlog,
    );
    let mut sections = vec![match scope {
        "both" => format!(
            "Found {} item(s) matching \"{query}\" ({active} active, {completed} completed, {backlog} backlog):",
            on_board + in_backlog
        ),
        "board" => format!(
            "Found {on_board} board task(s) matching \"{query}\" ({active} active, {completed} completed):"
        ),
        _ => format!("Found {backlog} backlog item(s) matching \"{query}\":"),
    }];
    if on_board > 0 && scope == "both" {
        sections.push(format!("\nBoard ({on_board}):"));
    }
    sections.extend(found.tasks.iter().map(|task| {
        let place = match (task.status.as_str(), &task.board) {
            ("completed", None) => "completed".to_owned(),
            ("completed", Some(board)) => format!("{board}, completed"),
            _ => column_on_board(task.board.as_deref(), &task.column),
        };
        format!(
            "- {} [{place}]{}{} (#{}, id: {})",
            task.title,
            label_suffix(&task.labels),
            preview(&task.description),
            task.display_id,
            task.id
        )
    }));
    if in_backlog > 0 && scope == "both" {
        sections.push(format!("\nBacklog ({in_backlog}):"));
    }
    sections.extend(found.backlog.iter().map(|item| {
        format!(
            "- {} ({}){}{} (id: {})",
            item.title,
            item.priority_label,
            label_suffix(&item.labels),
            preview(&item.description),
            item.id
        )
    }));
    Ok(ToolResult::text(sections.join("\n")))
}

async fn move_to_project(
    resolver: &RequestResolver,
    (caller_task, caller_session): (Option<String>, Option<String>),
    call: ToolCall,
) -> Answer {
    let given = &call.arguments;
    let project = |name| resolver.resolve_project(given.text(name));
    let (target, source) =
        match project("targetProject").and_then(|target| Ok((target, project("project")?))) {
            Ok(projects) => projects,
            Err(Unresolved::Refused(why)) => return Ok(ToolResult::error(why)),
            Err(Unresolved::Failed(error)) => return Err(error),
        };
    if source.project_id == target.project_id {
        return Ok(ToolResult::error(
            "Source and target are the same project. Use kangentic_move_task to move a task between \
            columns or boards within a project.",
        ));
    }
    let asked = ProjectMove {
        task: given.text("taskId").unwrap_or_default().to_owned(),
        column: given.text("column").map(str::to_owned),
        board: given.text("board").map(str::to_owned),
        target_project_id: target.project_id.clone(),
    };
    let moved = async {
        let asker = ProjectMoveAsker {
            source: resolver.in_question(&source)?,
            target: resolver.in_question(&target)?,
            task_id: caller_task,
        };
        let describe = || source.context.describe_project_move(&asked, asker.clone());
        let is_started = describe().await?.is_some();
        let response = if is_started {
            let caller = DeedCaller {
                context: &*source.context,
                session_id: caller_session.as_deref(),
                otherwise: "Tell them they can ask for this move in a Command Terminal.",
            };
            let changed = || {
                let words = "The task changed, so it was not moved. Make the same call again.";
                ToolError::refused(words.to_owned())
            };
            let still_started = || async { describe().await?.ok_or_else(changed) };
            let moving = async {
                owners_yes(caller, still_started).await?;
                source.context.move_task_to_project(&asked, true).await
            };
            resolver.change_places(moving).await?
        } else {
            source.context.move_task_to_project(&asked, false).await?
        };
        if !response.success {
            let error = response.error;
            return Ok(ToolResult::error(
                error.unwrap_or_else(|| "Failed to move task to project".to_owned()),
            ));
        }
        Ok(ToolResult::text(response.message.unwrap_or_else(
            || match &response.data {
                Value::Null => "{}".to_owned(),
                data => stringify(data),
            },
        )))
    };
    // The agent reads why it failed. Nobody else hears of it, as in the original.
    let moved: Answer = moved.await;
    Ok(moved.unwrap_or_else(|error| ToolResult::error(error.to_string())))
}

/// The tasks of a board, and its columns.
pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, app: &TaskTools) {
    add_reads(tools, resolver, app);
    add_changes(tools, resolver, app);
    add_columns(tools, resolver);
    add_removals(tools, resolver, app);
}

fn add_reads(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, app: &TaskTools) {
    let label_guide = label_entry_guide();
    let (task_tools, own_resolver) = (app.clone(), Arc::clone(resolver));
    tools.add_in_project(
        resolver,
        Definition::new("kangentic_create_task")
            .description(
                "Create a task on the Kangentic board or in the backlog. The only task-creation tool: use \
                it for \"create a task\", \"add a todo\", \"add to backlog\" and the like. ATTACHMENTS \
                RULE: when the prompt references local files by absolute path (handoffs, mockups, \
                screenshots, specs, transcripts), pass them in `attachments` on this same call. Default to \
                attaching; skip only files the user said are for context only. With no `column` the task \
                lands in the active board's To Do, never the backlog; `column: \"Backlog\"` \
                (case-insensitive) makes a backlog item, and any other column name lands it in that \
                column. With worktrees on (the project default) a board task gets its own worktree and \
                branch; with `useWorktree: false` the agent works in the project directory on the branch \
                already checked out. When the prompt names a different Kangentic project, however it is \
                phrased (\"in X\", \"the X board\", \"X's backlog\"), pass it as `project`. With `project` \
                omitted, a create whose text names another project still lands here and the response gives \
                the kangentic_move_task_to_project call that relocates it; a source mention (\"ported from \
                X\") can be ignored. A create into the Backlog or a column other than To Do is refused \
                instead when the title names an identifier-like project (\"orbit-api\") or a targeting \
                phrase (\"add it to X\") names one, since such a task cannot be moved to another project \
                afterwards. LABELS WITH A LONG DESCRIPTION: with a description of roughly 1KB or more, \
                labels can be dropped before they reach the server, so create without them and set them in \
                a labels-only kangentic_update_task call right after. Pass `labels: []` when the task \
                should have none, so the server adds no note.",
            )
            .arguments(
                object()
                    .field(
                        "title",
                        string().max(200).describe("Task title (max 200 characters)"),
                    )
                    .field(
                        "description",
                        string()
                            .max(limit(TASK_DESCRIPTION_MAX_LENGTH))
                            .message(description_too_long())
                            .optional()
                            .describe(format!(
                                "Task description. Supports markdown. At most \
                                {TASK_DESCRIPTION_MAX_LENGTH} characters: it rides the agent's command \
                                line. Attach longer material as a file."
                            )),
                    )
                    .field(
                        "column",
                        string().optional().describe(
                            "Target column name. Defaults to the To Do column on the active board. Use \
                            kangentic_list_columns to see board columns. The done-role column is not a \
                            valid target here (creating a task there would archive it off the board \
                            immediately); create it on the board and move it with kangentic_move_task. \
                            Pass \"Backlog\" (case-insensitive) to create a backlog item instead of a \
                            board task. Only route to the backlog when the user explicitly asks for \
                            the backlog.",
                        ),
                    )
                    .field(
                        "priority",
                        priority().optional().describe(format!(
                            "Priority (default 0). {PRIORITY_GUIDE} Applies to both board tasks \
                            and backlog items."
                        )),
                    )
                    .field(
                        "labels",
                        array(label_entry()).optional().describe(format!(
                            "Labels for categorization. Applies to both board tasks and backlog \
                            items. {label_guide}"
                        )),
                    )
                    .field(
                        "branchName",
                        string().optional().describe(
                            "Custom git branch name for the task (e.g. \"bugfix/login-screen\"). If \
                            omitted, a branch name is auto-generated from the title. Recorded on the \
                            task and checked out when its worktree is created; with `useWorktree: \
                            false` nothing is checked out, but the conflict check below still applies, \
                            since the task can gain a worktree later. Board tasks only - ignored for \
                            backlog. Git allows a branch in only one working tree at a time, so if \
                            this branch is already checked out anywhere (including the user's main \
                            checkout) the call is REJECTED and no task is created - the response names \
                            the path holding it.",
                        ),
                    )
                    .field(
                        "baseBranch",
                        string().optional().describe(
                            "What to create the task branch from: a branch (e.g. \"develop\", \
                            \"main\"), a tag (e.g. \"v2.4.0\") or a commit SHA. A tag or commit needs \
                            a worktree or a branchName. Defaults to the project setting. Board tasks \
                            only - ignored for backlog.",
                        ),
                    )
                    .field(
                        "useWorktree",
                        boolean().optional().describe(
                            "Whether to use a git worktree for isolation. Omit to get one whenever the \
                            project allows worktrees. Set true and the task gets its own worktree \
                            checked out on its own branch. Set false and nothing is checked out at \
                            all: no worktree is created, the user's working tree is untouched, and the \
                            agent runs in the project directory on whatever branch the repo currently \
                            has out. Ignored while the project has worktrees turned off in its Git \
                            settings. Board tasks only - ignored for backlog.",
                        ),
                    )
                    .field(
                        "attachments",
                        array(attachment()).optional().describe(
                            "File attachments. Always include here any local files the user referenced \
                            in the prompt by absolute path - reading a file for context does not \
                            replace attaching it. Each entry needs `filePath` (absolute) and may \
                            override the display `filename`. Skip only when the user explicitly said \
                            the file is \"for context only, don't attach.\"",
                        ),
                    )
                    .field(
                        "agentOverride",
                        string().optional().describe(
                            "Pin a specific agent for this task's entire lifetime (e.g. \"claude\", \
                            \"codex\"). Locks against column moves, same as the New Task dialog's \
                            Advanced section. Rejected at once if it is not a registered agent, with \
                            the valid names listed. Omit to resolve through the normal chain: column \
                            override -> project default -> app default.",
                        ),
                    )
                    .field(
                        "modelOverride",
                        string().max(200).optional().describe(
                            "Model to spawn this task with (e.g. \"opus\", \"claude-opus-4-8\", or the \
                            friendly \"Opus 4.8\"). A friendly versioned name is converted to the CLI \
                            id, then checked against the models the resolved agent actually offers; an \
                            unknown one is rejected here with the valid list, rather than failing \
                            later at spawn. When that agent enumerates no models, the value is \
                            accepted as given and its CLI remains the final validator. Omit to resolve \
                            through the normal chain: column override -> project default -> agent \
                            default.",
                        ),
                    )
                    .field(
                        "effortOverride",
                        string().max(50).optional().describe(
                            "Effort/reasoning level to spawn this task with (e.g. \"xhigh\", \
                            \"high\"). Valid values are agent-specific and are checked here against \
                            the resolved agent, so an unknown one is rejected with the valid list \
                            instead of failing later at spawn. An agent with no effort levels (several \
                            have none) accepts any value. Omit to resolve through the normal chain: \
                            column override -> project default -> agent default.",
                        ),
                    )
                    .field(
                        "permissionMode",
                        permission_mode().optional().describe(
                            "Permission mode to spawn this task with. Omit to resolve through the \
                            normal chain: column override -> project default -> app default.",
                        ),
                    )
                    .field(
                        "autoCommand",
                        string().max(4000).optional().describe(
                            "Slash command to run once the agent spawns for this task (e.g. \
                            \"/code-review\", \"/release\"). Overrides the destination column's \
                            auto_command for this task only. Not surfaced in the UI - MCP-only.",
                        ),
                    )
                    .field(
                        "profile",
                        string().optional().describe(
                            "Board Profile this task rides (name or id) - an alternate set of \
                            per-column agent/model/effort settings, applied as the task moves. \
                            Mutually exclusive with the four *Override fields above: a profile changes \
                            per column, those pin one value for the task's whole life, so passing both \
                            is rejected. Omit for \"Default\" (every column uses its own settings). \
                            Use kangentic_list_board_profiles to see the board's profiles.",
                        ),
                    )
                    .field(
                        "runMode",
                        run_mode().optional().describe(
                            "How this task gets its agent settings. \"column_settings\" (the default) \
                            follows each column the task moves through. \"agent_override\" pins \
                            agent/model/effort/permission for the task's whole life; any field you \
                            leave unset is resolved dynamically until the task first spawns, which \
                            then locks all four. Pass \"agent_override\" on its own to pin whatever \
                            the task would resolve to today. Passing any of the four *Override fields \
                            implies \"agent_override\", so you only need this to choose override mode \
                            without pinning anything - and pairing a pin with \"column_settings\" is \
                            rejected as a contradiction. Mutually exclusive with `profile`.",
                        ),
                    )
                    .field(
                        "prUrl",
                        string().url().optional().describe(
                            "Pull request URL this task is about (e.g. \
                            https://github.com/owner/repo/pull/123). Set this when filing a review \
                            task for an existing PR - it is what links the task to that PR. Writing \
                            the URL into `description` instead does NOT link it. Board tasks only - \
                            ignored for backlog.",
                        ),
                    )
                    .field(
                        "prNumber",
                        number().int().positive().optional().describe(
                            "Pull request number this task is about. Pass alongside `prUrl`. Board \
                            tasks only - ignored for backlog.",
                        ),
                    )
                    .field(
                        "artifacts",
                        artifact_entries().optional().describe(format!(
                            "Links the task starts with as artifacts. {ARTIFACT_GUIDE} Board tasks \
                            only - ignored for backlog."
                        )),
                    )
                    .field(
                        "automationsDisabled",
                        boolean().optional().describe(AUTOMATIONS_DISABLED_DESCRIPTION),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Annotate::Always,
        move |call, project| {
            let (task_tools, resolver) = (task_tools.clone(), Arc::clone(&own_resolver));
            async move { task_tools.create(&resolver, call, project).await }
        },
    );
    tools.add_in_project(
        resolver,
        Definition::new("kangentic_list_columns")
            .description(
                "List every column (swimlane) on the Kangentic board, in board order, with names, roles, \
                and task counts. The `(done)` column is included and is where finished work goes - it \
                reports a completed count rather than a live task count, because moving a task there \
                archives it off the board. Never treat the last column in this list as the finish line; \
                read the roles. A column marked `[isolated session]` runs tasks on its own conversation \
                rather than the task's main one. A plan-mode column is marked with its plan approval: \
                `[plan approval: Manual]` stops each plan for a person in the task's terminal, and `[plan \
                approval: Automatic]` approves it and moves on, where the task's agent can approve plans. \
                A column whose own automations make it a person's gate has the line \"Only a person moves \
                a card out of it.\" below: a workflow card always waits for the user there. A column with \
                a description shows it on a `Purpose:` line below: what the column does and which work \
                needs it, so a workflow task's route can skip a column its work does not need. Pass \
                `project` to list columns from a different project.",
            )
            .arguments(
                object()
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Annotate::OtherProjects,
        list_columns,
    );
    tools.add_in_project(
        resolver,
        Definition::new("kangentic_list_tasks")
            .description(
                "List tasks on the Kangentic board, in board order (top to bottom within each column). \
                Optionally filter by column name. Each task reports `position`, its zero-based ordinal \
                slot within its own column - the same slot kangentic_move_task and kangentic_reorder_tasks \
                accept, so a listing can be read and handed straight back. Pass `project` to list tasks \
                from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string()
                            .optional()
                            .describe("Filter by column name. If omitted, returns all tasks."),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Annotate::OtherProjects,
        list_tasks,
    );
    tools.add_in_project(
        resolver,
        Definition::new("kangentic_search_tasks")
            .description(
                "Search by keyword across BOTH the board (active + completed/archived tasks) AND the \
                backlog. This is the default tool to reach for when you want to find a task by title, \
                description, or backlog label - it covers items regardless of whether they have been \
                promoted from backlog to board. Use `scope` to narrow to one surface, and `status` to \
                narrow board hits to active or completed. Pass `project` to search a different project.",
            )
            .arguments(
                object()
                    .field(
                        "query",
                        string().describe(
                            "Search keyword or phrase to match against task titles and descriptions \
                            (case-insensitive). Backlog hits also match on labels. A \"#<number>\" \
                            query (e.g. \"#42\") is a ticket lookup instead of a text search: it \
                            matches board tasks whose display ID prefix-matches the number (\"#4\" \
                            matches #4, #40, #400) and returns no backlog hits, since backlog items \
                            have no display ID. A bare number with no \"#\" stays a text search; for \
                            an exact single-task lookup by number, kangentic_find_task with displayId \
                            is more direct.",
                        ),
                    )
                    .field(
                        "scope",
                        one_of(["board", "backlog", "both"]).optional().describe(
                            "Which surface to search. \"both\" (default) covers board tasks and \
                            backlog items in one call. \"board\" restricts to the kanban board. \
                            \"backlog\" restricts to backlog items - note that pairing \"backlog\" \
                            with a \"#<number>\" ticket query always returns empty, since backlog \
                            items have no display ID; drop the \"#\" to text-search the backlog.",
                        ),
                    )
                    .field(
                        "status",
                        one_of(["active", "completed", "all"]).optional().describe(
                            "Filter board hits by status. \"active\" = on the board, \"completed\" = \
                            in Done/archived. Ignored for backlog hits. Defaults to \"all\".",
                        ),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Annotate::OtherProjects,
        search_tasks,
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_task_stats")
            .description(
                "Get session metrics and statistics for tasks. Returns token usage, cost, duration, tool \
                calls, and lines changed. For a specific taskId it also breaks the task down by subagent \
                type (which Task-tool subagent burned what on a fan-out task such as a code review), whose \
                cost is already inside the reported total. Can query a specific task or get a summary \
                across all completed tasks, optionally filtered by keyword. Pass `project` to query a \
                different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID). If omitted, \
                            returns aggregate stats across completed tasks.",
                        ),
                    )
                    .field(
                        "query",
                        string().optional().describe(
                            "Filter completed tasks by keyword in title/description before aggregating \
                            stats.",
                        ),
                    )
                    .field(
                        "sortBy",
                        one_of(["tokens", "cost", "duration", "toolCalls", "linesChanged"])
                            .optional()
                            .describe(
                                "Sort results by this metric (descending). Defaults to \"tokens\". Only \
                                applies when querying multiple tasks.",
                            ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_task_stats", "Failed to get task stats")
            .or_null(["taskId", "query"])
            .or("sortBy", "tokens"),
    );
    let find = Arc::new(Forward::to("find_task", "Failed to find task").or_null([
        "displayId",
        "id",
        "branch",
        "title",
        "prNumber",
    ]));
    let own_resolver = Arc::clone(resolver);
    tools.add(
        Definition::new("kangentic_find_task")
            .description(
                "Find a task or backlog item by display ID (e.g. 24, the \"#24\" shown in the UI), UUID, \
                branch name, title keyword, or PR number. Returns full board-task details (branch_name, \
                worktree, PR info, column) and/or matching backlog items; a finished task also carries its \
                summary (what it set out to do and did), the default-branch commits linked to it, and the \
                files its sessions changed, so \"what did #412 ship?\" is one call. The `id` (UUID) and \
                `title` filters span both board and backlog; `displayId`, `branch`, and `prNumber` are \
                board-only since backlog items don't carry those fields. Use displayId for the fastest \
                exact lookup when the user references a task by its \"#N\" identifier. Pass `project` to \
                look up a task in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "displayId",
                        number().int().positive().optional().describe(
                            "Numeric task display ID shown in the UI (e.g. 24 for \"#24\"). \
                            Board-only, exact match.",
                        ),
                    )
                    .field(
                        "id",
                        string()
                            .optional()
                            .describe("Full UUID. Matches against board-task UUIDs and backlog-item UUIDs."),
                    )
                    .field(
                        "branch",
                        string().optional().describe(
                            "Git branch name to search for (matches the tasks.branch_name column, \
                            exact or partial, e.g. \"feature/92294\"). Board-only.",
                        ),
                    )
                    .field(
                        "title",
                        string().optional().describe(
                            "Keyword to search in titles (case-insensitive). Matches board tasks and \
                            backlog items.",
                        ),
                    )
                    .field(
                        "prNumber",
                        number()
                            .optional()
                            .describe("Pull request number to search for. Board-only."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        move |call| {
            let (find, resolver) = (Arc::clone(&find), Arc::clone(&own_resolver));
            async move {
                let has = |name: &str| call.arguments.text(name).is_some_and(|text| !text.is_empty());
                let has_number = |name: &str| call.arguments.contains_key(name);
                let is_asked = has_number("displayId")
                    || has("id")
                    || has("branch")
                    || has("title")
                    || has_number("prNumber");
                if !is_asked {
                    return Ok(ToolResult::error(
                        "Provide at least one search parameter: displayId, id, branch, title, or prNumber.",
                    ));
                }
                find.run(&resolver, call).await
            }
        },
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_task_report")
            .description(
                "A task's completed-view report as JSON: its route (time and stays per column), start and \
                end, its agent time split into active and waiting on you (`activity`, null for a task with \
                no recorded activity), every commit linked to it, and each changed file with status and \
                lines added and removed. Lists are capped and carry their full counts. Pass `project` to \
                read a task in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_task_report", "Failed to get task report").pass(["taskId"]),
    );
    let caller = CallFacts {
        task_id: app.task_id.clone(),
        ..CallFacts::default()
    };
    let own_resolver = Arc::clone(resolver);
    tools.add(
        Definition::new("kangentic_get_current_task")
            .description(
                "Resolve the Kangentic task that corresponds to the current working directory and/or git \
                branch. Use this at the start of work in a worktree to confirm which task you are \
                operating on (e.g. before commits, PRs, or merge-back). Pass the agent's CWD and/or \
                current branch name, or neither to get your own task. Matches against tasks.worktree_path \
                (full path or .kangentic/worktrees/<folder> segment) and tasks.branch_name, then falls \
                back to your own task. On a remote project the worktree is the host's path. Returns the \
                same details as kangentic_find_task: the branch, worktree and PR, and what the Knowledge \
                Graph knows about the task. It does not report dev-server ports - use \
                kangentic_check_dev_ports for those, which probes each port besides. Nothing is reserved \
                automatically - use kangentic_reserve_dev_ports when you are about to start a dev server \
                and the project's configured port might already be taken by a sibling task running at the \
                same time.",
            )
            .arguments(
                object()
                    .field(
                        "cwd",
                        string().optional().describe(
                            "Absolute working directory path. The tool extracts the worktree folder \
                            name from .kangentic/worktrees/<folder> and matches against \
                            tasks.worktree_path.",
                        ),
                    )
                    .field(
                        "branch",
                        string().optional().describe(
                            "Current git branch name. Exact (case-insensitive) match against \
                            tasks.branch_name.",
                        ),
                    ),
            )
            .access(Access::ReadOnly),
        move |call| {
            let (project, caller) = (own_resolver.default_project(), caller.clone());
            async move {
                let given = |name: &str| {
                    (
                        name.to_owned(),
                        call.arguments.get(name).cloned().unwrap_or_default(),
                    )
                };
                let params = Map::from_iter([given("cwd"), given("branch")]);
                Ok(project
                    .call("get_current_task", params, caller, "Failed to get current task")
                    .await)
            }
        },
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_board_summary")
            .description(
                "Get a high-level summary of the Kangentic board: task counts per column, the board's \
                label vocabulary with use counts and colors, the label palette, the project's priority \
                scale, active sessions, completed task count, and aggregate cost/token usage across all \
                sessions. Call this before labelling a task or setting its priority to see what labels the \
                board already uses (counted across active, completed, and backlog items) instead of \
                inventing a near-duplicate, and what each priority number means on this project. Pass \
                `project` to summarize a different project.",
            )
            .arguments(
                object()
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("board_summary", "Failed to get board summary").pass(["board"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_column_detail")
            .description(
                "Get detailed configuration for a board column: automation settings (auto-spawn, \
                auto-command, permission mode), plan exit target, role, and visual settings. Also returns \
                `taskOrder`, the column's tasks top to bottom with their zero-based ordinal `position`, \
                which makes this a complete read-before-write call for kangentic_reorder_tasks. Pass \
                `project` to inspect a column in a different project.",
            )
            .arguments(
                object()
                    .field("column", string().describe("Column name (case-insensitive)."))
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_column_detail", "Failed to get column detail").pass(["column", "board"]),
    );
}

fn add_changes(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, app: &TaskTools) {
    let label_guide = label_entry_guide();
    let as_agent = app.as_agent();
    let (task_tools, own_resolver) = (app.clone(), Arc::clone(resolver));
    tools.add(
        Definition::new("kangentic_update_task")
            .description(
                "Update an existing task. Supports title, description (full replace, in-place find/replace \
                edits, or append), PR info, agent assignment, priority, labels, base branch, worktree \
                toggle, disabling or enabling its column automations, a workflow task's own plan approval, \
                attaching files, and adding or removing artifacts (links to its designs, diagrams, \
                documents and published pages). To move a task between columns, use kangentic_move_task \
                instead. Setting model, effort, profile, or runMode on a task with a running session \
                restarts that session onto the new settings unless it already runs at them, which ends its \
                current turn (your own turn, if it is your task). A queued session is not restarted. Its \
                waiting command is rebuilt, so it keeps its place in line and starts on the new settings. \
                Setting automationsDisabled never restarts anything. Find the task ID first with \
                kangentic_find_task. Pass `project` to update a task in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field(
                        "title",
                        string()
                            .max(200)
                            .optional()
                            .describe("New task title (max 200 characters)."),
                    )
                    .field(
                        "description",
                        string().optional().describe(format!(
                            "New task description (markdown). Replaces the entire description. At \
                            most {TASK_DESCRIPTION_MAX_LENGTH} characters, unless the task is \
                            already longer and this does not grow it. For an incremental change to \
                            a long description, prefer descriptionEdits or appendDescription \
                            instead - they cost far fewer tokens and cannot silently drop \
                            untouched sections. Mutually exclusive with descriptionEdits and \
                            appendDescription."
                        )),
                    )
                    .field(
                        "descriptionEdits",
                        array(
                            object()
                                .field(
                                    "find",
                                    string().min(1).max(limit(TASK_DESCRIPTION_MAX_LENGTH)).describe(
                                        "Exact text to find in the current description. Must appear \
                                        exactly once.",
                                    ),
                                )
                                .field(
                                    "replace",
                                    string()
                                        .max(limit(TASK_DESCRIPTION_MAX_LENGTH))
                                        .describe("Text to replace it with."),
                                ),
                        )
                        .min(1)
                        .max(100)
                        .describe(
                            "Ordered exact-string replacements applied to the current description, \
                            like the file Edit tool. Each edit's `find` must be present and unique in \
                            the text as it stands after the prior edits in the list; a missing or \
                            non-unique `find` fails the entire call and writes nothing. Mutually \
                            exclusive with `description`; may be combined with `appendDescription` \
                            (edits apply first, then the append).",
                        )
                        .optional(),
                    )
                    .field(
                        "appendDescription",
                        string()
                            .max(limit(TASK_DESCRIPTION_MAX_LENGTH))
                            .optional()
                            .describe(
                                "Text appended to the end of the current description, exactly as given (no \
                                separator is inserted). Mutually exclusive with `description`; may be \
                                combined with `descriptionEdits` (edits apply first, then this append).",
                            ),
                    )
                    .field(
                        "prUrl",
                        string()
                            .url()
                            .optional()
                            .describe("Pull request URL (e.g. https://github.com/owner/repo/pull/123)."),
                    )
                    .field(
                        "prNumber",
                        number()
                            .int()
                            .positive()
                            .optional()
                            .describe("Pull request number."),
                    )
                    .field(
                        "agent",
                        string().optional().describe(
                            "Agent name to assign (e.g. \"claude\", \"codex\"). Rejected if it is not \
                            a registered agent, with the valid names listed. Pass empty string to \
                            clear.",
                        ),
                    )
                    .field(
                        "priority",
                        priority()
                            .optional()
                            .describe(format!("Task priority. {PRIORITY_GUIDE}")),
                    )
                    .field(
                        "labels",
                        array(label_entry()).optional().describe(format!(
                            "Replace the task's label list. Pass [] to clear all labels. \
                            {label_guide} If this same call also sets a long description (roughly \
                            1KB or more), set labels in a separate labels-only update instead, or \
                            they may be dropped before reaching the server. With a long \
                            description, omitted labels draw a \"Labels not received\" note. To \
                            avoid it, resend the current labels to keep them, or pass [] to clear \
                            them."
                        )),
                    )
                    .field(
                        "baseBranch",
                        string().optional().describe(
                            "What the task's worktree branches from: a branch (e.g. \"main\"), a tag \
                            or a commit SHA.",
                        ),
                    )
                    .field(
                        "useWorktree",
                        boolean().optional().describe(
                            "Whether the task uses an isolated git worktree. Set false and nothing is \
                            checked out: no worktree is created, the user's working tree is untouched, \
                            and the agent runs in the project directory on whatever branch the repo \
                            currently has out. True is ignored while the project has worktrees turned \
                            off in its Git settings.",
                        ),
                    )
                    .field(
                        "model",
                        string().max(200).optional().describe(
                            "Model override for this task (e.g. \"opus\", \"claude-opus-4-8\", or the \
                            friendly \"Opus 4.8\"). A friendly versioned name is converted to the CLI \
                            id, then checked against the models the resolved agent offers; an unknown \
                            one is rejected here with the valid list. When that agent enumerates no \
                            models, the value is accepted as given. Pass empty string to clear.",
                        ),
                    )
                    .field(
                        "effort",
                        string().max(50).optional().describe(
                            "Effort/reasoning level override for this task (e.g. \"xhigh\"). Valid \
                            values are agent-specific and checked here against the resolved agent; an \
                            agent with no effort levels accepts any value. Pass empty string to clear.",
                        ),
                    )
                    .field(
                        "permissionMode",
                        union([permission_mode(), literal("")])
                            .optional()
                            .describe("Permission mode override for this task. Pass empty string to clear."),
                    )
                    .field(
                        "profile",
                        string().optional().describe(
                            "Board Profile this task rides (name or id) - an alternate set of \
                            per-column agent/model/effort settings, applied as the task moves. Pass \
                            empty string to clear it back to \"Default\". Mutually exclusive with the \
                            model/effort/agent/permissionMode pins: setting a profile clears them and \
                            setting any of them clears the profile. Use kangentic_list_board_profiles \
                            to see the board's profiles.",
                        ),
                    )
                    .field(
                        "runMode",
                        run_mode().optional().describe(
                            "How this task gets its agent settings. \"column_settings\" follows each \
                            column the task moves through, and clears the model/effort/permissionMode \
                            pins. \"agent_override\" pins them for the task's whole life and clears \
                            the profile; fields left unset resolve dynamically until the task first \
                            spawns, which then locks all four. Setting any pin implies \
                            \"agent_override\", so you only need this to switch modes without pinning \
                            anything - and setting a pin alongside \"column_settings\" is rejected as \
                            a contradiction (pass the pin as an empty string to clear it instead). \
                            Omit to leave the task's current mode alone.",
                        ),
                    )
                    .field(
                        "attachments",
                        array(attachment()).optional().describe(
                            "File attachments to ADD to the task. This is additive - existing \
                            attachments are kept, not replaced. Each entry needs `filePath` (absolute) \
                            and may override the display `filename`. Use \
                            kangentic_remove_task_attachment to remove one.",
                        ),
                    )
                    .field(
                        "addArtifacts",
                        artifact_entries().optional().describe(format!(
                            "Links to ADD to the task's artifacts. Additive: the rest stay. A link \
                            the task already has is not added twice and keeps its name: a \"name\" \
                            sent with it only fills an empty one, and the result says what the \
                            link is already called. Use renameArtifacts to rename. {ARTIFACT_GUIDE}"
                        )),
                    )
                    .field(
                        "removeArtifacts",
                        array(string())
                            .max(limit(MAX_TASK_ARTIFACTS))
                            .optional()
                            .describe(
                                "Links to take off the task's artifacts, each as \
                                kangentic_get_current_task or kangentic_find_task prints it. Refused when \
                                a link is not on the task. A removed link is not detected back onto the \
                                task.",
                            ),
                    )
                    .field(
                        "renameArtifacts",
                        array(
                            object()
                                .field(
                                    "url",
                                    string().describe(
                                        "The link, as kangentic_get_current_task or \
                                        kangentic_find_task prints it.",
                                    ),
                                )
                                .field(
                                    "name",
                                    string().max(200).nullable().describe(
                                        "The new name, e.g. \"Checkout flow\". null or \"\" clears it, \
                                        and the task shows the name in the link, or the link cut short.",
                                    ),
                                ),
                        )
                        .max(limit(MAX_TASK_ARTIFACTS))
                        .optional()
                        .describe(
                            "New names for links already on the task. Refused when a link is not on \
                            the task. A name set here is kept when the page is published again.",
                        ),
                    )
                    .field(
                        "automationsDisabled",
                        boolean().optional().describe(AUTOMATIONS_DISABLED_DESCRIPTION),
                    )
                    .field(
                        "planApproval",
                        plan_approval()
                            .nullable()
                            .optional()
                            .describe(TASK_PLAN_APPROVAL_DESCRIPTION),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        move |call| {
            let (task_tools, resolver) = (task_tools.clone(), Arc::clone(&own_resolver));
            async move {
                if let Some(refusal) = update_refusal(&call.arguments) {
                    return Ok(ToolResult::error(refusal));
                }
                let selector = call.arguments.text("project").map(str::to_owned);
                with_project(&resolver, selector.as_deref(), |project| {
                    task_tools.update(&resolver, call, project)
                })
                .await
            }
        },
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_link_pr")
            .description(
                "Authoritatively resolve and link the pull request for a task through the repository's PR \
                host (GitHub via gh, Azure DevOps via az, GitLab and Bitbucket through the sign-in saved \
                in Backlog > Import Tasks), searching by the task's PR number, worktree branch, commit, \
                stored branch, and pushed branch in that order. Unlike the terminal-scraping auto-linker, \
                this finds PRs opened by a human, the web UI, `git push`, scripts, or the host API, and \
                works even when the task has no live session. Re-running refreshes the linked PR's state \
                (open/draft/merged/closed) and merge readiness \
                (ready/failing/blocked/conflicting/queued/running/unknown; failing is a failed check or \
                build, which an agent can fix). Use after opening a PR, or to backfill a task whose PR was \
                never linked. A task with no worktree has nothing to search by until its push is recorded: \
                pass `branch` (the remote branch the work was pushed to) and it is recorded first. Pass \
                `prUrl` to make that pull request, in this repository or another, the task's own; a pull \
                request in another repository is then read by its URL and kept. Any other pull request the \
                task relates to is a link: kangentic_link_issue. Find the task ID first with \
                kangentic_find_task. Pass `project` to target a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field(
                        "branch",
                        string().optional().describe(
                            "The remote branch the work was pushed to (the PR source branch). Recorded \
                            on the task before resolving; needed when the task has no worktree and \
                            nothing else recorded.",
                        ),
                    )
                    .field(
                        "prUrl",
                        string().optional().describe(
                            "The pull request to make the task's own (e.g. \
                            https://github.com/owner/repo/pull/123), in this repository or another. \
                            Recorded on the task before resolving.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("link_pr", "Failed to resolve PR").pass(["taskId", "branch", "prUrl"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_link_issue")
            .description(
                "Link a tracker issue to a task, so the task card and task detail show it and \
                /pull-request can write \"Fixes #n\". `issue` is an issue URL (GitHub, GitLab, Azure \
                DevOps, Jira, Linear or Trello) or \"#123\", which resolves against the project's GitHub \
                or Azure DevOps remote. It also takes a pull request (or merge request) URL that is not \
                this task's own, from GitHub, GitLab, Azure DevOps or Bitbucket Cloud (bitbucket.org), \
                such as one the task sent to another repository or one it depends on: the card shows it \
                like an issue, with the host's logo and its title, and /pull-request never writes \
                \"Fixes\" for it. The task's own pull request goes through kangentic_link_pr, and passing \
                it here is refused. A task can have several. The issue's title is read with your own gh or \
                az sign-in (or the site's saved sign-in for Jira, Linear, GitLab and Bitbucket); when it \
                cannot be read the link is still saved and the title fills in later. An issue the tracker \
                says does not exist is refused. Pass `remove: true` with the issue's URL or its id as \
                shown (\"#123\", \"ENG-12\") to take a link off. Nothing is written to the tracker. \
                kangentic_get_current_task and kangentic_find_task list a task's issues. Pass `project` to \
                target a different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field(
                        "issue",
                        string().describe(
                            "An issue URL, a pull request URL that is not this task's own, or \"#123\" \
                            for an issue in this project's GitHub or Azure DevOps repository. With \
                            remove, the linked issue's URL or its shown id.",
                        ),
                    )
                    .field(
                        "remove",
                        boolean()
                            .optional()
                            .describe("Take this issue off the task instead of linking it."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("link_issue", "Failed to link issue")
            .pass(["taskId", "issue"])
            .or("remove", false),
    );
    let move_message_max_length = limit(app.move_message_max_length);
    tools.forward(
        resolver,
        Definition::new("kangentic_move_task")
            .description(
                "Move a task to a different column, optionally placing it at a chosen slot in that column, \
                and optionally handing the agent there a message. Triggers the same lifecycle as a UI \
                drag: spawning/suspending agents, creating/cleaning up worktrees, and running the columns' \
                automations. Moving to the Done column auto-archives the task. Moving to To Do kills the \
                session, removes the worktree, and drops the PR link of a task that did its own work. \
                Moving another task to To Do when it holds running work (a live agent, commits not on its \
                base branch, uncommitted files, or a worktree that cannot be read) resets it, so ask the \
                user first. The first call changes nothing and says what to ask, and Kangentic reads their \
                answer from the conversation. It is refused when you may not ask. Moving it to Done is \
                refused for a live agent, uncommitted files or an unreadable worktree, and only the user \
                can do it. No parameter overrides either. Your own task is never refused. `column: \
                \"next\"` moves to the column after the task's current one. From the task's own agent, \
                \"next\" is refused once the task has left the column the agent's current turn began in (a \
                plan approval moved it on, say), and the refusal names where it is now. `message` reaches \
                the agent in the destination column once it is ready, after that column's own automations: \
                use it to hand off context with the move (\"back from review, fix these findings: ...\"), \
                since a separate send cannot reach a session the move is suspending or starting. Naming \
                the task's CURRENT column together with `position` repositions it in place, which changes \
                nothing but its order - no session, worktree, or lifecycle effects, except that in a \
                column with an agent limit the order decides which waiting task starts next. To \
                re-sequence several tasks at once, use kangentic_reorder_tasks. If the user's prompt names \
                a different Kangentic project, pass that name as `project` to route the move to that \
                project instead of the active default. The name counts however it is phrased: \"move task \
                #7 in X to Done\", \"on the X board\", and \"in X\" all target project X.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field(
                        "column",
                        string().optional().describe(
                            "Target column name (case-insensitive, e.g. \"Review\", \"In Progress\", \
                            \"Done\"), or \"next\" for the column after the task's current one \
                            (refused to the task's own agent once the task has left the column its \
                            current turn began in). Required unless `board` names another board, where \
                            omitting it means the column there with the same name.",
                        ),
                    )
                    .field(
                        "message",
                        string().max(move_message_max_length).optional().describe(
                            "Optional message for the agent in the destination column, delivered once \
                            it is ready (after that column's own On task enter automations). Kept \
                            whole, line breaks included. Where no agent runs in the destination, it is \
                            held for the task's next agent; a move into Done holds nothing.",
                        ),
                    )
                    .field(
                        "position",
                        priority().optional().describe(
                            "Zero-based ordinal slot among the column's tasks (not a raw stored \
                            position); the tasks at and below it shift down. Clamped to the column, so \
                            a value past the end lands last. Repositioning within the task's current \
                            column counts slots among the OTHER tasks there, so 0 is the top. In a \
                            column with an agent limit the order is its line: a waiting task is never \
                            placed above the running ones or below the paused ones, and the reply says \
                            where it landed. Omit to append to the end of the column, which is the \
                            default. Has no useful effect when moving into Done, which archives the \
                            task.",
                        ),
                    )
                    .field(
                        "board",
                        string().optional().describe(
                            "Move the task to this board of its project (name or id). Its id, number, \
                            worktree and conversation stay. Omit to stay on its board.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("move_task", "Failed to move task")
            .pass(["taskId", "column", "board"])
            .or_null(["position", "message"])
            .by(&as_agent),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_reorder_tasks")
            .description(
                "Set the order of tasks within one column, top to bottom, in a single call. Use this to \
                sequence a column by priority or execution order (\"order To Do so the auth work comes \
                first\"). The listed tasks take the top slots in the order given; any task in the column \
                you do not list keeps its relative order below them, so you can pass every task to set the \
                full order or just a few to pin them to the top. Read the current order first with \
                kangentic_list_tasks or kangentic_get_column_detail. This never moves a task between \
                columns and never suspends or otherwise touches a session or worktree - use \
                kangentic_move_task to change a task's column. In a column with an agent limit the order \
                decides which waiting task starts next, running tasks stay on top, and the reply lists the \
                order the board shows. Pass `project` to reorder a column in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string().describe("Column name whose tasks are being reordered (case-insensitive)."),
                    )
                    .field(
                        "taskIds",
                        array(string()).min(1).describe(
                            "Task IDs (numeric display IDs like \"42\" or full UUIDs), in the order \
                            they should appear from the top of the column. Every ID must already be in \
                            that column.",
                        ),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("reorder_tasks", "Failed to reorder tasks")
            .pass(["column", "taskIds", "board"]),
    );
    let own_resolver = Arc::clone(resolver);
    let caller = (app.task_id.clone(), app.session_id.clone());
    tools.add(
        Definition::new("kangentic_move_task_to_project")
            .description(
                "Move a task to a different project. To move it between boards or columns of one project, use \
                kangentic_move_task. It becomes a new task there, with a new ID and number, and the old one \
                is deleted. Title, description, labels, priority, creation time, attachments and links go \
                with it. An agent, its conversation and a worktree do not, so for a task that was started \
                the user has to say yes first: the first call changes nothing and returns the question to \
                ask them, and the same call after their yes moves it. Refused for a Done task, a workflow \
                task, and the task you are working on. Lands in the target board's To Do column by default, \
                or pass `column` to land in a different target column. Pass `board` when the target \
                project has several. `targetProject` is required - use kangentic_list_projects to find \
                valid names. `project` optionally selects the source project (defaults to the active one) \
                the same way it does on other tools.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID) in the source project.",
                        ),
                    )
                    .field(
                        "targetProject",
                        string()
                            .min(1)
                            .message(
                                "targetProject is required and must name a different project than the \
                                source.",
                            )
                            .describe(
                                "Destination project name (case-insensitive) or UUID. Must be a different \
                                project than the source.",
                            ),
                    )
                    .field(
                        "column",
                        string().optional().describe(
                            "Target column on the destination board (case-insensitive). Defaults to \
                            the destination board's To Do column.",
                        ),
                    )
                    .field(
                        "board",
                        string().optional().describe(
                            "Destination board (name or id), when the target project has several.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        move |call| {
            let resolver = Arc::clone(&own_resolver);
            let caller = caller.clone();
            async move { move_to_project(&resolver, caller, call).await }
        },
    );
}

fn add_columns(tools: &mut Toolbox, resolver: &Arc<RequestResolver>) {
    tools.forward(
        resolver,
        Definition::new("kangentic_update_column")
            .description(
                "Update a swimlane (column) configuration. Supports renaming, setting a free-form \
                description, recoloring, toggling auto-spawn, setting the message the column sends its \
                agent and when it is delivered, overriding the agent for the column, changing permission \
                mode, enabling handoff context, choosing whether the column runs on an isolated session, \
                and setting a plan-exit target column. Use kangentic_get_column_detail to inspect current \
                values first. Pass `project` to update a column in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string().describe(
                            "Column name to update (case-insensitive, e.g. \"Review\"). The role \
                            columns (To Do, Done) can be renamed and restyled here like any other; \
                            their role itself is structural and not settable.",
                        ),
                    )
                    .field("name", string().max(100).optional().describe("New column name."))
                    .field(
                        "description",
                        string().max(1000).nullable().optional().describe(
                            "What the column does and which work needs it, in a sentence or two. Shown \
                            as a header tooltip and shared with the team via kangentic.json. A \
                            workflow's planning agent reads it as the column's purpose when it chooses \
                            each task's route, and kangentic_list_columns prints it. Null to clear.",
                        ),
                    )
                    .field(
                        "color",
                        string().optional().describe("Hex color (e.g. \"#71717a\")."),
                    )
                    .field(
                        "icon",
                        string()
                            .nullable()
                            .optional()
                            .describe("Lucide icon name, or null to clear."),
                    )
                    .field(
                        "autoSpawn",
                        boolean()
                            .optional()
                            .describe("Whether moving a task into this column auto-spawns an agent."),
                    )
                    .field(
                        "autoCommand",
                        string().max(4000).nullable().optional().describe(
                            "The message this column sends its agent on entry (e.g. \"/review \
                            --strict\"). Supports template variables such as {{title}}, {{taskNumber}} \
                            and {{baseBranch}}. Writes the column's first send_message automation in \
                            its On enter group, creating one if it has none; null deletes it. For \
                            anything beyond that one message (scripts, webhooks, notifications, \
                            ordering, exit automations) use kangentic_set_automations.",
                        ),
                    )
                    .field(
                        "autoCommandMode",
                        auto_command_mode().optional().describe(
                            "When the message is sent: \"immediate\" types it as soon as the agent is \
                            ready, \"deferred\" waits for the agent to finish its current turn. \
                            Defaults to the row's existing mode, then \"immediate\".",
                        ),
                    )
                    .field(
                        "agentOverride",
                        string().nullable().optional().describe(
                            "Force a specific agent for this column (e.g. \"codex\"). Null to use \
                            project default.",
                        ),
                    )
                    .field(
                        "modelOverride",
                        string().max(200).nullable().optional().describe(
                            "Adapter-specific model identifier passed at spawn time (e.g. Claude \
                            \"opus\", \"sonnet\", \"claude-opus-4-7\"). Null to inherit the agent \
                            default.",
                        ),
                    )
                    .field(
                        "effortOverride",
                        string().max(50).nullable().optional().describe(
                            "Adapter-specific effort/reasoning level passed at spawn time (e.g. Claude \
                            \"low\", \"medium\", \"high\", \"xhigh\", \"max\"). Valid values are \
                            agent-specific. Null to inherit the agent default.",
                        ),
                    )
                    .field(
                        "permissionMode",
                        permission_mode().nullable().optional().describe(
                            "Permission mode for agents spawned in this column. Null to use project \
                            default.",
                        ),
                    )
                    .field(
                        "handoffContext",
                        boolean().optional().describe(
                            "Enable multi-agent handoff context preservation when entering this column.",
                        ),
                    )
                    .field(
                        "maxAgents",
                        number().int().min(1).nullable().optional().describe(
                            "How many agents run in this column at once. Other tasks wait below the \
                            running ones and start from the top down. 1 runs one at a time. Null for \
                            no limit.",
                        ),
                    )
                    .field(
                        "firstMessageEnabled",
                        boolean().optional().describe(FIRST_MESSAGE_ENABLED_DESCRIPTION),
                    )
                    .field(
                        "firstMessage",
                        string()
                            .max(4000)
                            .nullable()
                            .optional()
                            .describe(FIRST_MESSAGE_DESCRIPTION),
                    )
                    .field(
                        "firstMessageFilter",
                        first_message_filter()
                            .nullable()
                            .optional()
                            .describe(FIRST_MESSAGE_FILTER_DESCRIPTION),
                    )
                    .field(
                        "firstMessageCondition",
                        string()
                            .max(limit(AGENT_CONDITION_MAX_LENGTH))
                            .nullable()
                            .optional()
                            .describe(FIRST_MESSAGE_CONDITION_DESCRIPTION),
                    )
                    .field(
                        "sessionTarget",
                        session_target().optional().describe(SESSION_TARGET_DESCRIPTION),
                    )
                    .field(
                        "sessionSpawnStrategy",
                        session_spawn_strategy()
                            .optional()
                            .describe(SESSION_SPAWN_STRATEGY_DESCRIPTION),
                    )
                    .field(
                        "planExitTargetColumn",
                        string().nullable().optional().describe(
                            "Column to auto-move the task to when an agent in plan mode exits \
                            planning. Null to disable.",
                        ),
                    )
                    .field(
                        "planApproval",
                        plan_approval().optional().describe(PLAN_APPROVAL_DESCRIPTION),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("update_column", "Failed to update column")
            .pass(["column", "board", "name"])
            .pass(COLUMN_SETTINGS),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_create_column")
            .description(
                "Add a new swimlane (column) to the Kangentic board. By default it lands just before Done, \
                which is where a new workflow stage almost always belongs. Column names must be unique \
                (case-insensitive). Roles are structural and cannot be set: To Do and Done already exist \
                on every board. A column that reviews, tests, or otherwise checks the work of an earlier \
                column wants sessionTarget: \"isolated\", or its agent is the same one that did that work. \
                Pass `project` to add a column to a different project.",
            )
            .arguments(
                object()
                    .field(
                        "name",
                        string()
                            .max(100)
                            .describe("Column name, unique on this board (case-insensitive)."),
                    )
                    .field(
                        "description",
                        string().max(1000).optional().describe(
                            "What the column does and which work needs it, in a sentence or two. Shown \
                            as a header tooltip and shared with the team via kangentic.json. A \
                            workflow's planning agent reads it as the column's purpose when it chooses \
                            each task's route, and kangentic_list_columns prints it.",
                        ),
                    )
                    .field(
                        "color",
                        string()
                            .optional()
                            .describe("Hex color (e.g. \"#71717a\"). Defaults to blue."),
                    )
                    .field("icon", string().optional().describe("Lucide icon name."))
                    .field(
                        "autoSpawn",
                        boolean().optional().describe(
                            "Whether moving a task into this column auto-spawns an agent. Defaults to \
                            true.",
                        ),
                    )
                    .field(
                        "autoCommand",
                        string().max(4000).optional().describe(
                            "The message this column sends its agent on entry (e.g. \"/review \
                            --strict\"). Supports template variables such as {{title}}, {{taskNumber}} \
                            and {{baseBranch}}. Creates the column's first send_message automation in \
                            its On enter group. For anything more (scripts, webhooks, notifications, \
                            exit automations) use kangentic_set_automations afterwards.",
                        ),
                    )
                    .field(
                        "autoCommandMode",
                        auto_command_mode().optional().describe(
                            "When the message is sent: \"immediate\" types it as soon as the agent is \
                            ready, \"deferred\" waits for the agent to finish its current turn. \
                            Defaults to \"immediate\".",
                        ),
                    )
                    .field(
                        "agentOverride",
                        string().optional().describe(
                            "Force a specific agent for this column (e.g. \"codex\"). Omit to use the \
                            project default.",
                        ),
                    )
                    .field(
                        "modelOverride",
                        string().max(200).optional().describe(
                            "Adapter-specific model identifier passed at spawn time (e.g. Claude \
                            \"opus\", \"sonnet\"). Omit to inherit the agent default.",
                        ),
                    )
                    .field(
                        "effortOverride",
                        string().max(50).optional().describe(
                            "Adapter-specific effort/reasoning level passed at spawn time (e.g. Claude \
                            \"low\", \"high\", \"xhigh\"). Omit to inherit the agent default.",
                        ),
                    )
                    .field(
                        "permissionMode",
                        permission_mode().optional().describe(
                            "Permission mode for agents spawned in this column. Omit to use the \
                            project default.",
                        ),
                    )
                    .field(
                        "handoffContext",
                        boolean().optional().describe(
                            "Enable multi-agent handoff context preservation when entering this column.",
                        ),
                    )
                    .field(
                        "maxAgents",
                        number().int().min(1).nullable().optional().describe(
                            "How many agents run in this column at once. Other tasks wait below the \
                            running ones and start from the top down. 1 runs one at a time. Null for \
                            no limit.",
                        ),
                    )
                    .field(
                        "firstMessageEnabled",
                        boolean().optional().describe(FIRST_MESSAGE_ENABLED_DESCRIPTION),
                    )
                    .field(
                        "firstMessage",
                        string()
                            .max(4000)
                            .nullable()
                            .optional()
                            .describe(FIRST_MESSAGE_DESCRIPTION),
                    )
                    .field(
                        "firstMessageFilter",
                        first_message_filter()
                            .nullable()
                            .optional()
                            .describe(FIRST_MESSAGE_FILTER_DESCRIPTION),
                    )
                    .field(
                        "firstMessageCondition",
                        string()
                            .max(limit(AGENT_CONDITION_MAX_LENGTH))
                            .nullable()
                            .optional()
                            .describe(FIRST_MESSAGE_CONDITION_DESCRIPTION),
                    )
                    .field(
                        "sessionTarget",
                        session_target().optional().describe(SESSION_TARGET_DESCRIPTION),
                    )
                    .field(
                        "sessionSpawnStrategy",
                        session_spawn_strategy()
                            .optional()
                            .describe(SESSION_SPAWN_STRATEGY_DESCRIPTION),
                    )
                    .field(
                        "planExitTargetColumn",
                        string().optional().describe(
                            "Column to auto-move the task to when an agent in plan mode exits planning.",
                        ),
                    )
                    .field(
                        "planApproval",
                        plan_approval().optional().describe(PLAN_APPROVAL_DESCRIPTION),
                    )
                    .field(
                        "position",
                        priority().optional().describe(
                            "Zero-based ordinal slot among the board's columns (not a raw stored \
                            position); later columns shift right. Clamped between the role columns: a \
                            value below the lowest legal slot lands immediately after To Do, and a \
                            value at or past Done lands immediately before Done, never after it. Omit \
                            for the default placement just before Done.",
                        ),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("create_column", "Failed to create column")
            .pass(["name"])
            .pass(COLUMN_SETTINGS)
            .pass(["position", "board"])
            .always_annotated(),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_delete_column")
            .description(
                "Delete a swimlane (column) from the Kangentic board. Refused in two cases, deliberately: \
                a column that still holds tasks (move them with kangentic_move_task first - this tool \
                never touches a task), and a role column (To Do / Done), which the board depends on. \
                Everything pointing at the deleted column is cleaned up in the same operation: lane \
                transitions, other columns' plan-exit targets, and Board Profile entries. The response \
                reports what was cleaned. Pass `project` to delete a column from a different project.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string().describe("Column name to delete (case-insensitive, e.g. \"Brand Review\")."),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("delete_column", "Failed to delete column")
            .pass(["column", "board"])
            .always_annotated(),
    );
}

/// The settings of a column, in the order its commands get them.
const COLUMN_SETTINGS: [&str; 20] = [
    "description",
    "color",
    "icon",
    "autoSpawn",
    "autoCommand",
    "autoCommandMode",
    "agentOverride",
    "modelOverride",
    "effortOverride",
    "permissionMode",
    "handoffContext",
    "maxAgents",
    "firstMessageEnabled",
    "firstMessage",
    "firstMessageFilter",
    "firstMessageCondition",
    "sessionTarget",
    "sessionSpawnStrategy",
    "planExitTargetColumn",
    "planApproval",
];

fn add_removals(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, app: &TaskTools) {
    tools.forward(
        resolver,
        Definition::new("kangentic_delete_task")
            .description(
                "Permanently delete a task from the Kangentic board. This removes the task, its \
                attachments, and session records. The associated worktree and branch may also be cleaned \
                up. Deleting another task is refused when it holds running work (a live agent, commits not \
                on its base branch, uncommitted files, or a worktree that cannot be read). The error names \
                what would be lost. Ask the user. Only they can delete it, from the board, and no \
                parameter overrides this. Your own task is never refused. Find the task ID first with \
                kangentic_find_task or kangentic_search_tasks. Pass `project` to delete a task in a \
                different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe("Task ID (numeric display ID like \"42\" or full UUID)."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("delete_task", "Failed to delete task")
            .pass(["taskId"])
            .by(&app.as_agent()),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_remove_task_attachment")
            .description(
                "Remove one attachment by its attachment ID, from a board task or a backlog item - the ID \
                alone determines which. Find attachment IDs with kangentic_query_db (e.g. `SELECT id, \
                filename, task_id FROM task_attachments` for board tasks, or `SELECT id, filename, \
                backlog_task_id FROM backlog_attachments` for backlog items). Pass `project` to remove an \
                attachment in a different project.",
            )
            .arguments(
                object()
                    .field(
                        "attachmentId",
                        string().describe(
                            "Attachment UUID (board task_attachments.id or backlog \
                            backlog_attachments.id).",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("remove_attachment", "Failed to remove attachment").pass(["attachmentId"]),
    );
}
