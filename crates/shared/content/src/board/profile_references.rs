//! `src/shared/board/board-profile-references.ts`: takes a deleted column out of the board profiles.

use std::collections::HashSet;

use kangentic_shared_types::{BoardProfile, Swimlane};
use serde::Serialize;

use crate::js::trim;

/// A column that is deleted, for the profiles that name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedColumn {
    pub id: String,
    pub name: String,
    /// All columns of its board. Another board can have a column of the same name, so a plan exit target is matched by
    /// name for these alone.
    pub board_column_ids: HashSet<String>,
}

impl DeletedColumn {
    /// `on_board` is read before the delete. After it the board is not known any more.
    pub fn new<'a>(id: &str, name: &str, on_board: impl IntoIterator<Item = &'a Swimlane>) -> Self {
        let on_board = on_board.into_iter();
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            board_column_ids: on_board.map(|column| column.id.clone()).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrunedProfileReferences {
    pub profiles: Vec<BoardProfile>,
    pub removed_entries: usize,
    pub cleared_plan_exit_targets: usize,
}

/// Drops the column's own entries, and each plan exit target of its board that names it.
#[must_use]
pub fn prune_profile_references(
    profiles: &[BoardProfile],
    column: &DeletedColumn,
) -> PrunedProfileReferences {
    let key = |name: &str| trim(name).to_lowercase();
    let target_name = key(&column.name);
    let mut pruned = PrunedProfileReferences {
        profiles: profiles.to_vec(),
        removed_entries: 0,
        cleared_plan_exit_targets: 0,
    };
    for profile in &mut pruned.profiles {
        if profile.columns.shift_remove(&column.id).is_some() {
            pruned.removed_entries += 1;
        }
        let entries = profile.columns.iter_mut();
        for (_, entry) in entries.filter(|(id, _)| column.board_column_ids.contains(*id)) {
            if entry
                .plan_exit_target
                .take_if(|target| key(target) == target_name)
                .is_some()
            {
                pruned.cleared_plan_exit_targets += 1;
            }
        }
    }
    pruned
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn takes_a_deleted_column_out() {
        let recorded = |name| load(env!("CARGO_MANIFEST_DIR"), name);
        let older = recorded("prune-profile-references");
        for case in older
            .iter()
            .chain(&recorded("newer/prune-profile-references"))
        {
            let profiles: Vec<BoardProfile> = case.argument(0);
            // 0.74.0 had one board, with every column.
            let every = || {
                profiles
                    .iter()
                    .flat_map(|profile| profile.columns.keys().cloned())
            };
            let column = DeletedColumn {
                id: case.argument(1),
                name: case.argument(2),
                board_column_ids: if case.is_newer() {
                    case.argument(3)
                } else {
                    every().collect()
                },
            };
            case.assert_returns(&prune_profile_references(&profiles, &column));
        }
    }
}
