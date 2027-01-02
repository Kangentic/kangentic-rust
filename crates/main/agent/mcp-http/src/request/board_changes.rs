//! What the tools do to the boards of a project, and what the user is asked before one is deleted.

use std::fmt;

use futures_util::future::BoxFuture;
use kangentic_agent_launch::running_work::{
    ApprovalDeed, DeedVerb, NamedInQuestion, ProjectInQuestion,
};
use kangentic_project_boards::BoardToGo;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::{CreatedProjectBoard, ProjectBoard};

use crate::error::ToolError;
use crate::request::owner_deed::{Acted, counted};

/// A board as a call names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardAsked {
    pub project_id: String,
    /// Its name or its id.
    pub board: Option<String>,
    /// The caller's task, for a call that names no project. Without a name it stands for the board it is on.
    pub own_task_id: Option<String>,
    /// A sentence that says what did not happen, for a refusal.
    pub consequence: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardPlace {
    pub project_id: String,
    pub board_id: String,
}

/// A board that was made.
#[derive(Debug, Clone, PartialEq)]
pub struct NewBoard {
    pub created: CreatedProjectBoard,
    /// The names of its columns.
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardUpdate {
    pub name: Option<String>,
    /// Its place among the project's boards, counted from 1.
    pub position: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatedBoard {
    /// The names of the project's boards, in their order.
    pub names: Vec<String>,
    /// Why `kangentic.json` was not written.
    pub not_saved_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardToDelete {
    pub place: BoardPlace,
    /// Its project, as the question names it.
    pub project: ProjectInQuestion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedBoard {
    pub task_count: usize,
    /// Why `kangentic.json` was not written.
    pub not_saved_reason: Option<String>,
}

/// The boards, for the tools. Each answer comes from the thread that has the sessions, and what was begun there goes on
/// when the caller is gone.
pub trait BoardChanges: Send + Sync {
    /// The one board a call means.
    ///
    /// # Errors
    /// When the name fits none, when several are there and none is named, or when they cannot be read.
    fn find(&self, asked: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>>;

    /// Makes a board with To Do and Done, or a copy of `source` without its tasks.
    ///
    /// # Errors
    /// When the name is blank or taken, or it cannot be written.
    fn create(
        &self,
        project_id: String,
        name: String,
        source: Option<BoardPlace>,
    ) -> BoxFuture<'static, Result<NewBoard, ToolError>>;

    /// # Errors
    /// When the board is gone, the name is blank or taken, or it cannot be written.
    fn update(
        &self,
        place: BoardPlace,
        update: BoardUpdate,
    ) -> BoxFuture<'static, Result<UpdatedBoard, ToolError>>;

    /// The question to ask the user, as of now.
    ///
    /// # Errors
    /// When the board may not go now. Its text says why.
    fn describe_delete(
        &self,
        asked: BoardToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>>;

    /// Deletes the board when it is still what the user said yes to (`agreed_key`).
    ///
    /// # Errors
    /// As [`describe_delete`](Self::describe_delete), and when the delete stops partway.
    fn delete(
        &self,
        asked: BoardToDelete,
        agreed_key: String,
    ) -> BoxFuture<'static, Result<Acted<DeletedBoard>, ToolError>>;
}

/// The question before a board goes.
#[must_use]
pub fn board_deed(asked: &BoardToDelete, board: &BoardToGo) -> ApprovalDeed {
    let (place, project) = (&asked.place, &asked.project);
    let name = board_name_of(&board.board);
    let mut task_ids = board.task_ids.clone();
    task_ids.sort_unstable();
    let goes = if task_ids.is_empty() {
        String::new()
    } else {
        let tasks = counted(task_ids.len(), "task");
        format!(" and its {tasks}, with their worktrees and unmerged work")
    };
    let subject = format!("board:{}:{}", place.project_id, place.board_id);
    let mut key = vec![subject.clone(), name.to_owned()];
    key.append(&mut task_ids);
    ApprovalDeed {
        verb: DeedVerb::Delete,
        subject,
        key: key.join("\n"),
        done_to: NamedInQuestion::Board {
            name: name.to_owned(),
        },
        also_named: project.names(),
        question: format!(
            "This deletes the board \"{name}\" in {}{goes}. It cannot be undone.\nDo you want to delete it?",
            project.in_words()
        ),
    }
}

impl fmt::Debug for dyn BoardChanges {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BoardChanges")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::request::owner_deed::assert_a_yes_is_enough;

    fn deed(name: Value, task_ids: &[&str], folder: Option<&str>) -> ApprovalDeed {
        let board = json!({
            "id": "b2", "name": name, "position": 1, "is_home": false, "created_at": "",
        });
        let asked = BoardToDelete {
            place: BoardPlace {
                project_id: "p1".to_owned(),
                board_id: "b2".to_owned(),
            },
            project: ProjectInQuestion {
                name: "storefront".to_owned(),
                folder_if_name_shared: folder.map(str::to_owned),
            },
        };
        let to_go = BoardToGo {
            board: serde_json::from_value(board).unwrap(),
            task_ids: task_ids.iter().map(|&id| id.to_owned()).collect(),
        };
        board_deed(&asked, &to_go)
    }

    #[test]
    fn the_question_names_the_board_its_project_and_its_tasks() {
        let asked = deed(json!("Bugfix"), &["t2", "t1"], None);
        assert_eq!(
            asked.question,
            "This deletes the board \"Bugfix\" in the project \"storefront\" and its 2 tasks, with their worktrees and unmerged work. It cannot be undone.\nDo you want to delete it?"
        );
        assert_eq!(asked.key, "board:p1:b2\nBugfix\nt1\nt2");
        assert_a_yes_is_enough(&asked);

        let empty = deed(json!("Bugfix"), &[], None);
        assert!(empty.question.starts_with(
            "This deletes the board \"Bugfix\" in the project \"storefront\". It cannot be undone."
        ));
        assert_a_yes_is_enough(&empty);
    }

    /// Two projects can have one name, and a yes about one is none about the other.
    #[test]
    fn the_question_names_the_folder_when_another_project_is_called_the_same() {
        let asked = deed(json!("Bugfix"), &["t1"], Some("/p/storefront"));
        let words = "in the project \"storefront\" at /p/storefront and its 1 task,";
        assert!(asked.question.contains(words), "{}", asked.question);
        let folder = NamedInQuestion::Folder {
            path: "/p/storefront".to_owned(),
        };
        assert!(asked.also_named.contains(&folder));
        assert_a_yes_is_enough(&asked);
    }
}
