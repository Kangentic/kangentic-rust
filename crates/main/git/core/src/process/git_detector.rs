//! `git-detector.ts`: whether there is a git, where, and whether it is new enough.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::git::MINIMUM_GIT_VERSION;

use crate::git::Git;
use crate::process::git_version::{is_version_at_least, parse_git_version};
use kangentic_shared_types::text_enum;

/// `GitInfo`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitInfo {
    /// There is one.
    pub found: bool,
    /// Where.
    pub path: Option<String>,
    /// Which, when it said so.
    pub version: Option<String>,
    /// The app can work with it.
    pub meets_minimum: bool,
}

text_enum! {
    /// `GitBinaryKind`: what the search path has under the name `git`.
    pub enum GitBinaryKind {
        Missing = "missing",
        Exe = "exe",
        ScriptShim = "script_shim",
        Other = "other",
    }
}

/// `gitBinaryKindOf(gitPath, platform)`
#[must_use]
pub fn git_binary_kind_of(git_path: Option<&str>, platform: Platform) -> GitBinaryKind {
    let Some(git_path) = git_path.filter(|path| !path.is_empty()) else {
        return GitBinaryKind::Missing;
    };
    match platform.extname(git_path).to_lowercase().as_str() {
        ".cmd" | ".bat" => GitBinaryKind::ScriptShim,
        ".exe" | ".com" => GitBinaryKind::Exe,
        "" if !platform.is_windows() => GitBinaryKind::Exe,
        _ => GitBinaryKind::Other,
    }
}

impl Git {
    /// `which('git')`
    async fn git_on_path(&self) -> Option<String> {
        (self.parts().look_up)("git".to_owned())
            .await
            .into_iter()
            .next()
    }

    /// `gitBinaryOnPath()`
    pub async fn git_binary_on_path(&self) -> GitBinaryKind {
        git_binary_kind_of(self.git_on_path().await.as_deref(), self.platform())
    }
}

/// `GitDetector`, which remembers what it found.
pub struct GitDetector {
    git: Git,
    cached: Mutex<Option<GitInfo>>,
}

impl GitDetector {
    /// One that has not looked yet.
    #[must_use]
    pub fn new(git: Git) -> Self {
        Self {
            git,
            cached: Mutex::new(None),
        }
    }

    /// `detect()`
    pub async fn detect(&self) -> GitInfo {
        let cached = self
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(cached) = cached {
            return cached;
        }
        let path = self.git.git_on_path().await;
        let version = match &path {
            Some(path) => self.version_of(path).await,
            None => None,
        };
        let info = GitInfo {
            found: path.is_some(),
            path,
            meets_minimum: version
                .as_deref()
                .is_some_and(|version| is_version_at_least(version, MINIMUM_GIT_VERSION)),
            version,
        };
        *self.cached.lock().unwrap_or_else(PoisonError::into_inner) = Some(info.clone());
        info
    }

    async fn version_of(&self, path: &str) -> Option<String> {
        let options = ExecOptions {
            timeout: Some(Duration::from_secs(5)),
            ..ExecOptions::default()
        };
        let args = ["--version".to_owned()];
        let off_main = &self.git.parts().off_main;
        let output = off_main.exec_file_async(path, &args, options).await;
        parse_git_version(&output.ok()?.stdout)
    }

    /// `invalidateCache()`
    pub fn invalidate_cache(&self) {
        *self.cached.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fake_git, printed, real_git};
    use kangentic_port_fixtures::load;

    #[test]
    fn names_the_kind_of_a_git() {
        for (fixture, platform) in [
            ("git-binary-kind-win32", Platform::Windows),
            ("git-binary-kind-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let path = case.argument::<Option<String>>(0);
                case.assert_returns(&git_binary_kind_of(path.as_deref(), platform));
            }
        }
    }

    #[tokio::test]
    async fn finds_git_once_and_says_whether_it_is_new_enough() {
        let fake = fake_git();
        fake.put_on_path(&["/usr/bin/git", "/opt/git"]);
        fake.answer(printed("git version 2.26.0\n"));
        fake.answer(printed("git version 2.25.9\n"));
        let detector = GitDetector::new(fake.git.clone());
        let found = GitInfo {
            found: true,
            path: Some("/usr/bin/git".to_owned()),
            version: Some("2.26.0".to_owned()),
            meets_minimum: true,
        };
        assert_eq!(detector.detect().await, found);
        assert_eq!(detector.detect().await, found);
        assert_eq!(fake.lines(), ["/usr/bin/git --version"]);
        detector.invalidate_cache();
        assert!(!detector.detect().await.meets_minimum);

        // Git is there, and does not answer.
        detector.invalidate_cache();
        let silent = detector.detect().await;
        assert!(silent.found && silent.version.is_none() && !silent.meets_minimum);

        fake.put_on_path(&[]);
        detector.invalidate_cache();
        let missing = detector.detect().await;
        assert!(!missing.found && missing.path.is_none());
    }

    // runs-here: it starts only git, which names its version.
    #[tokio::test]
    async fn reads_the_version_of_a_real_git() {
        let git = real_git();
        let found = GitDetector::new(git.clone()).detect().await;
        assert!(found.found && found.meets_minimum, "{found:?}");
        assert_eq!(found.version, git.get_installed_git_version().await);
    }
}
