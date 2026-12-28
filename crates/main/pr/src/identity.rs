//! `pr-identity.ts`: what a task remembers of its pull request.

use kangentic_shared_types::Task;

/// `PR_IDENTITY_COLUMNS`: the columns that name a task's pull request, or could find it again.
pub const PR_IDENTITY_COLUMNS: [&str; 11] = [
    "pr_url",
    "pr_number",
    "pr_state",
    "pr_merge_readiness",
    "pr_head_sha",
    "pr_head_branch",
    "pr_head_repository",
    "pr_maintainer_can_push",
    "pr_head_local_sha",
    "pushed_branch",
    "head_sha",
];

/// `holdsPRIdentity(row)`: whether any of them has a value, an empty one included.
#[must_use]
pub const fn holds_pr_identity(task: &Task) -> bool {
    task.pr_url.is_some()
        || task.pr_number.is_some()
        || task.pr_state.is_some()
        || task.pr_merge_readiness.is_some()
        || task.pr_head_sha.is_some()
        || task.pr_head_branch.is_some()
        || task.pr_head_repository.is_some()
        || task.pr_maintainer_can_push.is_some()
        || task.pr_head_local_sha.is_some()
        || task.pushed_branch.is_some()
        || task.head_sha.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "pr-identity-columns")
        {
            case.assert_returns(&PR_IDENTITY_COLUMNS);
        }
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "holds-pr-identity") {
            case.assert_returns(&holds_pr_identity(&case.argument(0)));
        }
    }
}
