//! GitHub, through its command line tool `gh`: issues, projects, and what the app wants to know about pull
//! requests.

mod client;
mod failures;
mod issues;
mod projects;
mod pull_requests;
#[cfg(test)]
mod tests;

pub use client::{GhNamedRepository, GhPlace, GitHubClient, GitHubParts};
pub use issues::{GitHubIssuesAdapter, URL_PARSER as ISSUES_URL_PARSER};
pub use projects::{GitHubProjectsAdapter, URL_PARSER as PROJECTS_URL_PARSER};
pub use pull_requests::{
    GhBranchRules, GhMergeBypass, GhPrChecks, GhPrListItem, GhRequiredStatusChecks, GhRulesetBypass,
    GhRulesetBypassMode, GhStatusCheck, NewPullRequest,
};
