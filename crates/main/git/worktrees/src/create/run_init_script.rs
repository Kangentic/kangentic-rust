//! `run-init-script.ts`: the project's Post-Worktree Script, and how many of them run.

use std::sync::Arc;
use std::time::Duration;

use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_git_core::GitError;
use kangentic_git_core::process::spawn_with_abort::{
    RunOutput, SpawnTarget, SpawnWithAbortOptions,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::worktrees::Worktrees;

/// `INIT_SCRIPT_TIMEOUT_MS`
pub const INIT_SCRIPT_TIMEOUT: Duration = Duration::from_mins(10);

#[derive(Debug, Clone, Copy, Default)]
struct Count {
    running: usize,
    /// How often the last one ended. Who waits for that hears of it though the next one started since.
    ends: u64,
}

/// How many run now, in every project.
#[derive(Default)]
pub(crate) struct RunningScripts(Arc<watch::Sender<Count>>);

/// One of them, until this goes away.
pub(crate) struct RunningScript(Arc<watch::Sender<Count>>);

impl RunningScripts {
    pub fn start(&self) -> RunningScript {
        self.0.send_modify(|count| count.running += 1);
        RunningScript(Arc::clone(&self.0))
    }
}

impl Drop for RunningScript {
    fn drop(&mut self) {
        self.0.send_modify(|count| {
            count.running = count.running.saturating_sub(1);
            if count.running == 0 {
                count.ends += 1;
            }
        });
    }
}

impl Worktrees {
    /// `isAnyInitScriptRunning()`
    #[must_use]
    pub fn is_any_init_script_running(&self) -> bool {
        self.running_scripts().0.borrow().running > 0
    }

    /// `whenNoInitScriptRuns()`
    pub async fn when_no_init_script_runs(&self) {
        let mut count = self.running_scripts().0.subscribe();
        let ends = count.borrow().ends;
        // It fails only when the count is gone, and this has a hold on it.
        let _ = count
            .wait_for(|count| count.running == 0 || count.ends != ends)
            .await;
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
        let running = self.running_scripts().start();
        let (git, script, cwd) = (self.git().clone(), script.to_owned(), cwd.to_owned());
        // It counts for as long as it runs, though nobody waits for it any more.
        let run = tokio::spawn(carry_project_log(async move {
            let _running = running;
            let target = SpawnTarget {
                command: &script,
                args: None,
                cwd: &cwd,
                label: "init script",
                signal_kill_asserts_timeout: false,
            };
            let options = SpawnWithAbortOptions {
                signal,
                ..SpawnWithAbortOptions::within(timeout)
            };
            git.spawn_with_abort(target, options).await
        }));
        match run.await {
            Ok(outcome) => outcome,
            // The runtime ends, and with it this wait.
            Err(failure) if failure.is_cancelled() => std::future::pending().await,
            Err(failure) => std::panic::resume_unwind(failure.into_panic()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FaultyDisk, Programs, TempFolder, fake_worktrees_starting, real_worktrees,
    };
    use futures_util::FutureExt;
    use kangentic_agent_common::Platform;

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
        // The next one starts before the one that waited looks.
        let _third = worktrees.running_scripts().start();
        idle.await;
        assert!(worktrees.is_any_init_script_running());
    }

    /// The shell reads one line and ends by itself.
    #[tokio::test]
    async fn counts_one_for_as_long_as_it_runs() {
        let folder = TempFolder::new();
        let worktrees = real_worktrees();
        let path = folder.path();
        let mut run = Box::pin(worktrees.run_init_script(
            "echo made> made.txt",
            &path,
            INIT_SCRIPT_TIMEOUT,
            None,
        ));
        assert!((&mut run).now_or_never().is_none());
        assert!(worktrees.is_any_init_script_running());
        // Nobody waits for it any more, and it runs on.
        drop(run);
        assert!(worktrees.is_any_init_script_running());
        worktrees.when_no_init_script_runs().await;
        assert!(folder.exists("made.txt"));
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

    /// The app has ended its threads, so the script never starts and nobody hears of it.
    #[test]
    fn a_script_after_the_end_of_the_app_answers_nobody() {
        let folder = TempFolder::new();
        let worktrees = real_worktrees();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        // It waits until the threads are gone.
        runtime.shutdown_timeout(Duration::from_secs(60));
        let _guard = handle.enter();
        let cwd = folder.path();
        let limit = Duration::from_secs(60);
        let mut run = Box::pin(worktrees.run_init_script("echo ran> ran.txt", &cwd, limit, None));
        for _ in 0..3 {
            assert!((&mut run).now_or_never().is_none());
        }
        assert!(!worktrees.is_any_init_script_running());
        assert!(!folder.exists("ran.txt"));
    }

    #[tokio::test]
    async fn a_panic_reaches_the_caller_and_the_script_no_longer_counts() {
        let programs = Programs::playing(|_| panic!("no program"));
        let fake = fake_worktrees_starting(programs, Platform::current(), FaultyDisk::default());
        let folder = TempFolder::new();
        let cwd = folder.path();
        let limit = Duration::from_secs(60);
        let run = fake.worktrees.run_init_script("echo", &cwd, limit, None);
        let ended = std::panic::AssertUnwindSafe(run).catch_unwind().await;
        let panic = ended.err().unwrap();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"no program"));
        assert!(!fake.worktrees.is_any_init_script_running());
    }
}
