//! `git-version.ts`

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::js;

use crate::git::Git;

static VERSION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"(\d+\.\d+\.\d+)", ""));

/// `parseGitVersion(versionOutput)`
#[must_use]
pub fn parse_git_version(version_output: &str) -> Option<String> {
    VERSION
        .group(js::trim(version_output), 1)
        .map(str::to_owned)
}

/// `Number(text)` for a plain number. No text at all is 0.
pub(crate) fn number(text: &str) -> f64 {
    match js::trim(text) {
        "" => 0.0,
        text => text.parse().unwrap_or(f64::NAN),
    }
}

/// `isVersionAtLeast(actual, minimum)`. A part that is missing is 0, and one that is no number decides nothing.
#[must_use]
pub fn is_version_at_least(actual: &str, minimum: &str) -> bool {
    let mut actual_parts = actual.split('.').map(number);
    for minimum_part in minimum.split('.').map(number) {
        let actual_part = actual_parts.next().unwrap_or(0.0);
        if actual_part > minimum_part {
            return true;
        }
        if actual_part < minimum_part {
            return false;
        }
    }
    true
}

impl Git {
    /// `getInstalledGitVersion()`: asked once. `None` is asked again the next time.
    pub async fn get_installed_git_version(&self) -> Option<String> {
        let git = self.clone();
        let version = self.installed_version().get(
            move || async move {
                let output = match (git.parts().current_directory)() {
                    Some(here) => {
                        let client = git.git_at(&here).await.map_err(|_| ())?;
                        client.raw(&["--version"]).await.map_err(|_| ())?
                    }
                    // The version is the same in every folder.
                    None => {
                        let args = ["--version".to_owned()];
                        let options = ExecOptions {
                            windows_hide: true,
                            ..ExecOptions::default()
                        };
                        let run = git.parts().off_main.exec_file_async("git", &args, options);
                        run.await.map_err(|_| ())?.stdout
                    }
                };
                parse_git_version(&output).ok_or(())
            },
            false,
        );
        version.await.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fake_git, load_all, printed};
    use kangentic_agent_common::utility_process::off_main_exec::ExecError;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_and_compares_versions() {
        for case in load_all(&["git-version", "random-git-version"]) {
            case.assert_returns(&parse_git_version(&case.argument::<String>(0)));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "version-at-least") {
            case.assert_returns(&is_version_at_least(
                &case.argument::<String>(0),
                &case.argument::<String>(1),
            ));
        }
    }

    #[tokio::test]
    async fn asks_once_and_again_only_after_no_answer() {
        let fake = fake_git();
        fake.answer(printed("nonsense"));
        fake.answer(Err(ExecError::Other("spawn git ENOENT".to_owned())));
        fake.answer(printed("git version 2.43.0\n"));
        for _ in 0..2 {
            assert_eq!(fake.git.get_installed_git_version().await, None);
        }
        for _ in 0..2 {
            assert_eq!(
                fake.git.get_installed_git_version().await.as_deref(),
                Some("2.43.0")
            );
        }
        assert_eq!(fake.lines(), ["git --version"; 3]);
    }

    /// The app may outlive the folder it was started in.
    #[tokio::test]
    async fn asks_without_a_folder_when_there_is_none() {
        let fake = fake_git();
        fake.lose_the_current_directory();
        fake.answer(Err(ExecError::Other("spawn git ENOENT".to_owned())));
        fake.answer(printed("git version 2.43.0\n"));
        assert_eq!(fake.git.get_installed_git_version().await, None);
        let version = fake.git.get_installed_git_version().await;
        assert_eq!(version.as_deref(), Some("2.43.0"));
        assert_eq!(fake.lines(), ["git --version"; 2]);
        let requests = fake.requests();
        assert!(requests.iter().all(|request| request.options.cwd.is_none()));
    }
}
