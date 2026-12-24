//! The platforms. Each folder is one: how it writes a repository's address, and its connector.

pub mod azure_devops;
pub mod bitbucket;
pub mod github;
pub mod gitlab;
mod site;

pub use site::SiteConnectorParts;

use kangentic_shared_types::Number;

/// `stripGitSuffix`
fn without_git_suffix(path: &str) -> &str {
    path.len()
        .checked_sub(4)
        .filter(|start| {
            path.get(*start..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".git"))
        })
        .map_or(path, |end| &path[..end])
}

/// `Number(digits)`
fn number_of(digits: &str) -> Option<Number> {
    digits.parse().ok().map(Number::new)
}

/// A pull request's number as the platforms' clients take it. `None` for one that is no whole number.
fn whole(number: Number) -> Option<u64> {
    number.as_i64().and_then(|number| u64::try_from(number).ok())
}
