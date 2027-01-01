//! Which reads of a checkout's git state are the same one.

use kangentic_shared_types::GitWorkPrHead;

use crate::git::use_git_work_state::GitWorkStateRequest;

/// The folder the checkout is in.
#[must_use]
pub fn git_work_state_folder_of(request: &GitWorkStateRequest) -> &str {
    request
        .worktree_path
        .as_deref()
        .unwrap_or(&request.project_path)
}

/// The same for two requests that get the same answer.
#[must_use]
pub fn git_work_state_key_of(request: &GitWorkStateRequest) -> String {
    let head = request.pr_head.as_ref();
    let of_head = |read: fn(&GitWorkPrHead) -> &Option<String>| {
        let text = head.and_then(|head| read(head).as_deref());
        text.unwrap_or_default()
    };
    let can_push = head.and_then(|head| head.maintainer_can_push);
    [
        git_work_state_folder_of(request),
        &request.base_branch,
        request.cut_from_branch.as_deref().unwrap_or_default(),
        request.pushed_branch.as_deref().unwrap_or_default(),
        if request.pr_merged { "merged" } else { "" },
        of_head(|head| &head.sha),
        of_head(|head| &head.local_sha),
        of_head(|head| &head.branch),
        of_head(|head| &head.repository),
        match can_push {
            Some(true) => "true",
            Some(false) => "false",
            None => "",
        },
    ]
    .join("\0")
}
