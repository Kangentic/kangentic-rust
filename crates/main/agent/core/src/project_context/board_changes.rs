//! The boards of a project for the tools that change them, on the app's thread. They run the same service as the left
//! panel. No session starts there between the last check before a delete and its first step.

use std::collections::HashSet;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_launch::running_work::ApprovalDeed;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::board_changes::{
    BoardAsked, BoardChanges, BoardPlace, BoardToDelete, BoardUpdate, DeletedBoard, NewBoard,
    UpdatedBoard, board_deed,
};
use kangentic_agent_mcp_http::request::left_panel::moved_to;
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use kangentic_db_repositories::RepositoryError;
use kangentic_project_boards::{BoardToGo, CopyTarget, ProjectBoardError, ProjectBoardService};
use kangentic_shared_domain::project_boards::{
    board_delete_block_message, board_name_of, tasks_already_deleted_message,
};
use kangentic_shared_types::{ProjectBoard, ProjectBoardDeleteBlock, ProjectBoardDeleteResult};

use super::failures::caught_of;
use super::{ProjectContext, ToolContexts};

/// The way to the boards from a thread of the tool server.
pub struct BoardsOfTools(pub ToolContexts);

#[track_caller]
fn failed(error: &ProjectBoardError) -> ToolError {
    ToolError(caught_of(error))
}

fn kept(block: &ProjectBoardDeleteBlock, deleted_task_count: usize) -> ToolError {
    let why = board_delete_block_message(block).english();
    let gone = if deleted_task_count > 0 {
        format!(
            " {}",
            tasks_already_deleted_message(deleted_task_count).english()
        )
    } else {
        String::new()
    };
    ToolError::refused(format!("The board was not deleted. {why}{gone}"))
}

async fn create(
    service: &ProjectBoardService,
    project_id: &str,
    name: String,
    source: Option<BoardPlace>,
) -> Result<NewBoard, ProjectBoardError> {
    let created = match source {
        None => service.create(project_id, name).await,
        Some(source) if source.project_id == project_id => {
            service.duplicate(project_id, source.board_id, name).await
        }
        Some(source) => {
            let target = CopyTarget {
                project_id: project_id.to_owned(),
                name,
            };
            let copying = service.copy_to_project(&source.project_id, source.board_id, target);
            copying.await
        }
    }?;
    let board_id = created.board.id.clone();
    let columns = service.column_names(project_id, board_id).await?;
    Ok(NewBoard { created, columns })
}

async fn update(
    service: &ProjectBoardService,
    place: BoardPlace,
    update: BoardUpdate,
) -> Result<UpdatedBoard, ProjectBoardError> {
    let BoardPlace {
        project_id,
        board_id,
    } = place;
    let mut not_saved_reason = None;
    if let Some(name) = update.name {
        let renaming = service.rename(&project_id, board_id.clone(), name);
        not_saved_reason = renaming.await?.not_saved_reason;
    }
    if let Some(position) = update.position {
        let boards = service.boards(&project_id).await?.into_iter();
        let ids = moved_to(boards.map(|board| board.id).collect(), &board_id, position);
        not_saved_reason = service.reorder(&project_id, ids).await?.not_saved_reason;
    }
    let boards = service.boards_after_change(&project_id).await?;
    Ok(UpdatedBoard {
        names: boards
            .iter()
            .map(|board| board_name_of(board).to_owned())
            .collect(),
        not_saved_reason,
    })
}

/// What would go now, and the question about it.
async fn describe_delete(
    service: &ProjectBoardService,
    asked: &BoardToDelete,
) -> Result<(BoardToGo, ApprovalDeed), ToolError> {
    let place = &asked.place;
    let looking = service.what_goes(&place.project_id, &place.board_id);
    let board = match looking.await.map_err(|error| failed(&error))? {
        Ok(board) => board,
        Err(block) => return Err(kept(&block, 0)),
    };
    let deed = board_deed(asked, &board);
    Ok((board, deed))
}

async fn delete(
    service: &ProjectBoardService,
    asked: &BoardToDelete,
    agreed_key: &str,
) -> Result<Acted<DeletedBoard>, ToolError> {
    let (board, deed) = describe_delete(service, asked).await?;
    if deed.key != agreed_key {
        return Ok(Acted::Changed(deed));
    }
    // The service looks again, and a task that arrives until then keeps the board.
    let agreed: HashSet<String> = board.task_ids.into_iter().collect();
    let place = &asked.place;
    let deleting = service.delete(&place.project_id, &place.board_id, Some(&agreed));
    match deleting.await.map_err(|error| failed(&error))? {
        ProjectBoardDeleteResult::Deleted {
            not_saved_reason, ..
        } => Ok(Acted::Done(DeletedBoard {
            task_count: agreed.len(),
            not_saved_reason,
        })),
        ProjectBoardDeleteResult::Kept {
            block,
            deleted_task_count,
            ..
        } => Err(kept(&block, deleted_task_count)),
    }
}

impl BoardsOfTools {
    fn ask<Answer: Send + 'static, Work>(
        &self,
        work: impl FnOnce(ProjectBoardService) -> Work + Send + 'static,
    ) -> BoxFuture<'static, Result<Answer, ToolError>>
    where
        Work: Future<Output = Result<Answer, ToolError>> + 'static,
    {
        self.0.thread.ask(move |app| {
            let working: LocalBoxFuture<'static, _> = Box::pin(work((app.project_boards)()));
            working
        })
    }
}

impl BoardChanges for BoardsOfTools {
    fn find(&self, asked: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>> {
        // A project that was never opened gets its database here.
        if let Err(error) = self.0.databases.project(&asked.project_id) {
            let error = ToolError::from(RepositoryError::from(error));
            return Box::pin(async { Err(error) });
        }
        self.0.thread.ask(move |app| {
            let gone = || failed(&ProjectBoardError::ProjectGone(asked.project_id.clone()));
            let project = ProjectContext::of(app.clone(), &asked.project_id)
                .map_err(|error| ToolError(caught_of(&error)));
            match project.and_then(|project| project.ok_or_else(gone)) {
                Ok(project) => app.commands.find_board(project, asked),
                Err(error) => Box::pin(async { Err(error) }),
            }
        })
    }

    fn create(
        &self,
        project_id: String,
        name: String,
        source: Option<BoardPlace>,
    ) -> BoxFuture<'static, Result<NewBoard, ToolError>> {
        self.ask(async move |service| {
            let created = create(&service, &project_id, name, source).await;
            created.map_err(|error| failed(&error))
        })
    }

    fn update(
        &self,
        place: BoardPlace,
        changes: BoardUpdate,
    ) -> BoxFuture<'static, Result<UpdatedBoard, ToolError>> {
        self.ask(async move |service| {
            let updated = update(&service, place, changes).await;
            updated.map_err(|error| failed(&error))
        })
    }

    fn describe_delete(
        &self,
        asked: BoardToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>> {
        self.ask(async move |service| Ok(describe_delete(&service, &asked).await?.1))
    }

    fn delete(
        &self,
        asked: BoardToDelete,
        agreed_key: String,
    ) -> BoxFuture<'static, Result<Acted<DeletedBoard>, ToolError>> {
        self.ask(async move |service| delete(&service, &asked, &agreed_key).await)
    }
}
