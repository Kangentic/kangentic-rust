//! Boards under the workspace each is in.

use kangentic_shared_types::TrelloBoardSummary;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkspaceGroup {
    /// Nothing for boards whose workspace the token cannot read.
    pub name: Option<String>,
    pub boards: Vec<TrelloBoardSummary>,
}

/// Groups in the order each workspace first comes up.
#[must_use]
pub fn group_boards_by_workspace(boards: &[TrelloBoardSummary]) -> Vec<WorkspaceGroup> {
    let mut groups: Vec<WorkspaceGroup> = Vec::new();
    for board in boards {
        match groups
            .iter_mut()
            .find(|group| group.name == board.workspace_name)
        {
            Some(group) => group.boards.push(board.clone()),
            None => groups.push(WorkspaceGroup {
                name: board.workspace_name.clone(),
                boards: vec![board.clone()],
            }),
        }
    }
    groups
}
