//! The lookups under way, so that a save can wait for the issue somebody just typed.

use std::collections::HashMap;
use std::future::Future;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_shared_types::TaskIssueLink;

/// A lookup that more than one can wait for. It gives the issue, or nothing when there was none to link.
pub type IssueLookup = Shared<LocalBoxFuture<'static, Option<TaskIssueLink>>>;

static PENDING: GlobalSignal<HashMap<String, IssueLookup>> = Signal::global(HashMap::new);

/// Remembers a lookup until it ends. A newer one of the same task takes its place.
pub fn track_issue_lookup(
    task_id: &str,
    lookup: impl Future<Output = Option<TaskIssueLink>> + 'static,
) -> IssueLookup {
    let lookup = lookup.boxed_local().shared();
    PENDING.write().insert(task_id.to_owned(), lookup.clone());
    let (task_id, ended) = (task_id.to_owned(), lookup.clone());
    spawn_forever(async move {
        ended.clone().await;
        let is_newest = PENDING
            .peek()
            .get(&task_id)
            .is_some_and(|newest| newest.ptr_eq(&ended));
        if is_newest {
            PENDING.write().remove(&task_id);
        }
    });
    lookup
}

#[must_use]
pub fn pending_issue_lookup(task_id: &str) -> Option<IssueLookup> {
    PENDING.peek().get(task_id).cloned()
}
