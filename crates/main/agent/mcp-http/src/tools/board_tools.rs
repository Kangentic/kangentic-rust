//! The tools that make, change and delete a project's boards. No phone may call one.

use std::sync::Arc;

use kangentic_mcp_server::schema::{SchemaExt, number, object, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::project_boards::{FIRST_BOARD_NAME, board_name_of};
use kangentic_shared_types::ProjectBoard;
use serde_json::{Map, Value, json};

use crate::error::ToolError;
use crate::js::Arguments;
use crate::request::board_changes::{
    BoardAsked, BoardChanges, BoardPlace, BoardToDelete, BoardUpdate, NewBoard,
};
use crate::request::forward::project_selector;
use crate::request::handler_helpers::BOARD_SELECTOR_DESCRIPTION;
use crate::request::owner_deed::{DeedCaller, IN_THE_LEFT_PANEL, counted, with_owners_yes};
use crate::request::project_resolver::{RequestResolver, ResolvedProject};
use crate::request::toolbox::{Answer, Toolbox};

/// What a call of these tools works with.
#[derive(Clone)]
struct BoardTools {
    resolver: Arc<RequestResolver>,
    boards: Arc<dyn BoardChanges>,
    caller_task_id: Option<String>,
    caller_session_id: Option<String>,
}

/// `caller_session_id` is `None` for a caller whose user cannot be asked.
pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    boards: &Arc<dyn BoardChanges>,
    caller_task_id: Option<&str>,
    caller_session_id: Option<&str>,
) {
    let board_tools = BoardTools {
        resolver: Arc::clone(resolver),
        boards: Arc::clone(boards),
        caller_task_id: caller_task_id.map(str::to_owned),
        caller_session_id: caller_session_id.map(str::to_owned),
    };
    let here = board_tools.clone();
    tools.add(create_definition(), move |call| {
        let here = here.clone();
        async move { here.create(&call).await }
    });
    let here = board_tools.clone();
    tools.add(update_definition(), move |call| {
        let here = here.clone();
        async move { here.update(&call).await }
    });
    tools.add(delete_definition(), move |call| {
        let here = board_tools.clone();
        async move { here.delete(&call).await }
    });
}

fn create_definition() -> Definition {
    Definition::new("kangentic_create_board")
        .description(
            "Add a board to a project. A project can hold several boards, each with its own columns, settings \
            and automations, and one shared backlog. A new board has To Do and Done. To duplicate a board, pass \
            `sourceBoard`: the copy gets its columns, settings and automations, and none of its tasks. Pass \
            `sourceProject` too when that board is in another project. Add columns with \
            kangentic_create_column and its `board`. The board the user has open does not change.",
        )
        .arguments(
            object()
                .field(
                    "name",
                    string().describe(
                        "Name of the new board. Must differ from the project's other boards.",
                    ),
                )
                .field(
                    "sourceBoard",
                    string()
                        .optional()
                        .describe("Name or id of the board to duplicate."),
                )
                .field(
                    "sourceProject",
                    string().optional().describe(
                        "Name or id of the project the board to duplicate is in. Omit for the same project. \
                        Alone, it duplicates that project's only board.",
                    ),
                )
                .field("project", project_selector()),
        )
        .access(Access::Mutating)
}

fn update_definition() -> Definition {
    Definition::new("kangentic_update_board")
        .description(
            "Rename a board, or move it to another place among its project's boards in the left panel. Its \
            columns are changed with the column tools.",
        )
        .arguments(
            object()
                .field(
                    "board",
                    string().describe("Name or id of the board to change."),
                )
                .field(
                    "name",
                    string()
                        .optional()
                        .describe("New name. Must differ from the project's other boards."),
                )
                .field(
                    "position",
                    number()
                        .int()
                        .min(1)
                        .optional()
                        .describe("New place among the project's boards, 1 for the first."),
                )
                .field("project", project_selector()),
        )
        .access(Access::Mutating)
}

fn delete_definition() -> Definition {
    Definition::new("kangentic_delete_board")
        .description(
            "Delete a board with its columns and every task on it, Done ones included. The user has to say yes \
            first: the first call changes nothing and returns the question to ask them, and the same call after \
            their yes deletes it. Refused for a project's only board, while an agent works on one of its tasks, \
            and while an unfinished workflow uses it. The project's backlog stays.",
        )
        .arguments(
            object()
                .field("board", string().describe(BOARD_SELECTOR_DESCRIPTION))
                .field("project", project_selector()),
        )
        .access(Access::Mutating)
}

fn place_of(project: &ResolvedProject, board: &ProjectBoard) -> BoardPlace {
    BoardPlace {
        project_id: project.project_id.clone(),
        board_id: board.id.clone(),
    }
}

fn not_saved(reason: Option<String>) -> Option<String> {
    reason.map(|reason| {
        format!("Warning: kangentic.json was not updated, so the change is on this computer only. {reason}")
    })
}

fn answer(lines: impl IntoIterator<Item = String>) -> ToolResult {
    let lines: Vec<_> = lines.into_iter().collect();
    ToolResult::text(lines.join("\n"))
}

impl BoardTools {
    /// The board in the project that `project_selector` named.
    async fn board_in(
        &self,
        project: &ResolvedProject,
        project_selector: Option<&str>,
        board: Option<&str>,
        consequence: &'static str,
    ) -> Result<ProjectBoard, ToolError> {
        // Blank would mean the caller's own board, or the only one, which nobody named.
        if board.is_some_and(|board| trim(board).is_empty()) {
            let words = format!("The board's name is blank. {consequence}");
            return Err(ToolError::refused(words));
        }
        let names_no_project = trim(project_selector.unwrap_or_default()).is_empty();
        let asked = BoardAsked {
            project_id: project.project_id.clone(),
            board: board.map(str::to_owned),
            own_task_id: self.caller_task_id.clone().filter(|_| names_no_project),
            consequence,
        };
        self.boards.find(asked).await
    }

    async fn create(&self, call: &ToolCall) -> Answer {
        let given = |name| call.arguments.text(name);
        let (target_name, source_board) = (given("project"), given("sourceBoard"));
        let source_project = given("sourceProject");
        let target = self.resolver.require_project(target_name)?;
        let source = if source_board.is_none() && source_project.is_none() {
            None
        } else {
            let (project, selector) = match source_project {
                Some(_) => (
                    self.resolver.require_project(source_project)?,
                    source_project,
                ),
                None => (target.clone(), target_name),
            };
            let board = self.board_in(&project, selector, source_board, "No board was created.");
            Some((board.await?, project))
        };
        let place = source
            .as_ref()
            .map(|(board, project)| place_of(project, board));
        let name = given("name").unwrap_or_default().to_owned();
        let creating = self.boards.create(target.project_id.clone(), name, place);
        let NewBoard { created, columns } = self.resolver.change_places(creating).await?;

        let (id, name) = (&created.board.id, board_name_of(&created.board));
        let copied = source.map_or_else(String::new, |(board, _)| {
            format!(
                ", a copy of \"{}\" without its tasks",
                board_name_of(&board)
            )
        });
        let mut lines = vec![format!(
            "Created board \"{name}\" in \"{}\" (id: {id}){copied}. Columns: {}.",
            target.project_name,
            columns.join(", ")
        )];
        if created.named_first_board {
            lines.push(format!(
                "The project now has several boards, so the one it had is called \"{FIRST_BOARD_NAME}\". Pass `board` to the task and column tools from now on."
            ));
        }
        let data = [
            ("id", json!(id)),
            ("name", json!(name)),
            ("projectId", json!(target.project_id)),
            ("columns", json!(columns)),
        ];
        let data = data.map(|(name, value)| (name.to_owned(), value));
        lines.extend(created.notes);
        lines.extend(not_saved(created.not_saved_reason));
        Ok(ToolResult {
            structured: Some(Map::<String, Value>::from_iter(data)),
            ..answer(lines)
        })
    }

    async fn update(&self, call: &ToolCall) -> Answer {
        let update = BoardUpdate {
            name: call.arguments.text("name").map(str::to_owned),
            position: call.arguments.whole("position"),
        };
        if update == BoardUpdate::default() {
            let words = "Pass name, position, or both. The board was not changed.";
            return Err(ToolError::refused(words.to_owned()));
        }
        let selector = call.arguments.text("project");
        let project = self.resolver.require_project(selector)?;
        let named = call.arguments.text("board");
        let board = self.board_in(&project, selector, named, "The board was not changed.");
        let board = board.await?;
        let updating = self.boards.update(place_of(&project, &board), update);
        let updated = self.resolver.change_places(updating).await?;
        let names: Vec<_> = updated
            .names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect();
        let line = format!(
            "Updated board \"{}\" in \"{}\". Its boards, in order: {}.",
            board_name_of(&board),
            project.project_name,
            names.join(", ")
        );
        let warning = not_saved(updated.not_saved_reason);
        Ok(answer([line].into_iter().chain(warning)))
    }

    async fn delete(&self, call: &ToolCall) -> Answer {
        let selector = call.arguments.text("project");
        let project = self.resolver.require_project(selector)?;
        let named = call.arguments.text("board");
        let board = self.board_in(&project, selector, named, "No board was deleted.");
        let board = board.await?;
        let asked = BoardToDelete {
            place: place_of(&project, &board),
            project: self.resolver.in_question(&project)?,
        };
        let own = self.resolver.default_project();
        let caller = DeedCaller {
            context: &*own.context,
            session_id: self.caller_session_id.as_deref(),
            otherwise: IN_THE_LEFT_PANEL,
        };
        let deleted = self.resolver.change_places(async {
            let deed = self.boards.describe_delete(asked.clone()).await?;
            with_owners_yes(caller, deed, |key| self.boards.delete(asked.clone(), key)).await
        });
        let deleted = deleted.await?;
        let tasks = match deleted.task_count {
            0 => String::new(),
            count => format!(" and its {}", counted(count, "task")),
        };
        let line = format!(
            "Deleted board \"{}\" from \"{}\"{tasks}.",
            board_name_of(&board),
            project.project_name
        );
        let warning = not_saved(deleted.not_saved_reason);
        Ok(answer([line].into_iter().chain(warning)))
    }
}
