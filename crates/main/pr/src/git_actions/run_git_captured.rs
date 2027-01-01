//! `run-git-captured.ts`: runs git and keeps what it printed, whatever its exit code.

use std::time::Duration;

use kangentic_agent_common::shared::child_env::child_process_env_over;
use kangentic_git_core::process::spawn_with_abort::{
    KeepOutput, SpawnTarget, SpawnWithAbortOptions, captured_output_of,
};
use kangentic_git_core::{Git, GitError};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;

use crate::js_text;

/// `GIT_ACTION_TIMEOUT_MS`. A hook may run a project's tests.
pub const GIT_ACTION_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Why a run has no exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfinished {
    /// It took too long.
    Timeout,
    /// The host did not answer.
    Unavailable,
}

/// `CapturedGitRun`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapturedGitRun {
    /// Its exit code, when it had one.
    pub exit_code: Option<i64>,
    /// What it printed.
    pub stdout: String,
    /// What it printed as errors.
    pub stderr: String,
    /// Why it did not finish. `None` when it did.
    pub unfinished: Option<Unfinished>,
}

impl CapturedGitRun {
    /// `run.exitCode === 0`
    #[must_use]
    pub fn worked(&self) -> bool {
        self.exit_code == Some(0)
    }

    /// `run.stderr || other`
    pub(crate) fn stderr_or(&self, other: &str) -> String {
        if self.stderr.is_empty() {
            other.to_owned()
        } else {
            self.stderr.clone()
        }
    }

    /// The run of a recording.
    #[cfg(test)]
    pub(crate) fn recorded(run: &serde_json::Value) -> Self {
        Self {
            exit_code: run["exitCode"].as_i64(),
            stdout: run["stdout"].as_str().unwrap().to_owned(),
            stderr: run["stderr"].as_str().unwrap().to_owned(),
            unfinished: match run["unfinished"].as_str() {
                Some("timeout") => Some(Unfinished::Timeout),
                Some("unavailable") => Some(Unfinished::Unavailable),
                _ => None,
            },
        }
    }
}

/// How [`run_git_captured`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureOptions {
    /// How long git may take.
    pub timeout: Duration,
    /// Which end of a long output to keep.
    pub keep_output: KeepOutput,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self::within(GIT_ACTION_TIMEOUT)
    }
}

impl CaptureOptions {
    /// With this time limit.
    #[must_use]
    pub const fn within(timeout: Duration) -> Self {
        Self {
            timeout,
            keep_output: KeepOutput::Tail,
        }
    }
}

/// `runGitCaptured(directory, args, options)`, on the computer the folder is on.
///
/// # Errors
/// When git could not be started, or the host failed in a way that is not about reaching it.
pub async fn run_git_captured<Argument: AsRef<str> + Sync>(
    git: &Git,
    directory: &str,
    args: &[Argument],
    options: CaptureOptions,
) -> Result<CapturedGitRun, GitError> {
    let args: Vec<String> = args
        .iter()
        .map(|argument| argument.as_ref().to_owned())
        .collect();
    if let Some(remote) = git.remote_git_runner_for(directory) {
        return match remote.run(&args, Some(options.timeout)).await {
            Ok(result) => Ok(CapturedGitRun {
                exit_code: Some(result.code),
                stdout: String::from_utf8_lossy(&result.stdout).into_owned(),
                stderr: result.stderr,
                unfinished: None,
            }),
            Err(GitError::RemoteUnavailable(error)) => Ok(CapturedGitRun {
                stderr: error.to_string(),
                unfinished: Some(Unfinished::Unavailable),
                ..CapturedGitRun::default()
            }),
            Err(error) => Err(error),
        };
    }
    let environment = child_process_env_over(
        &(git.parts().environment)(),
        [("GIT_TERMINAL_PROMPT", Some("0")), ("LANGUAGE", Some("en"))],
    );
    let label = format!("git {}", args.first().map_or("", String::as_str));
    let target = SpawnTarget {
        command: "git",
        args: Some(&args),
        cwd: directory,
        label: &label,
        signal_kill_asserts_timeout: true,
    };
    let spawn_options = SpawnWithAbortOptions {
        env: Some(environment),
        keep_output: options.keep_output,
        ..SpawnWithAbortOptions::within(options.timeout)
    };
    match git.spawn_with_abort(target, spawn_options).await {
        Ok(output) => Ok(CapturedGitRun {
            exit_code: Some(0),
            stdout: output.stdout,
            stderr: output.stderr,
            unfinished: None,
        }),
        Err(error) => match captured_output_of(&error).cloned() {
            Some(captured) => Ok(CapturedGitRun {
                exit_code: captured.exit_code,
                stdout: captured.stdout,
                stderr: captured.stderr,
                unfinished: captured.exit_code.is_none().then_some(Unfinished::Timeout),
            }),
            None => Err(error),
        },
    }
}

/// `outputTail(run, maxChars)`: the end of what it printed, errors first.
#[must_use]
pub fn output_tail(run: &CapturedGitRun, max_units: usize) -> String {
    let printed: Vec<String> = [&run.stderr, &run.stdout]
        .into_iter()
        .map(|text| js::trim(&strip_ansi_control_codes(text)).to_owned())
        .filter(|text| !text.is_empty())
        .collect();
    js_text::tail(&printed.join("\n"), max_units)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Answer, ScriptedGit};

    #[test]
    fn tails_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "output-tail") {
            let run = CapturedGitRun::recorded(&case.argument(0));
            case.assert_returns(&output_tail(&run, case.argument(1)));
        }
    }

    #[tokio::test]
    async fn keeps_what_a_local_run_printed() {
        let scripted = ScriptedGit::local(|line| match line {
            "git status" => Answer::printed("clean\n"),
            "git push" => Answer::failed(1, "no\n"),
            _ => Answer::CannotStart,
        });
        let run = async |args: &[&str]| {
            run_git_captured(&scripted.git, "/repo", args, CaptureOptions::default()).await
        };
        let clean = run(&["status"]).await.unwrap();
        assert!(clean.worked());
        assert_eq!(clean.stdout, "clean\n");
        let failed = run(&["push"]).await.unwrap();
        assert_eq!(
            (failed.exit_code, failed.stderr.as_str(), failed.unfinished),
            (Some(1), "no\n", None)
        );
        assert!(run(&["gone"]).await.is_err());

        let environment = scripted.last_environment();
        assert_eq!(environment.get("GIT_TERMINAL_PROMPT").unwrap(), "0");
        assert_eq!(environment.get("LANGUAGE").unwrap(), "en");
    }

    #[tokio::test(start_paused = true)]
    async fn says_when_a_local_run_took_too_long() {
        let scripted = ScriptedGit::local(|_| Answer::Never);
        let run = run_git_captured(&scripted.git, "/repo", &["push"], CaptureOptions::default())
            .await
            .unwrap();
        assert_eq!(
            (run.exit_code, run.unfinished),
            (None, Some(Unfinished::Timeout))
        );
    }

    #[tokio::test]
    async fn asks_the_host_for_a_folder_on_it() {
        let scripted = ScriptedGit::remote(|line| match line {
            "git status" => Answer::failed(3, "odd"),
            "git push" => Answer::Unreachable("host.example did not answer".to_owned()),
            _ => Answer::CannotStart,
        });
        let run = async |args: &[&str]| {
            run_git_captured(&scripted.git, "/repo", args, CaptureOptions::default()).await
        };
        let failed = run(&["status"]).await.unwrap();
        assert_eq!((failed.exit_code, failed.stderr.as_str()), (Some(3), "odd"));
        let unreachable = run(&["push"]).await.unwrap();
        assert_eq!(unreachable.unfinished, Some(Unfinished::Unavailable));
        assert_eq!(unreachable.stderr, "host.example did not answer");
        assert!(run(&["other"]).await.is_err());
    }
}
