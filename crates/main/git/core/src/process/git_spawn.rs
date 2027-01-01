//! `git-spawn.ts`: git with a time limit, which can also be called off.

use std::error::Error;
use std::time::Duration;

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_shared_domain::js;
use tokio_util::sync::CancellationToken;

use crate::error::{GitError, PlainError};
use crate::git::Git;
use crate::process::git_client::into_text;
use crate::process::remote_git::RemoteGitRunner;
use crate::process::spawn_with_abort::{
    MAX_CAPTURED_OUTPUT_CHARS, RunOutput, SpawnTarget, SpawnWithAbortOptions,
};

/// `GitSpawnOptions`
#[derive(Debug, Clone)]
pub struct GitSpawnOptions {
    /// `timeoutMs`
    pub timeout: Duration,
    /// Calls it off.
    pub signal: Option<CancellationToken>,
    /// Its whole environment. This process's own when it is missing.
    pub env: Option<Environment>,
    /// How much of its output is kept, in UTF-16 units.
    pub max_output_chars: usize,
}

impl GitSpawnOptions {
    /// Only a time limit.
    #[must_use]
    pub const fn within(timeout: Duration) -> Self {
        Self {
            timeout,
            signal: None,
            env: None,
            max_output_chars: MAX_CAPTURED_OUTPUT_CHARS,
        }
    }
}

impl Git {
    /// `runGitWithTimeout(cwd, args, options)`
    pub async fn run_git_with_timeout<Argument: AsRef<str>>(
        &self,
        cwd: &str,
        args: &[Argument],
        options: GitSpawnOptions,
    ) -> Result<RunOutput, GitError> {
        let args: Vec<String> = args
            .iter()
            .map(|argument| argument.as_ref().to_owned())
            .collect();
        let label = format!("git {}", args.join(" "));
        if let Some(remote) = self.remote_git_runner_for(cwd) {
            return run_on_host(&*remote, &args, &label, options).await;
        }
        let target = SpawnTarget {
            command: "git",
            args: Some(&args),
            cwd,
            label: &label,
            signal_kill_asserts_timeout: true,
        };
        let options = SpawnWithAbortOptions {
            signal: options.signal,
            env: options.env,
            max_output_chars: options.max_output_chars,
            ..SpawnWithAbortOptions::within(options.timeout)
        };
        self.spawn_with_abort(target, options).await
    }
}

/// Only the time limit reaches the other computer: a run there is not called off, and gets no environment.
async fn run_on_host(
    remote: &dyn RemoteGitRunner,
    args: &[String],
    label: &str,
    options: GitSpawnOptions,
) -> Result<RunOutput, GitError> {
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(PlainError::new(format!("{label} aborted before spawn")).into());
    }
    let result = remote.run(args, Some(options.timeout)).await?;
    let stdout = into_text(result.stdout);
    if result.code != 0 {
        let detail = match js::trim(&result.stderr) {
            "" => js::trim(&stdout),
            stderr => stderr,
        };
        let message = format!("{label} exited with code {}: {detail}", result.code);
        return Err(PlainError::new(message).into());
    }
    Ok(RunOutput {
        stdout,
        stderr: result.stderr,
    })
}

/// `isGitTimeoutError(error)`
#[must_use]
pub fn is_git_timeout_error(error: &(dyn Error + 'static)) -> bool {
    error.to_string().contains("aborted (timeout after")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::remote_git::RemoteGitResult;
    use crate::test_support::{FakeRemote, fake_git};
    use std::sync::Arc;

    #[tokio::test]
    async fn runs_on_the_other_computer_for_a_folder_there() {
        let fake = fake_git();
        let remote = Arc::new(FakeRemote::default());
        let runner = Arc::clone(&remote);
        fake.git
            .set_remote_git_resolver(Some(Arc::new(move |directory| {
                directory
                    .starts_with("ssh:")
                    .then(|| Arc::clone(&runner) as Arc<dyn RemoteGitRunner>)
            })));
        let limit = GitSpawnOptions::within(Duration::from_secs(3));
        remote.answer(RemoteGitResult {
            code: 0,
            stdout: b"a\xff".to_vec(),
            stderr: "note".to_owned(),
        });
        let output = fake
            .git
            .run_git_with_timeout("ssh:/p", &["fetch", "origin"], limit.clone())
            .await
            .unwrap();
        assert_eq!(
            (output.stdout.as_str(), output.stderr.as_str()),
            ("a\u{FFFD}", "note")
        );
        assert_eq!(remote.asked(), ["fetch origin (3s)"]);

        for (stdout, stderr, said) in [("out\n", " err \n", "err"), ("out\n", "\n", "out")] {
            remote.answer(RemoteGitResult {
                code: 128,
                stdout: stdout.as_bytes().to_vec(),
                stderr: stderr.to_owned(),
            });
            let refused = fake
                .git
                .run_git_with_timeout("ssh:/p", &["fetch"], limit.clone())
                .await;
            assert_eq!(
                refused.unwrap_err().to_string(),
                format!("git fetch exited with code 128: {said}")
            );
        }

        let signal = CancellationToken::new();
        signal.cancel();
        let called_off = GitSpawnOptions {
            signal: Some(signal),
            ..limit
        };
        let refused = fake
            .git
            .run_git_with_timeout("ssh:/p", &["fetch"], called_off)
            .await;
        assert_eq!(
            refused.unwrap_err().to_string(),
            "git fetch aborted before spawn"
        );
        assert_eq!(remote.asked().len(), 3);
        assert!(fake.processes.started().is_empty());
    }
}
