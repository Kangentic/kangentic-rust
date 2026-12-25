//! The first step of `task-move.ts`, until the core has agents to start and to end, and who hears of it.
//!
//! `join-agents` puts `TaskMover` of `app-messages-tasks` in its place, which is the whole of it.

use std::rc::Rc;

use kangentic_app_messages::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_app_services::app::{OpenProject as _, Reports};
use kangentic_app_services::task_delete::WorkflowNews as _;
use kangentic_app_services::task_profile::{BoardProfileList, load_task_profile};
use kangentic_app_services::task_write_announce::{SenderPage, TaskBoardChange, TaskWriteAnnouncer};
use kangentic_artifact_store::service::LocalArtifacts;
use kangentic_automations::held_messages::HeldMessages;
use kangentic_database::write_transaction;
use kangentic_diagnostics::artifacts::view_state::close_artifacts_view;
use kangentic_mobile_protocol::events::event::BoardChange;
use kangentic_pull_requests::linking::PrLinks;
use kangentic_shared_types::{
    OrUnknown, SwimlaneRole, Task, TaskMoveInput, TaskMoveProvenance, TaskMoveRecordOrigin, ipc,
};
use kangentic_transitions::column_strategy::is_move_between_agent_columns;
use serde_json::json;

use super::desk::{Desk, Result};
use super::pushes::Pushes;
use super::shared::Shared;
use super::workflows::WorkflowsLater;
use crate::messages::is_done;

/// Who moves a task.
pub enum Mover {
    /// A person, in the window of this page.
    Page(SenderPage),
    /// An agent, and whether its owner asked for it.
    Agent { owner_requested: bool },
}

/// Moves a task without its agent.
#[derive(Clone)]
pub struct PlainMoves {
    desk: Rc<Desk>,
    locks: TaskLifecycleLocks,
    pushes: Pushes,
    announcer: TaskWriteAnnouncer,
    workflows: WorkflowsLater,
    held: Rc<HeldMessages>,
    links: PrLinks,
    artifacts: LocalArtifacts,
    profiles: Rc<dyn BoardProfileList>,
    reports: Rc<dyn Reports>,
}

impl PlainMoves {
    pub fn new(
        desk: &Rc<Desk>,
        shared: &Shared,
        links: &PrLinks,
        artifacts: &LocalArtifacts,
        profiles: &Rc<dyn BoardProfileList>,
    ) -> Self {
        Self {
            desk: Rc::clone(desk),
            locks: shared.locks.clone(),
            pushes: desk.pushes.clone(),
            announcer: shared.announcer(),
            workflows: shared.workflows.clone(),
            held: Rc::clone(&shared.messaging.held),
            links: links.clone(),
            artifacts: artifacts.clone(),
            profiles: Rc::clone(profiles),
            reports: shared.reports.clone(),
        }
    }

    /// Its project and its place among the changes of the task are settled by this call.
    pub fn make(
        &self,
        project_id: Option<String>,
        input: TaskMoveInput,
        mover: Mover,
    ) -> impl Future<Output = Result<()>> + use<> {
        let project_id = project_id.or_else(|| self.desk.open_now.id());
        let place = self.locks.place(&input.task_id);
        let this = self.clone();
        async move {
            let _held = place.await;
            this.now(project_id.as_deref(), &input, &mover)
        }
    }

    fn now(&self, project_id: Option<&str>, input: &TaskMoveInput, mover: &Mover) -> Result<()> {
        let about = self.desk.about(project_id)?;
        let task_id = input.task_id.as_str();
        let (origin, owner_requested) = match mover {
            Mover::Page(_) => (TaskMoveRecordOrigin::Renderer, None),
            Mover::Agent { owner_requested } => (TaskMoveRecordOrigin::Agent, Some(*owner_requested)),
        };
        let made_by = TaskMoveProvenance {
            origin: OrUnknown::Known(origin),
            reason: None,
            owner_requested,
        };
        let project = self.desk.project(Some(&about.id))?;
        let tasks = project.tasks();
        let before = tasks.get_by_id(task_id)?;
        let columns = project.columns();
        let target = columns.get_by_id(&input.target_swimlane_id)?;
        let from = match &before {
            Some(before) => columns.get_by_id(&before.swimlane_id)?,
            None => None,
        };
        let to_done = target.as_ref().is_some_and(is_done);
        let leaves_column = |before: &Task| before.swimlane_id != input.target_swimlane_id;
        write_transaction(project.database(), |_| {
            tasks.move_to(input, &made_by)?;
            let Some(before) = &before else { return Ok(()) };
            if to_done && leaves_column(before) {
                tasks.archive(task_id)
            } else if before.archived_at.is_some() && !to_done {
                tasks.clear_archived(task_id)
            } else {
                Ok(())
            }
        })?;
        // Nothing moved then.
        let Some(before) = before else { return Ok(()) };
        let role = target.as_ref().and_then(|column| column.role.as_ref());
        let to_todo = role.and_then(OrUnknown::known) == Some(SwimlaneRole::Todo);
        if to_todo
            && leaves_column(&before)
            && let Err(error) = self
                .links
                .forget_pr_link_on_todo_reset(&tasks, &before, &about.id)
        {
            self.reports
                .report("task_move", &error, &[("stage", "pr_forget")], &[]);
        }
        let profile_id = before.profile_id.as_deref();
        let profile = load_task_profile(&*self.profiles, task_id, profile_id, Some(&about.path));
        let mut closed = None;
        if is_move_between_agent_columns(from.as_ref(), target.as_ref(), profile.as_ref())
            && let Err(error) = close_artifacts_view(&tasks, &about.id, task_id, |event| closed = Some(event))
        {
            let tags = [("stage", "close_artifacts_view")];
            self.reports.report("task_move", &error, &tags, &[]);
        }
        // Those who hear of it below read the database too.
        drop(project);
        if (to_done || to_todo) && leaves_column(&before) {
            self.held.clear(&about.id, task_id);
        }
        self.tell(&about.id, &before, mover);
        if let Some(event) = closed {
            self.artifacts.changed().emit(&event);
        }
        self.links.auto_link_pr_for_task(task_id, Some(&about.id));
        Ok(())
    }

    /// The original says it when the row is written and again when the agent has followed. Nothing is between the two here,
    /// so the board and the windows hear it once.
    fn tell(&self, project_id: &str, task: &Task, mover: &Mover) {
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: vec![task.id.clone()],
        };
        self.announcer.board_change(Some(project_id), &change);
        self.workflows.task_changed(Some(task), Some(project_id));
        match mover {
            Mover::Page(page) => self.announcer.to_main_window(Some(*page), Some(project_id)),
            Mover::Agent { .. } => {
                self.pushes
                    .send_on(ipc::TASK_SESSION_RESYNC, &[json!(project_id)]);
                let values = [json!(task.id), json!(task.title), json!(project_id)];
                self.pushes.send_on(ipc::TASK_UPDATED_BY_AGENT, &values);
            }
        }
    }
}
