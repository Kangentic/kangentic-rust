//! `run-init-script.ts`: the project's Post-Worktree Script, and how many of them run.

use std::time::Duration;

use kangentic_git_core::GitError;
use kangentic_git_core::spawn_with_abort::{RunOutput, SpawnTarget, SpawnWithAbortOptions};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::worktrees::Worktrees;

/// `INIT_SCRIPT_TIMEOUT_MS`
pub const INIT_SCRIPT_TIMEOUT: Duration = Duration::from_mins(10);

/// How many run now, in every project.
pub(crate) struct RunningScripts(watch::Sender<usize>);

impl Default for RunningScripts {
    fn default() -> Self {
        Self(watch::Sender::new(0))
    }
}

/// One of them, until this goes away.
pub(crate) struct RunningScript<'a>(&'a RunningScripts);

impl RunningScripts {
    pub fn start(&self) -> RunningScript<'_> {
        self.0.send_modify(|count| *count += 1);
        RunningScript(self)
    }
}

impl Drop for RunningScript<'_> {
    fn drop(&mut self) {
        self.0.0.send_modify(|count| *count = count.saturating_sub(1));
    }
}

impl Worktrees {
    /// `isAnyInitScriptRunning()`
    #[must_use]
    pub fn is_any_init_script_running(&self) -> bool {
        *self.running_scripts().0.borrow() > 0
    }

    /// `whenNoInitScriptRuns()`
    pub async fn when_no_init_script_runs(&self) {
        let mut count = self.running_scripts().0.subscribe();
        // It fails only when the count is gone, and this has a hold on it.
        let _ = count.wait_for(|count| *count == 0).await;
    }

    /// `runInitScript(script, cwd, options)`: runs a line of the platform's shell.
    ///
    /// # Errors
    /// When it does not end well, or in time, or is called off. One that was stopped is gone by then.
    pub async fn run_init_script(
        &self,
        script: &str,
        cwd: &str,
        timeout: Duration,
        signal: Option<CancellationToken>,
    ) -> Result<RunOutput, GitError> {
        let _running = self.running_scripts().start();
        let target = SpawnTarget {
            command: script,
            args: None,
            cwd,
            label: "init script",
            signal_kill_asserts_timeout: false,
        };
        let options = SpawnWithAbortOptions {
            signal,
            ..SpawnWithAbortOptions::within(timeout)
        };
        self.git().spawn_with_abort(target, options).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempFolder, real_worktrees};
    use futures_util::FutureExt;

    #[tokio::test]
    async fn counts_the_scripts_that_run() {
        let worktrees = real_worktrees();
        worktrees.when_no_init_script_runs().await;
        let first = worktrees.running_scripts().start();
        let second = worktrees.running_scripts().start();
        let mut idle = Box::pin(worktrees.when_no_init_script_runs());
        assert!((&mut idle).now_or_never().is_none());
        drop(first);
        assert!(worktrees.is_any_init_script_running());
        assert!((&mut idle).now_or_never().is_none());
        drop(second);
        idle.await;
        assert!(!worktrees.is_any_init_script_running());
    }

    /// The shell only prints and ends by itself.
    #[tokio::test]
    async fn runs_a_line_of_the_shell_in_the_folder() {
        let folder = TempFolder::new();
        let worktrees = real_worktrees();
        let run = async |script: &str| {
            worktrees
                .run_init_script(script, &folder.path(), INIT_SCRIPT_TIMEOUT, None)
                .await
        };
        let output = run("echo made> made.txt && echo hello").await.unwrap();
        assert_eq!(output.stdout.trim(), "hello");
        assert!(folder.exists("made.txt"));
        let Err(GitError::Spawn(failure)) = run("exit 3").await else {
            panic!("it did not fail");
        };
        assert_eq!(failure.exit_code, Some(3));
        let called_off = CancellationToken::new();
        called_off.cancel();
        let refused = worktrees
            .run_init_script(
                "echo no> no.txt",
                &folder.path(),
                INIT_SCRIPT_TIMEOUT,
                Some(called_off),
            )
            .await;
        assert!(refused.is_err() && !folder.exists("no.txt"));
        assert!(!worktrees.is_any_init_script_running());
    }
}
