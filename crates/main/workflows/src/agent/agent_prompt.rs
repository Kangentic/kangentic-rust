//! What a workflow's agent is told first: `workflow-agent-prompt.ts`.

use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_launch::prompt::{
    BriefXmlInput, INLINE_PROMPT_BUDGET, TemplateVars, build_brief_xml, command_line_length,
    escape_xml, interpolate_task_template,
};
use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_domain::workflows::{done_column, route_candidates};
use kangentic_shared_types::{
    AutomationTrigger, ColumnAutomation, Number, PermissionMode, PlanApproval, ProjectBoard,
    SessionTarget, Swimlane, Workflow,
};
use rusqlite::Connection;

use crate::app::Database;
use crate::error::Result;
use crate::service::format::format_workflow;
use crate::service::home::given;
use crate::turn::step_condition::forward_move_row_names;
use crate::turn::wait::{PERSON_GATE_LINE, board_wait_column_ids, column_purpose};
use crate::workflows::Workflows;

const RECENT_FINISHED_TASKS: i32 = 10;

/// The variables a template may use.
pub const WORKFLOW_AGENT_VARIABLE_NAMES: [&str; 5] = [
    "projectName",
    "projectPath",
    "baseBranch",
    "columns",
    "brief_xml",
];

const TO_BUILD_ON: &str = "Build on it instead of planning again: saving replaces the whole plan, so keep every task you are not changing. Reply in one line that you have the plan, and ask what the user wants to change.";

const SEVERAL_BOARDS: &str = "This project has several boards. Give each task the `board` it goes on. Its route uses that board's columns.";

/// Why an agent starts on a workflow that may have a plan it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowAgentContinueReason {
    NotResumed,
    SavedElsewhere,
}

impl WorkflowAgentContinueReason {
    const fn origin(self) -> &'static str {
        match self {
            Self::NotResumed => "from an earlier conversation that could not be resumed",
            Self::SavedElsewhere => "saved outside this conversation",
        }
    }
}

struct OtherBoard {
    project_id: String,
    name: String,
}

struct FirstMessageParts {
    variables: TemplateVars,
    /// The short lines of the workflow's own project.
    home_pointed: String,
    other_boards: Vec<OtherBoard>,
}

/// The lines for the columns of a project.
#[derive(Default)]
struct ColumnLines {
    inlined: String,
    /// With the columns of its home board alone, and how to read those of each other board.
    pointed: String,
}

/// What a board's automations and its history say. What is read before a failure counts.
#[derive(Default)]
struct BoardHistory {
    finished: Number,
    visits: IndexMap<String, Number>,
    /// The name of each column's automations, with when they run.
    automations: HashMap<String, Vec<String>>,
    turn_end_rows: HashMap<String, Rc<[ColumnAutomation]>>,
    person_gates: indexmap::IndexSet<String>,
    is_whole: bool,
}

fn describe_trigger(row: &ColumnAutomation) -> &str {
    match row.trigger.known() {
        Some(AutomationTrigger::Enter) => "when a task enters",
        Some(AutomationTrigger::TurnEnd) => "when its agent ends a turn",
        Some(AutomationTrigger::Exit) => "when a task leaves",
        None => row.trigger.as_str(),
    }
}

fn is_plan_column(column: &Swimlane) -> bool {
    let mode = column.permission_mode.as_ref();
    mode.is_some_and(|mode| *mode == PermissionMode::Plan)
}

fn describe_run(column: &Swimlane) -> String {
    if !column.auto_spawn {
        return "No agent starts here.".to_owned();
    }
    let agent = if is_plan_column(column) {
        let who = if column.plan_approval == PlanApproval::Automatic {
            "Kangentic approves"
        } else {
            "the user approves"
        };
        format!("An agent in plan mode, whose plan {who} unless a task sets its own planApproval")
    } else {
        "An agent".to_owned()
    };
    let session = if column.session_target == SessionTarget::Isolated {
        " in a session of its own"
    } else {
        ""
    };
    let command = column.auto_command.as_deref().map(js::trim);
    let command = command
        .filter(|command| !command.is_empty())
        .map(|command| format!(", which runs {}", escape_xml(command)))
        .unwrap_or_default();
    format!("{agent}{session}{command}.")
}

/// A board and its columns.
type BoardColumns = (ProjectBoard, Vec<Swimlane>);

impl Workflows {
    fn describe_wait(
        &self,
        column: &Swimlane,
        columns: &[Swimlane],
        is_board_wait: bool,
        turn_end_rows: &[ColumnAutomation],
    ) -> String {
        if is_board_wait {
            return "Wait: on.".to_owned();
        }
        if is_plan_column(column) {
            return "Wait: its plan approval. In wait, it means the user approves the plan, the same as planApproval \"manual\".".to_owned();
        }
        let rules = &*self.app.automation_rules;
        match forward_move_row_names(rules, turn_end_rows, columns, column, None).first() {
            None => {
                "Wait: off unless the user asks. No automation moves a card out of it.".to_owned()
            }
            Some(row) => format!(
                "Wait: off unless the user asks. Its {} automation decides when a card leaves.",
                escape_xml(row)
            ),
        }
    }

    /// `describeColumnsForPlanning`: one line for each column a task can visit, below the name of its board when the
    /// project has several. Empty when it cannot be read.
    #[must_use]
    pub fn describe_columns_for_planning(&self, project_id: &str) -> String {
        self.describe_project(|| self.database(project_id).map(Some))
            .inlined
    }

    fn describe_project(&self, open: impl Fn() -> Result<Option<Database>>) -> ColumnLines {
        let read = || -> Result<Option<(Database, Vec<BoardColumns>)>> {
            let Some(database) = open()? else {
                return Ok(None);
            };
            let columns = self.columns_in(&database);
            let mut boards = Vec::new();
            for board in self.boards_in(&database).list()? {
                let columns = columns.list_for_board(&board.id)?;
                boards.push((board, columns));
            }
            Ok(Some((database, boards)))
        };
        let (database, boards) = match read() {
            Ok(Some(project)) => project,
            Ok(None) => return ColumnLines::default(),
            Err(error) => {
                self.report(&error, "columns_read");
                return ColumnLines::default();
            }
        };
        if let [(_, columns)] = &*boards {
            let lines = self.describe_board(&database, columns);
            return ColumnLines {
                pointed: lines.clone(),
                inlined: lines,
            };
        }
        let mut inlined = vec![SEVERAL_BOARDS.to_owned()];
        let mut pointed = inlined.clone();
        for (board, columns) in &boards {
            let name = escape_xml(board_name_of(board));
            let lines = format!(
                "Board \"{name}\":\n{}",
                self.describe_board(&database, columns)
            );
            pointed.push(if board.is_home {
                lines.clone()
            } else {
                format!(
                    "Board \"{name}\": read its columns with kangentic_list_columns, passing board \"{name}\"."
                )
            });
            inlined.push(lines);
        }
        ColumnLines {
            inlined: inlined.join("\n"),
            pointed: pointed.join("\n"),
        }
    }

    fn describe_board(&self, database: &Connection, columns: &[Swimlane]) -> String {
        let mut history = BoardHistory::default();
        if let Err(error) = self.read_board_history(database, columns, &mut history) {
            self.report(&error, "columns_history_read");
            tracing::warn!(
                "[WORKFLOW-AGENT] Could not read the board history for {{{{columns}}}}: {error}"
            );
        }
        let lines = route_candidates(columns).into_iter().enumerate();
        let lines =
            lines.map(|(index, column)| self.describe_column(index + 1, column, columns, &history));
        lines.collect::<Vec<_>>().join("\n")
    }

    fn read_board_history(
        &self,
        database: &Connection,
        columns: &[Swimlane],
        history: &mut BoardHistory,
    ) -> Result<()> {
        if let Some(done) = done_column(columns) {
            let moves = TaskMoveRepository::new(database);
            let recent =
                moves.recent_finished_column_visits(&done.id, RECENT_FINISHED_TASKS.into())?;
            history.finished = recent.finished;
            history.visits = recent.visits;
        }
        let repository = self.automations_in(database);
        for column in route_candidates(columns) {
            let mut rows = repository.list_for_column(&column.id)?;
            rows.retain(|row| row.enabled);
            let names = rows
                .iter()
                .map(|row| format!("{} ({})", escape_xml(&row.name), describe_trigger(row)));
            history
                .automations
                .insert(column.id.clone(), names.collect());
            rows.retain(|row| row.trigger == AutomationTrigger::TurnEnd);
            history.turn_end_rows.insert(column.id.clone(), rows.into());
        }
        let rules = &*self.app.automation_rules;
        let rows_of = |column_id: &str| {
            let rows = history.turn_end_rows.get(column_id);
            Ok(rows.cloned().unwrap_or_else(|| Vec::new().into()))
        };
        let person_gates = board_wait_column_ids(rules, columns, rows_of, None)?;
        history.person_gates = person_gates;
        history.is_whole = true;
        Ok(())
    }

    fn describe_column(
        &self,
        number: usize,
        column: &Swimlane,
        columns: &[Swimlane],
        history: &BoardHistory,
    ) -> String {
        let is_gate = history.person_gates.contains(&column.id);
        let mut parts = vec![format!(
            "{number}. {}: {}",
            escape_xml(&column.name),
            describe_run(column)
        )];
        if is_gate {
            parts.push(PERSON_GATE_LINE.to_owned());
        }
        if let Some(purpose) = column_purpose(column) {
            parts.push(format!("Its purpose: {}", escape_xml(&purpose)));
        }
        if let Some(names) = history
            .automations
            .get(&column.id)
            .filter(|names| !names.is_empty())
        {
            parts.push(format!("Automations: {}.", names.join(", ")));
        }
        if history.finished.get() > 0.0 {
            let visits = history.visits.get(&column.id).copied().unwrap_or_default();
            parts.push(format!(
                "{visits} of the last {} finished tasks went through it.",
                history.finished
            ));
        }
        if history.is_whole {
            let rows = history.turn_end_rows.get(&column.id);
            let rows: &[ColumnAutomation] = rows.map_or(&[], |rows| rows);
            parts.push(self.describe_wait(column, columns, is_gate, rows));
        }
        parts.join(" ")
    }

    fn other_boards(&self, home_project_id: &str, workflow: &Workflow) -> Result<Vec<OtherBoard>> {
        let project_ids = match self.board_project_ids(home_project_id, workflow) {
            Ok(project_ids) => project_ids,
            Err(error) => {
                self.report(&error, "other_boards_read");
                return Ok(Vec::new());
            }
        };
        let mut boards = Vec::new();
        for project_id in project_ids {
            let project = self.app.projects.get(&project_id)?;
            if let Some(project) = project.filter(|project| !project.name.is_empty()) {
                boards.push(OtherBoard {
                    project_id,
                    name: project.name,
                });
            }
        }
        Ok(boards)
    }

    /// The columns of every board. `has_other_columns` is off for a message that has no room for them.
    fn columns_text(
        &self,
        home_lines: &str,
        other_boards: &[OtherBoard],
        has_other_columns: bool,
    ) -> String {
        let mut sections = vec![home_lines.to_owned()];
        for OtherBoard { project_id, name } in other_boards {
            let name = escape_xml(name);
            if !has_other_columns {
                sections.push(format!(
                    "Columns on \"{name}\": read them with kangentic_list_columns, passing project \"{name}\"."
                ));
                continue;
            }
            let lines = self
                .describe_project(|| self.existing_database(project_id))
                .inlined;
            if !lines.is_empty() {
                sections.push(format!(
                    "Columns on \"{name}\", for tasks on that board:\n{lines}"
                ));
            }
        }
        sections.retain(|section| !section.is_empty());
        sections.join("\n")
    }

    /// `briefXmlOf`: what the user asked for. Empty when the workflow has no brief.
    #[must_use]
    pub fn brief_xml(&self, home_project_id: &str, workflow: &Workflow) -> String {
        let brief = workflow.brief.as_deref().map_or("", js::trim);
        if brief.is_empty() {
            return String::new();
        }
        let (title, description) = brief.split_once('\n').map_or((brief, ""), |(title, rest)| {
            (js::trim(title), js::trim(rest))
        });
        let source = given(workflow.source_task_id.as_ref()).and_then(|task_id| {
            let read = || -> Result<Option<Number>> {
                let database = self.database(home_project_id)?;
                let task = self.tasks_in(&database).get_by_id(task_id)?;
                Ok(task.map(|task| task.display_id))
            };
            read().unwrap_or_else(|error| {
                self.report(&error, "brief_source_read");
                None
            })
        });
        build_brief_xml(&BriefXmlInput {
            source_task_number: source,
            title: title.to_owned(),
            description: description.to_owned(),
        })
    }

    /// `buildWorkflowAgentFirstMessage`. `reserved` is the room that text after the message needs.
    ///
    /// # Errors
    /// When the list of projects cannot be read, here and below.
    pub fn agent_first_message(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
        template: &str,
        reserved: usize,
    ) -> Result<String> {
        let parts = self.first_message_parts(home_project_id, workflow)?;
        Ok(self.render_first_message(&parts, template, reserved))
    }

    fn first_message_parts(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
    ) -> Result<FirstMessageParts> {
        let project = self.app.projects.get(home_project_id)?;
        let root = project
            .as_ref()
            .map_or("", |project| resolve_project_root(&project.path));
        let home_lines = self.describe_project(|| self.database(home_project_id).map(Some));
        let other_boards = self.other_boards(home_project_id, workflow)?;
        let remote = project
            .as_ref()
            .and_then(|project| project.remote.as_ref()?.as_ref());
        let base_branch = if root.is_empty() {
            "main".to_owned()
        } else {
            self.app.settings.default_base_branch(root)
        };
        let values = [
            escape_xml(project.as_ref().map_or("", |project| &project.name)),
            escape_xml(remote.map_or(root, |remote| &remote.path)),
            escape_xml(&base_branch),
            self.columns_text(&home_lines.inlined, &other_boards, true),
            self.brief_xml(home_project_id, workflow),
        ];
        let names = WORKFLOW_AGENT_VARIABLE_NAMES.map(str::to_owned);
        Ok(FirstMessageParts {
            variables: names.into_iter().zip(values).collect(),
            home_pointed: home_lines.pointed,
            other_boards,
        })
    }

    fn render_first_message(
        &self,
        parts: &FirstMessageParts,
        template: &str,
        reserved: usize,
    ) -> String {
        let message = interpolate_task_template(template, &parts.variables);
        if command_line_length(&message) + reserved <= INLINE_PROMPT_BUDGET {
            return message;
        }
        let mut variables = parts.variables.clone();
        let columns = self.columns_text(&parts.home_pointed, &parts.other_boards, false);
        variables.insert("columns".to_owned(), columns);
        interpolate_task_template(template, &variables)
    }

    /// `buildWorkflowAgentContinueMessage`: the first message with the plan that is saved. `None` when there is
    /// no plan.
    ///
    /// # Errors
    /// See [`Self::agent_first_message`].
    pub fn agent_continue_message(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
        template: &str,
        reason: WorkflowAgentContinueReason,
    ) -> Result<Option<String>> {
        let origin = reason.origin();
        let saved_plan = match self.read_workflow(home_project_id, &workflow.id) {
            Ok(view) if view.tasks.is_empty() => return Ok(None),
            Ok(view) => escape_xml(&format_workflow(&view, None)),
            Err(error) => {
                self.report(&error, "plan_read");
                tracing::warn!(
                    "[WORKFLOW-AGENT] Could not read the saved plan for a new conversation: {error}"
                );
                if self.app.reports.is_expected(&error) {
                    return Ok(None);
                }
                let read_it_first = format!(
                    "This workflow may already have a saved plan, {origin}, and it could not be read for this message. Read it first with kangentic_get_workflow, and save nothing until you have: saving replaces the whole plan, so keep every task you are not changing. If it cannot be read, tell the user and stop."
                );
                let room = closing_room(&read_it_first);
                let first = self.agent_first_message(home_project_id, workflow, template, room)?;
                return Ok(Some(format!("{first}\n\n{read_it_first}")));
            }
        };
        let parts = self.first_message_parts(home_project_id, workflow)?;
        let first = self.render_first_message(&parts, template, 0);
        let with_plan = format!(
            "{first}\n\n<saved_plan>\n{saved_plan}\n</saved_plan>\nThis workflow already has the plan in <saved_plan>, {origin}. {TO_BUILD_ON}"
        );
        if command_line_length(&with_plan) <= INLINE_PROMPT_BUDGET {
            return Ok(Some(with_plan));
        }
        let read_it_first = format!(
            "This workflow already has a saved plan, {origin}. Read it first with kangentic_get_workflow. {TO_BUILD_ON}"
        );
        let first = self.render_first_message(&parts, template, closing_room(&read_it_first));
        Ok(Some(format!("{first}\n\n{read_it_first}")))
    }
}

/// The room a closing sentence takes.
fn closing_room(sentence: &str) -> usize {
    command_line_length(&format!("\n\n{sentence}"))
}
