//! `safe-mode.ts`: whether a Claude knows `--safe-mode`.
//!
//! Every run the app starts by itself passes it, so the user's hooks, plugins and MCP servers stay out of it. An older
//! Claude fails on the flag, and a run without it would start all of those, so such a run is left out.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use kangentic_shared_domain::release::compare_versions;

/// The first version that knows it.
pub const SAFE_MODE_SINCE: &str = "2.1.169";

pub const SAFE_MODE_FLAG: &str = "--safe-mode";

/// The version of the Claude at each path, as this start of the app found it. The app has one.
#[derive(Debug, Default)]
pub struct ClaudeCliVersions(Mutex<HashMap<String, String>>);

/// `/^\d+\.\d+\.\d+$/`
fn is_plain_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    let is_number = |part: &&str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    parts.len() == 3 && parts.iter().all(is_number)
}

impl ClaudeCliVersions {
    /// Keeps the version that was found, or forgets it when none was.
    pub fn note(&self, cli_path: &str, version: Option<&str>) {
        let mut versions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match version {
            Some(version) => versions.insert(cli_path.to_owned(), version.to_owned()),
            None => versions.remove(cli_path),
        };
    }

    /// `false` only for a Claude that is known to be too old. One nobody looked at counts as new enough, and then its run
    /// fails and says so.
    #[must_use]
    pub fn takes_safe_mode(&self, cli_path: &str) -> bool {
        let versions = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let version = versions.get(cli_path).filter(|version| is_plain_version(version));
        version.is_none_or(|version| compare_versions(version, SAFE_MODE_SINCE) != Ordering::Less)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `claude-safe-mode.test.ts`.
    #[test]
    fn only_a_claude_known_to_be_old_goes_without() {
        let versions = ClaudeCliVersions::default();
        let takes = |version| {
            versions.note("/claude", version);
            versions.takes_safe_mode("/claude")
        };
        for old in ["2.1.138", "2.1.168", "1.0.128"] {
            assert!(!takes(Some(old)), "{old}");
        }
        for new in ["2.1.169", "2.2.0", "10.0.0", "nightly", "2.1", "2.1.138-beta"] {
            assert!(takes(Some(new)), "{new}");
        }
        assert!(!takes(Some("2.1.138")));
        assert!(versions.takes_safe_mode("/other"));
        assert!(takes(None));
    }
}
