//! GitHub, through its command line tool `gh`: issues, projects, and what the app wants to know about pull
//! requests.

mod client;
mod failures;
mod issues;
mod projects;
mod pull_requests;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../shared/src/testing.rs"]
mod testing;
#[cfg(test)]
#[path = "../../../shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;

// The modules name these as `crate::error`.
use kangentic_boards_shared::{answer, error, js, js_date, outside, shared};

pub use client::{GhNamedRepository, GhPlace, GitHubClient, GitHubParts};
pub use issues::{GitHubIssuesAdapter, URL_PARSER as ISSUES_URL_PARSER};
pub use projects::{GitHubProjectsAdapter, URL_PARSER as PROJECTS_URL_PARSER};
pub use pull_requests::{
    GhBranchRules, GhMergeBypass, GhPrChecks, GhPrListItem, GhRequiredStatusChecks,
    GhRulesetBypass, GhRulesetBypassMode, GhStatusCheck, NewPullRequest,
};
