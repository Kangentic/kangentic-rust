//! Finds tasks and backlog items: `search-commands.ts`.

use std::sync::LazyLock;

use kangentic_agent_launch::text::slice_keeping_pairs;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_db_repositories::{BacklogRepository, TaskRepository};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_shared_content::board::ticket_query::{matches_ticket_prefix, parse_ticket_query};
use kangentic_shared_domain::issue_links::is_pull_request_link;
use kangentic_shared_domain::js::{length, trim, trim_end};
use kangentic_shared_types::{
    AppConfigBacklogPriority, BacklogTask, Number, Swimlane, SwimlaneRole, Task, ValueLocation,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::artifacts::artifact_params::format_artifact_lines;
use crate::board_resolver::{BoardsRead, boards_to_read, every_board};
use crate::columns::column_resolver::{is_done, list_active_swimlanes, role_of};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::{count, filled, is_truthy, to_text};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::label_and_priority::{priority_name, priority_scale_of};
use crate::tasks::task_edit_note::{agent_can_run, column_with_agent_state};
use crate::tasks::task_knowledge_lines::{KnownOfTasks, task_knowledge_for};

pub(crate) const TASK_DESCRIPTION_CHARS_ALONE: usize = 4_000;
pub(crate) const TASK_DESCRIPTION_CHARS_AMONG_MANY: usize = 400;

const UNKNOWN_COLUMN: &str = "Unknown";
const DONE_COLUMN: &str = "Done";

/// Behind a path of the host in an answer.
pub(crate) const fn host_note(paths: &AgentPaths) -> &'static str {
    match paths.location() {
        ValueLocation::Host => " (on the host)",
        ValueLocation::Local => "",
    }
}

/// A task's worktree as its agent sees it, and as this computer does when the two differ.
pub(crate) fn add_worktree_fields(entry: &mut Map<String, Value>, task: &Task, paths: &AgentPaths) {
    let own = task.worktree_path.as_deref();
    entry.insert(
        "worktreePath".to_owned(),
        json!(own.map(|path| paths.to_agent(path))),
    );
    entry.insert("location".to_owned(), json!(paths.location()));
    if paths.location() == ValueLocation::Host {
        entry.insert("localWorktreePath".to_owned(), json!(own));
    }
}

/// `- "Title" [Column] | branch: x | #12, id: ...`
fn task_line(
    task: &Task,
    column: &str,
    paths: &AgentPaths,
    state: Option<TaskAgentState>,
) -> String {
    let mut parts = vec![format!(
        "\"{}\" [{}]",
        task.title,
        column_with_agent_state(column, state)
    )];
    if let Some(branch) = filled(task.branch_name.as_ref()) {
        parts.push(format!("branch: {branch}"));
    }
    if let Some(base) = filled(task.base_branch.as_ref()) {
        parts.push(format!("base: {base}"));
    }
    if let Some(path) = filled(task.worktree_path.as_ref()) {
        parts.push(format!(
            "worktree: {}{}",
            paths.to_agent(path),
            host_note(paths)
        ));
    }
    if let Some(url) = filled(task.pr_url.as_ref()) {
        parts.push(format!("PR: {url}"));
    } else if let Some(number) = task.pr_number.filter(|number| *number != Number::ZERO) {
        parts.push(format!("PR #{number}"));
    }
    if task.automations_disabled {
        parts.push("automations paused".to_owned());
    }
    parts.push(format!("#{}, id: {}", task.display_id, task.id));
    format!("- {}", parts.join(" | "))
}

/// `descriptionCharsFor`
pub(crate) const fn description_chars_for(match_count: usize) -> usize {
    if match_count == 1 {
        TASK_DESCRIPTION_CHARS_ALONE
    } else {
        TASK_DESCRIPTION_CHARS_AMONG_MANY
    }
}

/// `taskDescriptionLines`
pub(crate) fn task_description_lines(description: &str, max_chars: usize) -> Vec<String> {
    let description = trim(description);
    if description.is_empty() {
        return Vec::new();
    }
    let all = length(description);
    let shown = if all > max_chars {
        trim_end(slice_keeping_pairs(description, max_chars.cast_signed()))
    } else {
        description
    };
    let mut lines = vec!["  Description:".to_owned()];
    lines.extend(
        shown
            .split('\n')
            .map(|line| trim_end(&format!("    {line}")).to_owned()),
    );
    let hidden = all - length(shown);
    if hidden > 0 {
        lines.push(format!("    ... ({hidden} more characters not shown)"));
    }
    lines
}

/// `taskArtifactLines`
pub(crate) fn task_artifact_lines(task: &Task) -> Vec<String> {
    under_heading("  Artifacts:", format_artifact_lines(&task.artifacts))
}

/// `taskIssueLines`
pub(crate) fn task_issue_lines(context: &CommandContext, task: &Task) -> Vec<String> {
    if task.issue_links.is_empty() {
        return Vec::new();
    }
    let servers = context.app.settings.issue_link_servers();
    let lines = task.issue_links.iter().map(|link| {
        let title =
            filled(link.title.as_ref()).map_or_else(String::new, |title| format!(" ({title})"));
        let kind = if is_pull_request_link(&link.url, &servers, parse_artifact_url) {
            " [pull request]"
        } else {
            ""
        };
        format!("{} {}{title}{kind}", link.display_id, link.url)
    });
    under_heading("  Issues:", lines.collect())
}

fn under_heading(heading: &str, lines: Vec<String>) -> Vec<String> {
    if lines.is_empty() {
        return lines;
    }
    let indented = lines.into_iter().map(|line| format!("    {line}"));
    std::iter::once(heading.to_owned())
        .chain(indented)
        .collect()
}

/// Where `search_tasks` looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchScope {
    Board,
    Backlog,
    Both,
}

/// A task that `search_tasks` found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardHit {
    pub id: String,
    pub display_id: Number,
    pub title: String,
    pub description: String,
    pub column: String,
    /// The column's board, when the search covers several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    pub status: TaskStatus,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Active,
    Completed,
}

/// A backlog item that `search_tasks` or `find_task` found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogHit {
    pub id: String,
    pub title: String,
    pub description: String,
    pub priority: Number,
    pub priority_label: String,
    pub labels: Vec<String>,
}

fn backlog_hit(item: BacklogTask, scale: &[AppConfigBacklogPriority]) -> BacklogHit {
    BacklogHit {
        id: item.id,
        title: item.title,
        description: item.description,
        priority: item.priority,
        priority_label: priority_name(item.priority, scale),
        labels: item.labels,
    }
}

fn holds(text: &str, query: &str) -> bool {
    text.to_lowercase().contains(query)
}

/// `search_tasks`
pub(crate) fn search_tasks(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let query = match params.value("query") {
        Some(query) => to_text(Some(query)).to_lowercase(),
        None => String::new(),
    };
    // The original looks at the board for these three words only, so any other status finds no task and does not
    // say so.
    let status = match params.given("status").filter(|status| is_truthy(status)) {
        Some(status) => status.as_str().unwrap_or_default(),
        None => "all",
    };
    let scope = match params.text("scope") {
        Some("board") => SearchScope::Board,
        Some("backlog") => SearchScope::Backlog,
        _ => SearchScope::Both,
    };
    if trim(&query).is_empty() {
        return decline("Search query is required");
    }
    let ticket = parse_ticket_query(&query);
    // The backlog is the project's, whatever board is named.
    let read = (scope != SearchScope::Backlog)
        .then(|| boards_to_read(params, context))
        .transpose()?;
    let database = context.database()?;
    let mut tasks = Vec::new();
    let (mut total_active, mut total_completed) = (0, 0);
    if let Some(read) = read {
        let repository = context.tasks(&database);
        let is_hit = |task: &Task| match ticket {
            Some(digits) => matches_ticket_prefix(task.display_id, digits),
            None => holds(&task.title, &query) || holds(&task.description, &query),
        };
        let hit = |task: Task, column: &str, status| BoardHit {
            board: read.board_name(&task.swimlane_id).map(str::to_owned),
            id: task.id,
            display_id: task.display_id,
            title: task.title,
            description: task.description,
            column: column.to_owned(),
            status,
            labels: task.labels,
        };
        if matches!(status, "active" | "all") {
            let columns = list_active_swimlanes(&context.swimlanes(&database))?;
            for column in columns.iter().filter(|column| read.covers(&column.id)) {
                let found = repository
                    .list(Some(&column.id))?
                    .into_iter()
                    .filter(&is_hit);
                tasks.extend(found.map(|task| hit(task, &column.name, TaskStatus::Active)));
            }
            total_active = tasks.len();
        }
        if matches!(status, "completed" | "all") {
            let found = repository.list_archived()?.into_iter();
            let found = found.filter(|task| read.covers(&task.swimlane_id) && is_hit(task));
            tasks.extend(found.map(|task| hit(task, DONE_COLUMN, TaskStatus::Completed)));
            total_completed = tasks.len() - total_active;
        }
    }
    let mut backlog = Vec::new();
    if scope != SearchScope::Board && ticket.is_none() {
        let items = BacklogRepository::new(&database, &*context.app.stamps).list()?;
        let scale = priority_scale_of(context);
        let found = items.into_iter().filter(|item| {
            holds(&item.title, &query)
                || holds(&item.description, &query)
                || item.labels.iter().any(|label| holds(label, &query))
        });
        backlog.extend(found.map(|item| backlog_hit(item, &scale)));
    }
    Ok(CommandResponse::data(json!({
        "tasks": tasks,
        "backlog": backlog,
        "totalActive": count(total_active),
        "totalCompleted": count(total_completed),
        "totalBacklog": count(backlog.len()),
        "scope": scope,
    })))
}

/// The tasks of a board, and what is said of their columns.
struct BoardTasks {
    /// Those in a column, then the completed ones.
    tasks: Vec<Task>,
    columns: Vec<Swimlane>,
    read: BoardsRead,
}

impl BoardTasks {
    fn read(context: &CommandContext) -> Result<Self> {
        let read = every_board(context)?;
        let database = context.database()?;
        let repository: TaskRepository<'_> = context.tasks(&database);
        let columns = list_active_swimlanes(&context.swimlanes(&database))?;
        let mut tasks = Vec::new();
        for column in &columns {
            tasks.extend(repository.list(Some(&column.id))?);
        }
        tasks.extend(repository.list_archived()?);
        Ok(Self {
            tasks,
            columns,
            read,
        })
    }

    fn column_of(&self, task: &Task) -> Option<&Swimlane> {
        self.columns
            .iter()
            .find(|column| column.id == task.swimlane_id)
    }

    /// The name of the task's column, behind its board's in a project with several.
    fn column_label(&self, task: &Task) -> String {
        let name = if task.archived_at.is_some() {
            DONE_COLUMN
        } else {
            self.column_of(task)
                .map_or(UNKNOWN_COLUMN, |column| column.name.as_str())
        };
        self.read.column_label(&task.swimlane_id, name)
    }

    fn role(&self, task: &Task) -> Option<SwimlaneRole> {
        role_of(self.column_of(task)?)
    }

    async fn knowledge_of(&self, context: &CommandContext, tasks: &[Task]) -> KnownOfTasks {
        let asked: Vec<(String, bool)> = tasks
            .iter()
            .map(|task| {
                let finished =
                    task.archived_at.is_some() || self.column_of(task).is_some_and(is_done);
                (task.id.clone(), finished)
            })
            .collect();
        task_knowledge_for(&*context.app.knowledge, &asked).await
    }

    /// The task as text: its line, then what is known of it.
    fn block(
        &self,
        context: &CommandContext,
        task: &Task,
        state: Option<TaskAgentState>,
        description_chars: usize,
        known: &KnownOfTasks,
    ) -> String {
        let mut lines = vec![task_line(
            task,
            &self.column_label(task),
            &context.app.paths,
            state,
        )];
        lines.extend(task_description_lines(&task.description, description_chars));
        lines.extend(task_issue_lines(context, task));
        lines.extend(task_artifact_lines(task));
        lines.extend(
            known
                .lines_by_task
                .get(&task.id)
                .into_iter()
                .flatten()
                .cloned(),
        );
        lines.join("\n")
    }

    fn data(&self, context: &CommandContext, task: &Task, known: &KnownOfTasks) -> Value {
        let mut entry = Map::new();
        let mut set = |name: &str, value: Value| {
            entry.insert(name.to_owned(), value);
        };
        set("id", json!(task.id));
        set("displayId", json!(task.display_id));
        set("title", json!(task.title));
        set("description", json!(task.description));
        set("column", json!(self.column_label(task)));
        set("branchName", json!(task.branch_name));
        set("baseBranch", json!(task.base_branch));
        add_worktree_fields(&mut entry, task, &context.app.paths);
        let mut set = |name: &str, value: Value| {
            entry.insert(name.to_owned(), value);
        };
        set("prNumber", json!(task.pr_number));
        set("prUrl", json!(task.pr_url));
        set("artifacts", json!(task.artifacts));
        set("useWorktree", json!(task.use_worktree));
        set("automationsDisabled", json!(task.automations_disabled));
        set(
            "status",
            json!(if task.archived_at.is_some() {
                TaskStatus::Completed
            } else {
                TaskStatus::Active
            }),
        );
        set("knowledge", json!(known.knowledge_by_task.get(&task.id)));
        Value::Object(entry)
    }
}

/// The backlog items `find_task` means. An id alone names one item.
fn backlog_matches(
    repository: &BacklogRepository<'_>,
    id: Option<&str>,
    title: Option<&str>,
) -> Result<Vec<BacklogTask>> {
    let Some(title) = title else {
        return Ok(match id {
            Some(id) => repository.get_by_id(id)?.into_iter().collect(),
            None => Vec::new(),
        });
    };
    let mut items = repository.list()?;
    items.retain(|item| id == Some(item.id.as_str()) || holds(&item.title, title));
    Ok(items)
}

/// `find_task`
pub(crate) async fn find_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let number = |name: &str| params.given(name).and_then(Value::as_f64).map(Number::new);
    let display_id = number("displayId");
    let id = params.filled("id");
    let branch = params.filled("branch");
    let title = params.filled("title").map(str::to_lowercase);
    let pr_number = number("prNumber");

    let mut board = BoardTasks::read(context)?;
    let backlog = {
        let database = context.database()?;
        let items = BacklogRepository::new(&database, &*context.app.stamps);
        backlog_matches(&items, id, title.as_deref())?
    };
    let branch_query = branch.map(str::to_lowercase);
    let mut tasks = std::mem::take(&mut board.tasks);
    tasks.retain(|task| {
        id == Some(task.id.as_str())
            || display_id == Some(task.display_id)
            || branch_query.as_ref().is_some_and(|query| {
                task.branch_name
                    .as_ref()
                    .is_some_and(|branch| holds(branch, query))
            })
            || title
                .as_ref()
                .is_some_and(|query| holds(&task.title, query))
            || (pr_number.is_some() && pr_number == task.pr_number)
    });
    if tasks.is_empty() && backlog.is_empty() {
        let criteria = [
            id.map(|id| format!("id \"{id}\"")),
            display_id.map(|number| format!("#{number}")),
            branch.map(|branch| format!("branch \"{branch}\"")),
            title.as_ref().map(|title| format!("title \"{title}\"")),
            pr_number.map(|number| format!("PR #{number}")),
        ];
        let criteria: Vec<String> = criteria.into_iter().flatten().collect();
        return Ok(CommandResponse::told(
            format!(
                "No tasks or backlog items found matching {}.",
                criteria.join(" or ")
            ),
            json!({ "tasks": [], "backlog": [] }),
        ));
    }
    let scale = priority_scale_of(context);
    let mut sections = vec![format!("Found {} match(es):", tasks.len() + backlog.len())];
    let known = board.knowledge_of(context, &tasks).await;
    if !tasks.is_empty() {
        if !backlog.is_empty() {
            sections.push(format!("\nBoard ({}):", tasks.len()));
        }
        let description_chars = description_chars_for(tasks.len());
        let blocks = tasks.iter().map(|task| {
            let role = board.role(task);
            let state = agent_can_run(task, role).then(|| context.app.agents.state(task, role));
            Ok(board.block(context, task, state.transpose()?, description_chars, &known))
        });
        sections.push(blocks.collect::<Result<Vec<_>>>()?.join("\n"));
    }
    if !backlog.is_empty() {
        if !tasks.is_empty() {
            sections.push(format!("\nBacklog ({}):", backlog.len()));
        }
        let lines = backlog.iter().map(|item| {
            let labels = if item.labels.is_empty() {
                String::new()
            } else {
                format!(" [{}]", item.labels.join(", "))
            };
            let priority = priority_name(item.priority, &scale);
            format!(
                "- \"{}\" ({priority}){labels} (id: {})",
                item.title, item.id
            )
        });
        sections.push(lines.collect::<Vec<_>>().join("\n"));
    }
    if !known.notes.is_empty() {
        sections.push(known.notes.join("\n"));
    }
    let found: Vec<Value> = tasks
        .iter()
        .map(|task| board.data(context, task, &known))
        .collect();
    let backlog: Vec<BacklogHit> = backlog
        .into_iter()
        .map(|item| backlog_hit(item, &scale))
        .collect();
    Ok(CommandResponse::told(
        sections.join("\n"),
        json!({ "tasks": found, "backlog": backlog }),
    ))
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// The folder of a worktree that a path is in.
fn worktree_folder(normalized: &str) -> Option<&str> {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant, and the tests use it"
    )]
    static FOLDER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[^\n\r\x{2028}\x{2029}]*(?:^|/)\.kangentic/worktrees/([^/]+)")
            .expect("a pattern in the source is valid")
    });
    Some(FOLDER.captures(normalized)?.get(1)?.as_str())
}

/// `get_current_task`
pub(crate) async fn get_current_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let cwd = params.filled("cwd");
    let branch = params.filled("branch").map(str::to_lowercase);
    let own_task = context.caller.task_id.as_ref().filter(|id| !id.is_empty());
    if cwd.is_none() && branch.is_none() && own_task.is_none() {
        return decline("Provide at least one of: cwd, branch.");
    }
    let paths = &context.app.paths;
    let cwd = cwd.map(|cwd| normalize_path(&paths.from_agent(cwd)));
    let folder = cwd
        .as_deref()
        .and_then(worktree_folder)
        .map(|folder| format!("/{folder}"));
    let board = BoardTasks::read(context)?;
    let is_match = |task: &&Task| {
        let worktree = filled(task.worktree_path.as_ref()).map(normalize_path);
        let in_worktree = worktree.is_some_and(|path| {
            cwd.as_ref() == Some(&path)
                || folder.as_ref().is_some_and(|folder| path.ends_with(folder))
        });
        let task_branch = filled(task.branch_name.as_ref()).map(str::to_lowercase);
        in_worktree || (branch.is_some() && task_branch == branch)
    };
    let mut matches: Vec<Task> = board.tasks.iter().filter(is_match).cloned().collect();
    // The original compares the texts, so `/a/` is not the project folder `/a`.
    let is_project_folder = cwd
        .as_ref()
        .is_some_and(|cwd| *cwd == normalize_path(&paths.shell_folder));
    if matches.is_empty() && is_project_folder {
        let in_project_folder = board.tasks.iter().filter(|task| {
            filled(task.worktree_path.as_ref()).is_none()
                && filled(task.session_id.as_ref()).is_some()
                && task.archived_at.is_none()
        });
        matches = in_project_folder.cloned().collect();
        if matches.len() != 1 {
            matches.clear();
        }
    }
    let mut own_task_note = "";
    if matches.is_empty()
        && let Some(own_task) = own_task
    {
        matches = board
            .tasks
            .iter()
            .filter(|task| task.id == *own_task)
            .cloned()
            .collect();
        if !matches.is_empty() && (branch.is_some() || (cwd.is_some() && !is_project_folder)) {
            own_task_note =
                "No task matches the cwd or branch you named, so this is your own task.\n";
        }
    }
    if matches.is_empty() {
        return Ok(CommandResponse::told(
            "No task found for current context.".to_owned(),
            Value::Null,
        ));
    }
    let known = board.knowledge_of(context, &matches).await;
    let description_chars = description_chars_for(matches.len());
    let blocks: Vec<String> = matches
        .iter()
        .map(|task| board.block(context, task, None, description_chars, &known))
        .collect();
    let blocks = blocks.join("\n");
    let mut data: Vec<Value> = matches
        .iter()
        .map(|task| board.data(context, task, &known))
        .collect();
    let notes = if known.notes.is_empty() {
        String::new()
    } else {
        format!("\n{}", known.notes.join("\n"))
    };
    Ok(if matches.len() == 1 {
        CommandResponse::told(
            format!("{own_task_note}Current task:\n{blocks}{notes}"),
            data.remove(0),
        )
    } else {
        CommandResponse::told(
            format!(
                "Ambiguous: {} tasks match the current context. Disambiguate with displayId.\n{blocks}{notes}",
                matches.len()
            ),
            Value::Array(data),
        )
    })
}
