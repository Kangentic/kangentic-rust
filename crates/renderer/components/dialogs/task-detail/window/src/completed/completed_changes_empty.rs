//! Why a finished task shows no changes: `CompletedChangesEmpty.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg};
use kangentic_shared_types::GitTaskChangesEmptyReason;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::GIT_COMMIT_HORIZONTAL;

/// `EMPTY_REASON_COPY[reason]`
#[must_use]
pub const fn empty_reason_copy(reason: GitTaskChangesEmptyReason) -> Message {
    match reason {
        GitTaskChangesEmptyReason::NoCommits => msg!("No commits for this task"),
        GitTaskChangesEmptyReason::IndexingOff => msg!("Indexing is off, so no commits are linked"),
        GitTaskChangesEmptyReason::NotInClone => msg!("This task's commits are not in this clone"),
    }
}

#[component]
pub fn CompletedChangesEmpty(reason: GitTaskChangesEmptyReason) -> Element {
    rsx! {
        div {
            class: "flex h-full flex-1 flex-col items-center justify-center gap-2 p-4 text-center",
            "data-testid": "completed-changes-empty-{reason.as_str()}",
            Icon { icon: GIT_COMMIT_HORIZONTAL, size: 24.0, class: "text-fg-disabled" }
            span { class: "text-sm text-fg-muted", {empty_reason_copy(reason).show()} }
        }
    }
}
