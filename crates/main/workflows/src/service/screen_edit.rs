//! What a person changes on the screens of a workflow: the second half of `workflow-view-service.ts`.
//!
//! A task has a key. Before Start that is its key in the plan, and after it the id of its card.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use kangentic_agent_launch::plan_approval::{
    PlannedTask, adopt_legacy_plan_approval, read_planned_plan_step_ids,
};
use kangentic_db_repositories::WorkflowCreateInput;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    Route, RouteFields, default_run_settings, has_run_settings, refusals, route_from_columns,
};
use kangentic_shared_types::{
    Number, PlanApproval, SwimlaneRole, Workflow, WorkflowCanvasPosition, WorkflowDraft,
    WorkflowDraftLink, WorkflowDraftTask, WorkflowJoinCandidate, WorkflowJoinCandidateColumn,
    WorkflowJoinCandidatePlace, WorkflowState, WorkflowTaskRunSettings,
};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::board::{TaskRoute, each_once};
use super::lanes::{BoardNames, PlannedPlace, board_id_of, only_board_of};
use super::members::{AddedTaskInput, LinkEndSelector, LinkedTasksInput};
use super::plan::{MAX_WORKFLOW_TASKS, PlannedTaskInput};
use super::read::planned_run_settings;
use super::run_settings::merge_run_settings;
use crate::error::{Result, WorkflowError};
use crate::service::home::{given, is_archived};
use crate::tasks::WorkflowTask;
use crate::turn::step_condition::has_role;
use crate::turn::task_plan_approval::TaskOnBoard;
use crate::turn::wait::{Refusing, refuse_wait_ids, split_plan_step_waits, waits_on_route};
use crate::workflows::Workflows;

/// The fields of a task's form that a screen sends: `WorkflowTaskInput`, or a part of it. What is `None` was not
/// sent.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ViewTaskInput {
    /// Empty for what is no text, so that the refusal is the same.
    #[serde(deserialize_with = "text")]
    pub title: Option<String>,
    #[serde(deserialize_with = "text")]
    pub description: Option<String>,
    /// Without the labels that are no texts.
    #[serde(deserialize_with = "texts")]
    pub labels: Option<Vec<String>>,
    /// 0 for what is no number.
    #[serde(deserialize_with = "number")]
    pub priority: Option<Number>,
    /// An inner `None` for the workflow's own project.
    #[serde(deserialize_with = "sent")]
    pub project_id: Option<Option<String>>,
    /// An inner `None` for the home board of the project.
    #[serde(deserialize_with = "sent")]
    pub board_id: Option<Option<String>>,
    /// The run settings as they came. [`Workflows::parse_run_settings`] checks them.
    #[serde(flatten)]
    pub run_settings: Map<String, Value>,
}

/// Tells a `null` from a field that is not there.
fn sent<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

fn text<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(Some(value.as_str().unwrap_or_default().to_owned()))
}

fn texts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Vec<String>>, D::Error> {
    let labels: Option<Vec<Value>> = Option::deserialize(deserializer)?;
    let texts = |label: Value| label.as_str().map(str::to_owned);
    Ok(labels.map(|labels| labels.into_iter().filter_map(texts).collect()))
}

fn number<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Number>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(Some(serde_json::from_value(value).unwrap_or_default()))
}

fn refused<T>(reason: impl Into<String>) -> Result<T> {
    Err(WorkflowError::request(reason))
}

/// `requireViewMayChange`
fn require_view_may_change(workflow: &Workflow) -> Result<()> {
    if workflow.state == WorkflowState::Done {
        return refused(format!("\"{}\" is complete.", workflow.title));
    }
    Ok(())
}

/// `requirePlanned`
fn require_planned<'a>(
    draft: &'a mut WorkflowDraft,
    key: &str,
) -> Result<&'a mut WorkflowDraftTask> {
    let mut tasks = draft.tasks.iter_mut();
    let planned = tasks.find(|task| task.key == key);
    planned.ok_or_else(|| WorkflowError::request("That task is no longer in the plan."))
}

/// `nextPlannedKey`
fn next_planned_key(draft: &WorkflowDraft) -> String {
    let used: HashSet<&str> = draft.tasks.iter().map(|task| task.key.as_str()).collect();
    let mut index = draft.tasks.len() + 1;
    while used.contains(format!("task-{index}").as_str()) {
        index += 1;
    }
    format!("task-{index}")
}

/// `plannedTask`: a planned task that visits every column.
fn planned_task(
    key: String,
    title: String,
    settings: WorkflowTaskRunSettings,
) -> WorkflowDraftTask {
    WorkflowDraftTask {
        key,
        title,
        description: String::new(),
        project_id: None,
        board_id: None,
        existing_task_id: None,
        route_start_swimlane_id: None,
        route_last_swimlane_id: None,
        skipped_swimlane_ids: Vec::new(),
        wait_swimlane_ids: Vec::new(),
        labels: Vec::new(),
        priority: Number::ZERO,
        canvas_x: None,
        canvas_y: None,
        plan_approval: None,
        base_branch: settings.base_branch,
        use_worktree: settings.use_worktree,
        run_mode: settings.run_mode,
        profile_id: settings.profile_id,
        agent_override: settings.agent_override,
        model_override: settings.model_override,
        effort_override: settings.effort_override,
        permission_mode: settings.permission_mode,
    }
}

fn set_run_settings(planned: &mut WorkflowDraftTask, settings: WorkflowTaskRunSettings) {
    planned.base_branch = settings.base_branch;
    planned.use_worktree = settings.use_worktree;
    planned.run_mode = settings.run_mode;
    planned.profile_id = settings.profile_id;
    planned.agent_override = settings.agent_override;
    planned.model_override = settings.model_override;
    planned.effort_override = settings.effort_override;
    planned.permission_mode = settings.permission_mode;
}

fn refuse_full_plan(draft: &WorkflowDraft) -> Result<()> {
    if draft.tasks.len() >= MAX_WORKFLOW_TASKS {
        return refused(format!(
            "A workflow plans at most {MAX_WORKFLOW_TASKS} tasks."
        ));
    }
    Ok(())
}

fn selector(task: WorkflowTask) -> LinkEndSelector {
    LinkEndSelector {
        task: task.task.id,
        project: Some(task.project_id),
    }
}

/// The route through the columns that are switched on.
fn chosen_route(
    columns: &[kangentic_shared_types::Swimlane],
    column_ids: &[String],
) -> Result<TaskRoute> {
    let Some(route) = route_from_columns(columns, column_ids) else {
        return refused(refusals::route_empty().english());
    };
    let RouteFields {
        route_start_swimlane_id: start,
        route_last_swimlane_id: last,
        skipped_swimlane_ids: skipped,
    } = route;
    Ok(TaskRoute {
        start,
        last,
        skipped,
    })
}

impl Workflows {
    /// `editDraft`
    fn edit_draft(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        edit: impl FnOnce(&mut WorkflowDraft) -> Result<()>,
    ) -> Result<()> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_view_may_change(&workflow)?;
        if workflow.state != WorkflowState::Draft {
            return refused(format!("\"{}\" has started.", workflow.title));
        }
        let mut draft = workflow.draft.unwrap_or_else(|| WorkflowDraft {
            tasks: Vec::new(),
            links: Vec::new(),
        });
        edit(&mut draft)?;
        let database = self.database(home_project_id)?;
        let workflows = self.workflows_in(&database);
        workflows.save_draft(workflow_id, &draft, None, None)?;
        self.notify_changed(home_project_id, workflow_id);
        Ok(())
    }

    /// `requireCreated`
    fn require_created(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
    ) -> Result<WorkflowTask> {
        let mut tasks = self
            .workflow_tasks(home_project_id, workflow_id)?
            .into_iter();
        let found = tasks.find(|entry| entry.task.id == key);
        found.ok_or_else(|| WorkflowError::request("That task is no longer in this workflow."))
    }

    /// The workflow, when a screen may change it.
    fn changing(&self, home_project_id: &str, workflow_id: &str) -> Result<Workflow> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_view_may_change(&workflow)?;
        Ok(workflow)
    }

    /// `createWorkflowForView`: an empty workflow, or one whose brief is a task in To Do.
    ///
    /// # Errors
    /// When the task cannot become a workflow, or a database fails.
    pub fn create_workflow_for_view(
        &self,
        home_project_id: &str,
        source_task_id: Option<&str>,
    ) -> Result<Workflow> {
        let Some(source_task_id) = source_task_id.filter(|task_id| !task_id.is_empty()) else {
            return self.create_workflow(home_project_id, &WorkflowCreateInput::default());
        };
        let database = self.database(home_project_id)?;
        let source = self.tasks_in(&database).get_by_id(source_task_id)?;
        let Some(source) = source.filter(|source| !is_archived(source)) else {
            return refused("That task is no longer on the board.");
        };
        let label = format!("#{}", source.display_id);
        if self.is_in_workflow(&source, home_project_id) {
            return refused(format!("{label} is already in a workflow."));
        }
        let columns = self.safe_columns(home_project_id);
        let column = columns
            .iter()
            .find(|column| column.id == source.swimlane_id);
        if !column.is_some_and(|column| has_role(column, SwimlaneRole::Todo)) {
            return refused(format!(
                "{label} has started. Only a task in To Do can become a workflow."
            ));
        }
        let texts = [js::trim(&source.title), js::trim(&source.description)];
        let texts: Vec<&str> = texts.into_iter().filter(|text| !text.is_empty()).collect();
        self.create_workflow(
            home_project_id,
            &WorkflowCreateInput {
                title: None,
                brief: Some(texts.join("\n\n")),
                source_task_id: Some(source.id),
            },
        )
    }

    /// `addViewTask`: returns the key of the new task.
    ///
    /// # Errors
    /// Why the task cannot be added, or when a database fails. The same goes for every change below.
    pub fn add_view_task(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        input: ViewTaskInput,
    ) -> Result<String> {
        let title = js::trim(input.title.as_deref().unwrap_or_default()).to_owned();
        if title.is_empty() {
            return refused("The task needs a title.");
        }
        let project_id =
            self.resolve_project_id(home_project_id, input.project_id.flatten().as_deref())?;
        let workflow = self.changing(home_project_id, workflow_id)?;
        let requested = self.parse_run_settings(&input.run_settings)?;
        let profile_id = requested.profile_id.clone().flatten();
        self.require_profile_on_board(&project_id, profile_id.as_deref())?;
        let run_settings = merge_run_settings(&default_run_settings(), requested);
        let description = input.description.unwrap_or_default();
        let labels = input.labels.unwrap_or_default();
        let priority = input.priority.unwrap_or_default();
        if workflow.state != WorkflowState::Draft {
            let added = AddedTaskInput {
                task: PlannedTaskInput {
                    title: Some(title),
                    description: Some(description),
                    labels,
                    priority: Some(priority),
                    project: Some(project_id),
                    board_id: input.board_id.flatten(),
                    ..PlannedTaskInput::default()
                },
                waits_for: Vec::new(),
                run_settings: Some(run_settings),
            };
            return Ok(self
                .add_workflow_task(home_project_id, workflow_id, added)?
                .id);
        }
        let board_id = input.board_id.flatten();
        let board_id = self.planned_board_id(&project_id, board_id.as_deref(), "")?;
        let mut key = String::new();
        self.edit_draft(home_project_id, workflow_id, |draft| {
            refuse_full_plan(draft)?;
            key = next_planned_key(draft);
            draft.tasks.push(WorkflowDraftTask {
                description,
                project_id: Some(project_id).filter(|project_id| project_id != home_project_id),
                board_id,
                labels,
                priority,
                ..planned_task(key.clone(), title, run_settings)
            });
            Ok(())
        })?;
        Ok(key)
    }

    /// `updatePlannedTask`. Another project or board gives the task a route through every column there. Another project
    /// also takes its base branch and profile, which name the old one's, unless the same change sets them.
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn update_planned_task(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        input: ViewTaskInput,
    ) -> Result<()> {
        let requested_project_id = match &input.project_id {
            Some(selector) => Some(self.resolve_project_id(home_project_id, selector.as_deref())?),
            None => None,
        };
        let requested = self.parse_run_settings(&input.run_settings)?;
        self.edit_draft(home_project_id, workflow_id, |draft| {
            let planned = require_planned(draft, key)?;
            if let Some(title) = &input.title {
                let title = js::trim(title);
                if title.is_empty() {
                    return refused("The task needs a title.");
                }
                title.clone_into(&mut planned.title);
            }
            if let Some(description) = input.description {
                planned.description = description;
            }
            if let Some(labels) = input.labels {
                planned.labels = labels;
            }
            if let Some(priority) = input.priority {
                planned.priority = priority;
            }
            let takes_in = given(planned.existing_task_id.as_ref()).is_some();
            let mut current = planned_run_settings(planned);
            if requested_project_id.is_some() || input.board_id.is_some() {
                let current_project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
                let next_project_id = requested_project_id
                    .unwrap_or_else(|| current_project_id.to_owned());
                let before = self.columns_of_planned(current_project_id, (&*planned).into());
                let before = board_id_of(&before);
                let stored = Some(next_project_id.clone())
                    .filter(|project_id| project_id != home_project_id);
                let project_changes = stored != planned.project_id;
                // Without columns its board was deleted. It goes to the home board then, as the form showed it.
                let keeps_board = input.board_id.is_none() && !project_changes && before.is_some();
                let board_id = if keeps_board {
                    planned.board_id.clone()
                } else {
                    let requested = input.board_id.flatten();
                    self.planned_board_id(&next_project_id, requested.as_deref(), "")?
                };
                let place = PlannedPlace {
                    board_id: board_id.as_deref(),
                    existing_task_id: None,
                };
                let after = self.columns_of_planned(&next_project_id, place);
                if project_changes || board_id_of(&after) != before {
                    if takes_in {
                        return refused("A task already on a board stays on its board.");
                    }
                    planned.project_id = stored;
                    planned.board_id = board_id;
                    planned.route_start_swimlane_id = None;
                    planned.route_last_swimlane_id = None;
                    planned.skipped_swimlane_ids.clear();
                    planned.wait_swimlane_ids.clear();
                    planned.plan_approval = None;
                    if project_changes {
                        current.base_branch = None;
                        current.profile_id = None;
                    }
                }
            }
            let profile_id = requested.profile_id.clone().flatten();
            let next = merge_run_settings(&current, requested);
            if takes_in && has_run_settings(&next) {
                return refused(
                    "A task taken in from its board keeps its own base branch, worktree and agent settings.",
                );
            }
            let project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
            self.require_profile_on_board(project_id, profile_id.as_deref())?;
            set_run_settings(planned, next);
            Ok(())
        })
    }

    /// `removeViewTask`
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn remove_view_task(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
    ) -> Result<()> {
        let workflow = self.changing(home_project_id, workflow_id)?;
        if workflow.state == WorkflowState::Draft {
            return self.edit_draft(home_project_id, workflow_id, |draft| {
                require_planned(draft, key)?;
                draft.tasks.retain(|task| task.key != key);
                draft
                    .links
                    .retain(|link| link.blocker != key && link.blocked != key);
                Ok(())
            });
        }
        let task = selector(self.require_created(home_project_id, workflow_id, key)?);
        self.remove_from_workflow(home_project_id, workflow_id, &task)?;
        Ok(())
    }

    /// `setViewLink`: links two tasks, or takes their link away.
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn set_view_link(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        link: &WorkflowDraftLink,
        linked: bool,
    ) -> Result<()> {
        let WorkflowDraftLink { blocker, blocked } = link;
        if blocker == blocked {
            return refused(refusals::self_link().english());
        }
        let workflow = self.changing(home_project_id, workflow_id)?;
        if workflow.state != WorkflowState::Draft {
            let ends = LinkedTasksInput {
                blocker: selector(self.require_created(home_project_id, workflow_id, blocker)?),
                blocked: selector(self.require_created(home_project_id, workflow_id, blocked)?),
            };
            if linked {
                self.link_tasks(home_project_id, workflow_id, &ends)?;
            } else {
                self.unlink_tasks(home_project_id, workflow_id, &ends)?;
            }
            return Ok(());
        }
        self.edit_draft(home_project_id, workflow_id, |draft| {
            require_planned(draft, blocker)?;
            let waiting = require_planned(draft, blocked)?.clone();
            if !linked {
                draft.links.retain(|known| known != link);
                return Ok(());
            }
            if draft.links.contains(link) {
                return Ok(());
            }
            if let Some(refusal) = self.planned_wait_refusal(&waiting, home_project_id) {
                return refused(refusal);
            }
            let known = draft.links.iter();
            let known: Vec<(&str, &str)> = known
                .map(|known| (known.blocker.as_str(), known.blocked.as_str()))
                .collect();
            if self
                .app
                .engine_core
                .would_create_cycle(&known, blocker, blocked)
            {
                return refused(refusals::closes_loop().english());
            }
            draft.links.push(link.clone());
            Ok(())
        })
    }

    /// `listJoinCandidates`: the tasks of one board that can join, newest first.
    ///
    /// # Errors
    /// When there is no such workflow or board, or a database fails.
    pub fn list_join_candidates(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        board_project_id: &str,
    ) -> Result<Vec<WorkflowJoinCandidate>> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let project_id = self.resolve_project_id(home_project_id, Some(board_project_id))?;
        let Some(database) = self.existing_database(&project_id)? else {
            return Ok(Vec::new());
        };
        let columns = self.safe_columns(&project_id);
        let planned = workflow.draft.iter().flat_map(|draft| &draft.tasks);
        let planned: HashSet<&str> = planned
            .filter_map(|planned| given(planned.existing_task_id.as_ref()))
            .collect();
        let mut tasks = self.tasks_in(&database).list(None)?;
        tasks.retain(|task| {
            !planned.contains(task.id.as_str())
                && self.join_refusal(task, &columns, &project_id).is_none()
        });
        tasks.sort_by(|first, second| second.display_id.get().total_cmp(&first.display_id.get()));
        let board_names = BoardNames::new(self);
        let candidates = tasks.into_iter().map(|task| {
            let column = columns.iter().find(|column| column.id == task.swimlane_id);
            let is_waiting = column.is_some_and(|column| has_role(column, SwimlaneRole::Todo));
            WorkflowJoinCandidate {
                project_id: project_id.clone(),
                task_id: task.id,
                display_id: task.display_id,
                title: task.title,
                place: if is_waiting {
                    WorkflowJoinCandidatePlace::Todo
                } else {
                    WorkflowJoinCandidatePlace::Working
                },
                column: WorkflowJoinCandidateColumn {
                    name: column.map(|column| column.name.clone()).unwrap_or_default(),
                    color: column.map(|column| column.color.clone()),
                    icon: column.and_then(|column| column.icon.clone()),
                },
                board_name: board_names
                    .name(&project_id, column.map(|column| column.board_id.as_str())),
            }
        });
        Ok(candidates.collect())
    }

    /// `addCardBlocker`: takes a card in from a board, for the task `blocked_key` to wait for.
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn add_card_blocker(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        blocked_key: &str,
        card: TaskOnBoard<'_>,
    ) -> Result<()> {
        let workflow = self.changing(home_project_id, workflow_id)?;
        let project_id = self.resolve_project_id(home_project_id, Some(card.project_id))?;
        let card = match self.existing_database(&project_id)? {
            Some(database) => self.tasks_in(&database).get_by_id(card.task_id)?,
            None => None,
        };
        let Some(card) = card else {
            return refused("That task is no longer on its board.");
        };
        let columns = self.safe_columns(&project_id);
        if let Some(refusal) = self.join_refusal(&card, &columns, &project_id) {
            return refused(refusal);
        }
        let columns = only_board_of(columns, &card.swimlane_id);
        if workflow.state != WorkflowState::Draft {
            let blocked =
                selector(self.require_created(home_project_id, workflow_id, blocked_key)?);
            let blocker = selector(WorkflowTask {
                project_id,
                task: card,
            });
            self.link_tasks(
                home_project_id,
                workflow_id,
                &LinkedTasksInput { blocker, blocked },
            )?;
            return Ok(());
        }
        self.edit_draft(home_project_id, workflow_id, |draft| {
            if let Some(refusal) =
                self.planned_wait_refusal(require_planned(draft, blocked_key)?, home_project_id)
            {
                return refused(refusal);
            }
            let mut planned = draft.tasks.iter();
            if planned.any(|planned| planned.existing_task_id.as_ref() == Some(&card.id)) {
                return refused(format!("#{} is already in this plan.", card.display_id));
            }
            refuse_full_plan(draft)?;
            let key = next_planned_key(draft);
            let project_id = Some(project_id).filter(|project_id| project_id != home_project_id);
            let source = PlannedTask {
                key: &key,
                project_id: project_id.as_deref(),
                route: Route {
                    start: None,
                    last: None,
                    skipped: &[],
                },
                profile_id: card.profile_id.as_deref(),
                agent_override: card.agent_override.as_deref(),
                plan_approval: None,
            };
            let plan_approval =
                self.planned_plan_approval(home_project_id, &source, card.plan_approval, &columns)?;
            draft.links.push(WorkflowDraftLink {
                blocker: key.clone(),
                blocked: blocked_key.to_owned(),
            });
            draft.tasks.push(WorkflowDraftTask {
                project_id,
                existing_task_id: Some(card.id),
                plan_approval,
                ..planned_task(key, card.title, default_run_settings())
            });
            Ok(())
        })
    }

    /// `setViewRoute`: the task visits these columns.
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn set_view_route(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        column_ids: &[String],
    ) -> Result<()> {
        let workflow = self.changing(home_project_id, workflow_id)?;
        if workflow.state == WorkflowState::Draft {
            return self.edit_draft(home_project_id, workflow_id, |draft| {
                let planned = require_planned(draft, key)?;
                let project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
                let columns = self.columns_of_planned(project_id, (&*planned).into());
                let (on_its_board, lost_waits) =
                    self.planned_on_its_board(project_id, planned, &columns);
                let route = chosen_route(&columns, column_ids)?;
                let kept = &on_its_board.wait_swimlane_ids;
                let mut waits = waits_on_route(&columns, route.as_route(), kept);
                // One that the card's new board has no column for is kept, so that the start still names it.
                waits.extend(lost_waits.into_iter().map(|column| column.id));
                planned.wait_swimlane_ids = waits;
                planned.route_start_swimlane_id = route.start;
                planned.route_last_swimlane_id = route.last;
                planned.skipped_swimlane_ids = route.skipped;
                Ok(())
            });
        }
        let WorkflowTask { project_id, task } =
            self.require_created(home_project_id, workflow_id, key)?;
        let route = chosen_route(&self.columns_of_task(&project_id, &task), column_ids)?;
        let on_board = TaskOnBoard {
            project_id: &project_id,
            task_id: &task.id,
        };
        self.set_task_route_by_ids(home_project_id, workflow_id, on_board, &route)?;
        Ok(())
    }

    /// `setViewWait`: the task waits for a person in these columns. `None` when what was sent is not a list of
    /// texts.
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn set_view_wait(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        column_ids: Option<&[String]>,
    ) -> Result<()> {
        let Some(column_ids) = column_ids else {
            return refused("The columns to wait in must be a list of column ids.");
        };
        let workflow = self.changing(home_project_id, workflow_id)?;
        let waits = each_once(column_ids);
        if workflow.state == WorkflowState::Draft {
            return self.edit_draft(home_project_id, workflow_id, |draft| {
                self.set_planned_wait(home_project_id, require_planned(draft, key)?, waits)
            });
        }
        let WorkflowTask { project_id, task } =
            self.require_created(home_project_id, workflow_id, key)?;
        let on_board = TaskOnBoard {
            project_id: &project_id,
            task_id: &task.id,
        };
        self.set_task_waits_by_ids(home_project_id, workflow_id, on_board, &waits)?;
        Ok(())
    }

    fn set_planned_wait(
        &self,
        home_project_id: &str,
        planned: &mut WorkflowDraftTask,
        waits: Vec<String>,
    ) -> Result<()> {
        let project_id = planned.project_id.clone();
        let project_id = project_id.as_deref().unwrap_or(home_project_id);
        let columns = self.columns_of_planned(project_id, (&*planned).into());
        let (on_its_board, _) = self.planned_on_its_board(project_id, planned, &columns);
        if let Cow::Owned(on_its_board) = on_its_board {
            *planned = on_its_board;
        }
        let label = format!("\"{}\"", planned.title);
        let refusing = Refusing {
            label: &label,
            prefix: "",
        };
        let route: Route<'_> = (&*planned).into();
        refuse_wait_ids(&columns, route, &waits, refusing)?;
        let source: PlannedTask<'_> = (&*planned).into();
        let boards = self.plan_boards(project_id)?;
        let plan_steps = read_planned_plan_step_ids(boards, home_project_id, &source, &columns);
        let split = split_plan_step_waits(&columns, waits, &plan_steps, None, "")?;
        let asked = self
            .board_wait_reader()
            .asked_waits(project_id, &columns, route, &split.waits);
        let plan_approval = if split.names_plan_step {
            let manual = Some(PlanApproval::Manual.into());
            self.planned_plan_approval(home_project_id, &source, manual, &columns)?
        } else {
            planned.plan_approval.clone()
        };
        planned.wait_swimlane_ids = asked;
        planned.plan_approval = plan_approval;
        Ok(())
    }

    /// `setViewPlanApproval`
    ///
    /// # Errors
    /// See [`add_view_task`](Self::add_view_task).
    pub fn set_view_plan_approval(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Result<()> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let workflow = adopt_legacy_plan_approval(self, home_project_id, workflow)?;
        require_view_may_change(&workflow)?;
        if workflow.state == WorkflowState::Draft {
            return self.edit_draft(home_project_id, workflow_id, |draft| {
                let planned = require_planned(draft, key)?;
                let project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
                let columns = self.columns_of_planned(project_id, (&*planned).into());
                let source = (&*planned).into();
                let requested = plan_approval.map(Into::into);
                planned.plan_approval =
                    self.planned_plan_approval(home_project_id, &source, requested, &columns)?;
                Ok(())
            });
        }
        let WorkflowTask { project_id, task } =
            self.require_created(home_project_id, workflow_id, key)?;
        let on_board = TaskOnBoard {
            project_id: &project_id,
            task_id: &task.id,
        };
        self.set_task_plan_approval(home_project_id, workflow_id, on_board, plan_approval)?;
        Ok(())
    }

    /// `setViewPositions`: where the canvas shows each task. `None` lets the canvas place them all again.
    ///
    /// # Errors
    /// When there is no such workflow, or a database fails.
    pub fn set_view_positions(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Result<()> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let by_key: HashMap<&str, &WorkflowCanvasPosition> = positions
            .iter()
            .flat_map(|positions| positions.iter())
            .map(|position| (position.key.as_str(), position))
            .collect();
        let place_of = |key: &str| {
            if positions.is_none() {
                return Some((None, None));
            }
            let position = by_key.get(key)?;
            let (x, y) = (position.x.get(), position.y.get());
            let rounded = |value| Some(Number::new(js::round(value)));
            (x.is_finite() && y.is_finite()).then(|| (rounded(x), rounded(y)))
        };
        if workflow.state == WorkflowState::Draft {
            let mut draft = workflow.draft.unwrap_or_else(|| WorkflowDraft {
                tasks: Vec::new(),
                links: Vec::new(),
            });
            for planned in &mut draft.tasks {
                if let Some((x, y)) = place_of(&planned.key) {
                    planned.canvas_x = x;
                    planned.canvas_y = y;
                }
            }
            let database = self.database(home_project_id)?;
            self.workflows_in(&database)
                .write_draft_layout(workflow_id, &draft)?;
        } else {
            for WorkflowTask { project_id, task } in
                self.workflow_tasks(home_project_id, workflow_id)?
            {
                if let Some((x, y)) = place_of(&task.id) {
                    let database = self.database(&project_id)?;
                    self.tasks_in(&database)
                        .set_canvas_position(&task.id, x, y)?;
                }
            }
        }
        self.notify_changed(home_project_id, workflow_id);
        Ok(())
    }
}
