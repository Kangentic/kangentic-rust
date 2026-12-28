//! `src/shared/board/board-profile-references.ts`: takes a deleted column out of the board profiles.

use kangentic_shared_types::BoardProfile;
use serde::Serialize;

use crate::js::trim;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrunedProfileReferences {
    pub profiles: Vec<BoardProfile>,
    pub removed_entries: usize,
    pub cleared_plan_exit_targets: usize,
}

/// Drops the column's own entries, and each plan exit target that names it.
#[must_use]
pub fn prune_profile_references(
    profiles: &[BoardProfile],
    column_id: &str,
    column_name: &str,
) -> PrunedProfileReferences {
    let key = |name: &str| trim(name).to_lowercase();
    let target_name = key(column_name);
    let mut pruned = PrunedProfileReferences {
        profiles: profiles.to_vec(),
        removed_entries: 0,
        cleared_plan_exit_targets: 0,
    };
    for profile in &mut pruned.profiles {
        if profile.columns.shift_remove(column_id).is_some() {
            pruned.removed_entries += 1;
        }
        for entry in profile.columns.values_mut() {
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
        for case in load(env!("CARGO_MANIFEST_DIR"), "prune-profile-references") {
            let profiles: Vec<BoardProfile> = case.argument(0);
            case.assert_returns(&prune_profile_references(
                &profiles,
                &case.argument::<String>(1),
                &case.argument::<String>(2),
            ));
        }
    }
}
