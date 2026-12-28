//! `pr-disambiguate.ts`: which of several pull requests is the one of a task.

use std::cmp::Reverse;

use kangentic_i18n::compare_text;

/// `DisambiguationCandidate`
pub trait Candidate {
    /// Whether it comes from a fork.
    fn is_cross_repository(&self) -> bool;
    /// The branch with its commits.
    fn head_ref_name(&self) -> Option<&str>;
    /// The branch it merges into.
    fn base_ref_name(&self) -> Option<&str>;
    /// When it last changed.
    fn updated_at(&self) -> Option<&str>;
}

/// `disambiguatePRCandidates`: an open one first, then one into the base branch, then the newest. `None` when
/// several are left and none is on the hinted branch.
pub fn disambiguate_pr_candidates<'items, Item: Candidate>(
    items: impl IntoIterator<Item = &'items Item>,
    is_open: impl Fn(&Item) -> bool,
    base_branch: Option<&str>,
    branch_hint: Option<&str>,
) -> Option<&'items Item> {
    let mut pool: Vec<&Item> = items
        .into_iter()
        .filter(|item| !item.is_cross_repository())
        .collect();
    if let Some(hint) = branch_hint.filter(|hint| !hint.is_empty()) {
        let is_on_hinted_branch = |item: &&Item| item.head_ref_name() == Some(hint);
        if pool.iter().any(is_on_hinted_branch) {
            pool.retain(is_on_hinted_branch);
        } else if pool.len() > 1 {
            return None;
        }
    }
    let base_branch = base_branch.filter(|base| !base.is_empty());
    let rank = |item: &Item| {
        let into_base = base_branch.is_some() && item.base_ref_name() == base_branch;
        Reverse((is_open(item), into_base))
    };
    pool.sort_by(|left, right| {
        rank(left).cmp(&rank(right)).then_with(|| {
            compare_text(
                right.updated_at().unwrap_or_default(),
                left.updated_at().unwrap_or_default(),
            )
        })
    });
    pool.first().copied()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded {
        id: u32,
        #[serde(default)]
        open: bool,
        #[serde(default)]
        is_cross_repository: bool,
        head_ref_name: Option<String>,
        base_ref_name: Option<String>,
        updated_at: Option<String>,
    }

    impl Candidate for Recorded {
        fn is_cross_repository(&self) -> bool {
            self.is_cross_repository
        }
        fn head_ref_name(&self) -> Option<&str> {
            self.head_ref_name.as_deref()
        }
        fn base_ref_name(&self) -> Option<&str> {
            self.base_ref_name.as_deref()
        }
        fn updated_at(&self) -> Option<&str> {
            self.updated_at.as_deref()
        }
    }

    #[test]
    fn picks_like_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "disambiguate-pr-candidates")
        {
            let items: Vec<Recorded> = case.argument(0);
            let base: Option<String> = case.argument(1);
            let hint: Option<String> = case.argument(2);
            let picked = disambiguate_pr_candidates(
                &items,
                |item| item.open,
                base.as_deref(),
                hint.as_deref(),
            );
            case.assert_returns(&picked.map(|item| item.id));
        }
    }
}
