//! A link to an issue, taken apart.
//!
//! `shared-domain` reads such links and owns this type. It is not on `main` yet, so this stands in for
//! its `ParsedIssueLink`, field by field.

use kangentic_shared_types::IssueTracker;

/// An issue somebody linked to a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedIssueLink {
    /// Whose issue it is.
    pub tracker: IssueTracker,
    /// Its id, as the tracker's API takes it.
    pub issue_id: String,
    /// Its id, as people read it.
    pub display_id: String,
    /// What it belongs to, such as `owner/name`.
    pub repository: Option<String>,
    /// The link.
    pub url: String,
    /// Whether it is a pull request.
    pub pull_request: bool,
}
