//! `spawn-with-abort.ts`: a program, or a command line of the user's, that a time limit or the caller can end.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::process::{ChildEvent, CliStopMode, ExitStatus, SpawnOptions};
use kangentic_agent_common::shared::child_env::{Environment, without_own_process_variables};
use kangentic_agent_common::shared::child_tree_stop::child_has_exited;
use kangentic_agent_common::text_decoder::Utf8Decoder;
use kangentic_agent_common::utility_process::off_main_cli::{OffMain, OffMainChild};
use kangentic_shared_domain::js;
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;

use crate::error::{GitError, PlainError, as_a};
use crate::git::{Git, joined};

/// `MAX_CAPTURED_OUTPUT_CHARS`, in UTF-16 units.
pub const MAX_CAPTURED_OUTPUT_CHARS: usize = 1_000_000;

/// `TREE_EXIT_WAIT_MS`: how long a command line that was ended has to be over.
pub const TREE_EXIT_WAIT: Duration = Duration::from_millis(5_000);

/// `ShellLaunch` of `src/main/pty/spawn/shell-launch.ts`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellLaunch {
    /// The program, or the whole line when `shell` is set.
    pub file: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Whether the platform's shell reads the line.
    pub shell: bool,
}

/// `resolveShellLaunch({ command })`: how to start a line of the shell.
pub type ResolveShellLaunch = Arc<dyn Fn(&str) -> ShellLaunch + Send + Sync>;

/// Which end of the output is kept when it is too long.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeepOutput {
    /// The start.
    #[default]
    Head,
    /// The end.
    Tail,
}

/// `SpawnWithAbortOptions`
#[derive(Debug, Clone)]
pub struct SpawnWithAbortOptions {
    /// `timeoutMs`
    pub timeout: Duration,
    /// Calls it off.
    pub signal: Option<CancellationToken>,
    /// Its whole environment. This process's own when it is missing.
    pub env: Option<Environment>,
    /// See [`KeepOutput`].
    pub keep_output: KeepOutput,
    /// How much of it is kept, in UTF-16 units.
    pub max_output_chars: usize,
}

impl SpawnWithAbortOptions {
    /// Only a time limit.
    #[must_use]
    pub const fn within(timeout: Duration) -> Self {
        Self {
            timeout,
            signal: None,
            env: None,
            keep_output: KeepOutput::Head,
            max_output_chars: MAX_CAPTURED_OUTPUT_CHARS,
        }
    }
}

/// `SpawnWithAbortTarget`
#[derive(Debug, Clone, Copy)]
pub struct SpawnTarget<'a> {
    /// The program, or with no `args` a line of the shell.
    pub command: &'a str,
    /// Its arguments.
    pub args: Option<&'a [String]>,
    /// The folder it runs in.
    pub cwd: &'a str,
    /// What messages call it.
    pub label: &'a str,
    /// Whether the message about a signal blames the time limit.
    pub signal_kill_asserts_timeout: bool,
}

/// What a run that worked printed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOutput {
    /// What it printed.
    pub stdout: String,
    /// What it printed as errors.
    pub stderr: String,
}

/// `CapturedOutput`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedOutput {
    /// Its exit code, when it had one.
    pub exit_code: Option<i64>,
    /// What it had printed.
    pub stdout: String,
    /// What it had printed as errors.
    pub stderr: String,
}

/// Why a run did not work, with the fields the original puts on the `Error`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SpawnFailure {
    message: String,
    /// `error.code`, for one that could not start.
    pub code: Option<String>,
    /// `error.exitCode`
    pub exit_code: Option<i64>,
    /// `error.signal`
    pub signal: Option<String>,
    /// `error.timedOut`
    pub timed_out: Option<bool>,
    captured: Option<CapturedOutput>,
}

/// `capturedOutputOf(error)`
#[must_use]
pub fn captured_output_of<'error>(
    error: &'error (dyn Error + 'static),
) -> Option<&'error CapturedOutput> {
    as_a::<SpawnFailure>(error)?.captured.as_ref()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AbortCause {
    Timeout,
    External,
}

/// One of the two outputs, up to its limit.
struct Captured {
    text: String,
    units: usize,
    decoder: Utf8Decoder,
}

impl Captured {
    const fn new() -> Self {
        Self {
            text: String::new(),
            units: 0,
            decoder: Utf8Decoder::new(),
        }
    }

    fn append(&mut self, chunk: &[u8], keep: KeepOutput, limit: usize) {
        let text = self.decoder.write(chunk);
        if keep == KeepOutput::Head && self.units >= limit {
            return;
        }
        self.units += js::length(&text);
        self.text.push_str(&text);
        if keep == KeepOutput::Tail && self.units > 2 * limit {
            self.text = js::last_units(&self.text, limit).to_owned();
            self.units = js::length(&self.text);
        }
    }
}

/// The outputs of a run, and the error it ends in.
struct Run {
    label: String,
    signal_kill_asserts_timeout: bool,
    timeout: Duration,
    /// `abortCause`
    cause: Option<AbortCause>,
    stdout: Captured,
    stderr: Captured,
}

impl Run {
    fn failure(&self, message: String, end: ExitStatus, timed_out: bool) -> GitError {
        let is_over = end.code.is_some() || end.signal.is_some() || timed_out;
        SpawnFailure {
            message,
            code: None,
            exit_code: end.code,
            signal: end.signal,
            timed_out: Some(timed_out),
            captured: is_over.then(|| CapturedOutput {
                exit_code: end.code,
                stdout: self.stdout.text.clone(),
                stderr: self.stderr.text.clone(),
            }),
        }
        .into()
    }

    fn aborted(&self, cause: AbortCause) -> GitError {
        let reason = match cause {
            AbortCause::Timeout => format!("timeout after {}ms", self.timeout.as_millis()),
            AbortCause::External => "external abort".to_owned(),
        };
        let message = format!("{} aborted ({reason}) (child process killed)", self.label);
        self.failure(message, ExitStatus::default(), cause == AbortCause::Timeout)
    }

    fn closed(self, end: ExitStatus) -> Result<RunOutput, GitError> {
        let label = &self.label;
        if let Some(signal) = &end.signal {
            if self.cause == Some(AbortCause::External) {
                return Err(self.aborted(AbortCause::External));
            }
            let suffix = if self.signal_kill_asserts_timeout {
                format!(" after {}ms timeout", self.timeout.as_millis())
            } else {
                String::new()
            };
            let message = format!("{label} killed by signal {signal}{suffix}");
            let end = ExitStatus { code: None, ..end };
            return Err(self.failure(message, end, self.cause == Some(AbortCause::Timeout)));
        }
        if end.code != Some(0) {
            let code = end
                .code
                .map_or_else(|| "null".to_owned(), |code| code.to_string());
            let detail = match js::trim(&self.stderr.text) {
                "" => js::trim(&self.stdout.text),
                stderr => stderr,
            };
            let message = format!("{label} exited with code {code}: {detail}");
            return Err(self.failure(message, end, false));
        }
        Ok(RunOutput {
            stdout: self.stdout.text,
            stderr: self.stderr.text,
        })
    }
}

async fn cancelled(signal: Option<&CancellationToken>) {
    match signal {
        Some(signal) => signal.cancelled().await,
        None => std::future::pending().await,
    }
}

impl Git {
    /// `spawnWithAbort(target, options)`. A line of the shell is ended with everything it started, and the
    /// answer waits for that. The limits hold for a call that is dropped too, as they do for a promise nobody
    /// waits for.
    pub async fn spawn_with_abort(
        &self,
        target: SpawnTarget<'_>,
        options: SpawnWithAbortOptions,
    ) -> Result<RunOutput, GitError> {
        if options
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(PlainError::new(format!("{} aborted before spawn", target.label)).into());
        }
        let parts = self.parts();
        let deadline = Instant::now() + options.timeout;
        let kills_tree = target.args.is_none();
        let launch = match target.args {
            Some(args) => ShellLaunch {
                file: target.command.to_owned(),
                args: args.to_vec(),
                shell: false,
            },
            None => (parts.resolve_shell_launch)(target.command),
        };
        let env = options.env.clone().unwrap_or_else(|| (parts.environment)());
        let spawn_options = SpawnOptions {
            cwd: Some(target.cwd.to_owned()),
            env: without_own_process_variables(&env),
            shell: launch.shell,
            detached: kills_tree && !self.platform().is_windows(),
            outlives_app: kills_tree,
            user_command: kills_tree,
            ..SpawnOptions::default()
        };
        let started = parts
            .off_main
            .spawn_off_main(&launch.file, &launch.args, &spawn_options);
        started.child.handle.end_stdin();
        let run = Run {
            label: target.label.to_owned(),
            signal_kill_asserts_timeout: target.signal_kill_asserts_timeout,
            timeout: options.timeout,
            cause: None,
            stdout: Captured::new(),
            stderr: Captured::new(),
        };
        let off_main = Arc::clone(&parts.off_main);
        joined(tokio::spawn(run.run_to_the_end(
            started, off_main, options, deadline, kills_tree,
        )))
        .await
    }
}

impl Run {
    async fn run_to_the_end(
        mut self,
        mut started: OffMainChild,
        off_main: Arc<OffMain>,
        options: SpawnWithAbortOptions,
        deadline: Instant,
        kills_tree: bool,
    ) -> Result<RunOutput, GitError> {
        let handle = Arc::clone(&started.child.handle);
        let is_hosted = started.stopper.is_hosted();
        let signal = options.signal.as_ref();
        let (keep, limit) = (options.keep_output, options.max_output_chars);
        // When a tree that was ended has to be over.
        let mut over_by: Option<Instant> = None;
        loop {
            let event = tokio::select! {
                biased;
                cause = async {
                    tokio::select! {
                        biased;
                        () = cancelled(signal) => AbortCause::External,
                        () = sleep_until(deadline) => AbortCause::Timeout,
                    }
                }, if self.cause.is_none() => {
                    self.cause = Some(cause);
                    if !kills_tree {
                        // Node stops listening for the abort once the program is gone, and `close` answers.
                        if !is_hosted && child_has_exited(&*handle) {
                            continue;
                        }
                        started.stopper.stop(if is_hosted { CliStopMode::Tree } else { CliStopMode::Process });
                        return Err(self.aborted(cause));
                    }
                    if !is_hosted && handle.pid().is_none() {
                        return Err(self.aborted(cause));
                    }
                    over_by = Some(Instant::now() + TREE_EXIT_WAIT);
                    started.stopper.stop(CliStopMode::TreeNow);
                    continue;
                }
                // Before the events, because a tree that never stops printing would hold it off.
                () = async {
                    match over_by {
                        Some(over_by) => sleep_until(over_by).await,
                        None => std::future::pending().await,
                    }
                } => None,
                event = started.child.events.recv() => event,
            };
            let killed_for = self.cause.filter(|_| over_by.is_some());
            match (event, killed_for) {
                (Some(ChildEvent::Stdout(chunk)), _) => self.stdout.append(&chunk, keep, limit),
                (Some(ChildEvent::Stderr(chunk)), _) => self.stderr.append(&chunk, keep, limit),
                (
                    Some(ChildEvent::Spawned | ChildEvent::StdinFailed(_) | ChildEvent::Exit(_)),
                    _,
                ) => {}
                (Some(ChildEvent::Failed(error)), _) => {
                    // The host is gone, and what it ran for the user is not.
                    if is_hosted
                        && kills_tree
                        && let Some(pid) = handle.pid()
                        && !child_has_exited(&*handle)
                    {
                        off_main.trees().kill_child_tree_by_pid(pid);
                    }
                    if let Some(cause) = killed_for.filter(|_| is_hosted) {
                        return Err(self.aborted(cause));
                    }
                    return Err(SpawnFailure {
                        message: error.message,
                        code: error.code,
                        exit_code: None,
                        signal: None,
                        timed_out: None,
                        captured: None,
                    }
                    .into());
                }
                (Some(ChildEvent::Close(_)) | None, Some(cause)) => return Err(self.aborted(cause)),
                (Some(ChildEvent::Close(end)), None) => return self.closed(end),
                (None, None) => return self.closed(ExitStatus::default()),
            }
        }
    }
}

/// The cases of `tests/unit/spawn-with-abort.test.ts` and `spawn-with-abort-off-main.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::git_spawn::{GitSpawnOptions, is_git_timeout_error};
    use crate::test_support::{Asked, FakeGit, fake_git, fake_git_on};
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{NodeError, Signal, SignalTarget};
    use tokio::task::JoinHandle;

    const SCRIPT: SpawnTarget<'static> = SpawnTarget {
        command: "npm install",
        args: None,
        cwd: "/mock/worktree",
        label: "init script",
        signal_kill_asserts_timeout: false,
    };

    type Outcome = Result<RunOutput, Box<SpawnFailure>>;

    fn told(result: Result<RunOutput, GitError>) -> Outcome {
        result.map_err(|error| Box::new(as_a::<SpawnFailure>(&error).unwrap().clone()))
    }

    /// Starts it, and waits until it runs.
    async fn start(
        fake: &FakeGit,
        target: SpawnTarget<'static>,
        options: SpawnWithAbortOptions,
    ) -> JoinHandle<Outcome> {
        let git = fake.git.clone();
        let running =
            tokio::spawn(async move { told(git.spawn_with_abort(target, options).await) });
        tokio::task::yield_now().await;
        running
    }

    fn within(seconds: u64) -> SpawnWithAbortOptions {
        SpawnWithAbortOptions::within(Duration::from_secs(seconds))
    }

    fn environment(entries: &[(&str, &str)]) -> Environment {
        entries
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    async fn settle() {
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn starts_git_with_its_arguments_folder_and_environment() {
        for hosted in [true, false] {
            let fake = fake_git();
            fake.host_children(hosted);
            fake.set_environment(&[
                ("PROBE", "inherited"),
                ("CHROME_CRASHPAD_PIPE_NAME", "pipe"),
            ]);
            let git = fake.git.clone();
            let running = tokio::spawn(async move {
                let options = GitSpawnOptions::within(Duration::from_secs(15));
                git.run_git_with_timeout("/mock/repo", &["fetch", "origin"], options)
                    .await
            });
            tokio::task::yield_now().await;
            let child = fake.processes.last();
            child.prints("fetched\n");
            child.complains("From origin\n");
            child.exits(0);
            let output = running.await.unwrap().unwrap();
            assert_eq!(
                (output.stdout.as_str(), output.stderr.as_str()),
                ("fetched\n", "From origin\n")
            );
            assert_eq!(fake.processes.lines(), ["git fetch origin"]);
            let options = &child.options;
            assert_eq!(options.cwd.as_deref(), Some("/mock/repo"));
            assert!(
                !options.shell
                    && !options.detached
                    && !options.outlives_app
                    && !options.user_command
            );
            assert_eq!(options.env, environment(&[("PROBE", "inherited")]));
            assert_eq!(child.asked(), [Asked::EndStdin]);
        }
    }

    #[tokio::test]
    async fn starts_a_script_through_the_shell_as_the_users_own() {
        for (platform, detached) in [(Platform::Windows, false), (Platform::Linux, true)] {
            let fake = fake_git_on(platform);
            let options = SpawnWithAbortOptions {
                env: Some(environment(&[
                    ("A", "yes"),
                    ("CHROME_CRASHPAD_PIPE_NAME", "pipe"),
                ])),
                ..within(60)
            };
            let running = start(&fake, SCRIPT, options).await;
            let child = fake.processes.last();
            child.exits(0);
            running.await.unwrap().unwrap();
            assert_eq!(fake.processes.lines(), ["npm install"]);
            let options = &child.options;
            assert!(options.shell && options.outlives_app && options.user_command);
            assert_eq!(options.detached, detached);
            assert_eq!(options.env, environment(&[("A", "yes")]));
        }
    }

    #[tokio::test]
    async fn starts_a_script_with_the_arguments_its_shell_takes() {
        let fake = fake_git();
        let target = SpawnTarget {
            command: "wsl npm install",
            ..SCRIPT
        };
        let running = start(&fake, target, within(60)).await;
        let child = fake.processes.last();
        child.exits(0);
        running.await.unwrap().unwrap();
        assert_eq!(fake.processes.lines(), ["wsl.exe -e npm install"]);
        assert!(!child.options.shell && child.options.outlives_app && child.options.user_command);
    }

    #[tokio::test]
    async fn says_how_a_run_failed_and_what_it_printed() {
        let fake = fake_git();
        let running = start(&fake, SCRIPT, within(60)).await;
        let child = fake.processes.last();
        child.prints("half\n");
        child.complains("npm ERR! code ENOENT\n");
        child.exits(2);
        let failure = running.await.unwrap().unwrap_err();
        assert_eq!(
            failure.to_string(),
            "init script exited with code 2: npm ERR! code ENOENT"
        );
        assert_eq!(
            (failure.exit_code, failure.timed_out),
            (Some(2), Some(false))
        );
        let failure = GitError::Spawn(failure);
        let captured = captured_output_of(&failure).unwrap();
        assert_eq!(
            (captured.exit_code, captured.stdout.as_str()),
            (Some(2), "half\n")
        );

        // Nothing on stderr, so stdout is the reason. And an end with neither a code nor a signal.
        let running = start(&fake, SCRIPT, within(60)).await;
        fake.processes.last().prints(" why \n");
        fake.processes.last().exits(1);
        assert_eq!(
            running.await.unwrap().unwrap_err().to_string(),
            "init script exited with code 1: why"
        );
        let running = start(&fake, SCRIPT, within(60)).await;
        fake.processes
            .last()
            .tell(ChildEvent::Close(ExitStatus::default()));
        let failure = running.await.unwrap().unwrap_err();
        assert_eq!(failure.to_string(), "init script exited with code null: ");
        assert_eq!(captured_output_of(&*failure), None);
    }

    #[tokio::test]
    async fn blames_the_time_limit_for_a_signal_only_when_told_to() {
        for (asserts, message) in [
            (false, "init script killed by signal SIGKILL"),
            (
                true,
                "init script killed by signal SIGKILL after 60000ms timeout",
            ),
        ] {
            let fake = fake_git();
            let target = SpawnTarget {
                signal_kill_asserts_timeout: asserts,
                ..SCRIPT
            };
            let running = start(&fake, target, within(60)).await;
            fake.processes.last().tell(ChildEvent::Close(ExitStatus {
                code: None,
                signal: Some("SIGKILL".to_owned()),
            }));
            let failure = running.await.unwrap().unwrap_err();
            assert_eq!(failure.to_string(), message);
            assert_eq!(failure.signal.as_deref(), Some("SIGKILL"));
            assert!(captured_output_of(&*failure).is_some());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ends_git_at_its_time_limit_without_waiting_for_it() {
        for (hosted, stop) in [
            (true, Asked::StopTree(CliStopMode::Tree)),
            (false, Asked::Kill(Signal::Terminate)),
        ] {
            let fake = fake_git();
            fake.host_children(hosted);
            let options = GitSpawnOptions::within(Duration::from_secs(1));
            let result = fake
                .git
                .run_git_with_timeout("/mock/repo", &["fetch", "origin"], options)
                .await;
            let error = result.unwrap_err();
            assert_eq!(
                error.to_string(),
                "git fetch origin aborted (timeout after 1000ms) (child process killed)"
            );
            assert!(is_git_timeout_error(&error));
            assert_eq!(captured_output_of(&error).unwrap().exit_code, None);
            assert_eq!(fake.processes.last().asked(), [Asked::EndStdin, stop]);
        }
    }

    #[tokio::test]
    async fn ends_git_when_it_is_called_off() {
        let fake = fake_git();
        let signal = CancellationToken::new();
        let args: &'static [String] = Vec::leak(vec!["fetch".to_owned()]);
        let target = SpawnTarget {
            command: "git",
            args: Some(args),
            label: "git fetch",
            ..SCRIPT
        };
        let options = SpawnWithAbortOptions {
            signal: Some(signal.clone()),
            ..within(15)
        };
        let running = start(&fake, target, options.clone()).await;
        signal.cancel();
        let failure = running.await.unwrap().unwrap_err();
        assert_eq!(
            failure.to_string(),
            "git fetch aborted (external abort) (child process killed)"
        );
        assert_eq!(failure.timed_out, Some(false));
        assert!(!is_git_timeout_error(&*failure) && captured_output_of(&*failure).is_none());

        let late = fake.git.spawn_with_abort(target, options).await;
        assert_eq!(
            late.unwrap_err().to_string(),
            "git fetch aborted before spawn"
        );
        assert_eq!(fake.processes.started().len(), 1);
    }

    #[tokio::test]
    async fn ends_a_script_with_all_it_started_and_waits_for_that() {
        // In the host, also before it said the script started.
        for pid in [Some(4242), None] {
            let fake = fake_git();
            fake.host_children(true);
            fake.processes.give_pid(pid);
            let signal = CancellationToken::new();
            let options = SpawnWithAbortOptions {
                signal: Some(signal.clone()),
                ..within(60)
            };
            let running = start(&fake, SCRIPT, options).await;
            signal.cancel();
            settle().await;
            let child = fake.processes.last();
            assert_eq!(
                child.asked(),
                [Asked::EndStdin, Asked::StopTree(CliStopMode::TreeNow)]
            );
            assert!(!running.is_finished());
            child.exits(1);
            assert_eq!(
                running.await.unwrap().unwrap_err().to_string(),
                "init script aborted (external abort) (child process killed)"
            );
        }
    }

    #[tokio::test]
    async fn ends_a_script_started_here_by_its_tree() {
        for (platform, exited, ended) in [
            (
                Platform::Windows,
                false,
                vec!["npm install", "taskkill /pid 4321 /T /F"],
            ),
            (Platform::Windows, true, vec!["npm install"]),
            (Platform::Linux, false, vec!["npm install"]),
        ] {
            let fake = fake_git_on(platform);
            let signal = CancellationToken::new();
            let options = SpawnWithAbortOptions {
                signal: Some(signal.clone()),
                ..within(60)
            };
            let running = start(&fake, SCRIPT, options).await;
            let child = fake.processes.last();
            let end = ExitStatus {
                code: Some(0),
                signal: None,
            };
            if exited {
                child.tell(ChildEvent::Exit(end.clone()));
            }
            signal.cancel();
            settle().await;
            assert_eq!(fake.processes.lines(), ended);
            if platform == Platform::Linux {
                assert_eq!(
                    fake.processes.signals(),
                    [(SignalTarget::Group(4321), Some(Signal::Kill))]
                );
            }
            child.tell(ChildEvent::Close(end));
            assert!(
                running
                    .await
                    .unwrap()
                    .unwrap_err()
                    .to_string()
                    .contains("external abort")
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stops_waiting_for_a_script_that_does_not_end() {
        let fake = fake_git();
        fake.host_children(true);
        let started = Instant::now();
        let failure = told(fake.git.spawn_with_abort(SCRIPT, within(1)).await).unwrap_err();
        assert_eq!(started.elapsed(), Duration::from_secs(1) + TREE_EXIT_WAIT);
        assert_eq!(
            failure.to_string(),
            "init script aborted (timeout after 1000ms) (child process killed)"
        );
        assert_eq!(failure.timed_out, Some(true));
    }

    #[tokio::test(start_paused = true)]
    async fn stops_waiting_for_a_script_that_never_stops_printing() {
        let fake = fake_git();
        fake.host_children(true);
        let running = start(&fake, SCRIPT, within(1)).await;
        let child = fake.processes.last();
        let printing = tokio::spawn(async move {
            loop {
                child.prints("more\n");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });
        let started = Instant::now();
        let failure = running.await.unwrap().unwrap_err();
        assert_eq!(started.elapsed(), Duration::from_secs(1) + TREE_EXIT_WAIT);
        assert!(
            captured_output_of(&*failure)
                .unwrap()
                .stdout
                .starts_with("more\n")
        );
        printing.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_its_limit_when_nobody_waits_for_it() {
        let fake = fake_git();
        fake.host_children(true);
        let running = start(&fake, SCRIPT, within(1)).await;
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(
            fake.processes.last().asked(),
            [Asked::EndStdin, Asked::StopTree(CliStopMode::TreeNow)]
        );
    }

    /// What it started can hold its output open after it is gone. Node ends nothing then.
    #[tokio::test]
    async fn waits_for_the_output_of_a_git_that_is_gone() {
        let signalled = ExitStatus {
            code: None,
            signal: Some("SIGKILL".to_owned()),
        };
        let done = ExitStatus {
            code: Some(0),
            signal: None,
        };
        for (end, told) in [
            (done, Ok("late")),
            (
                signalled,
                Err("git fetch aborted (external abort) (child process killed)"),
            ),
        ] {
            let fake = fake_git();
            let signal = CancellationToken::new();
            let args: &'static [String] = Vec::leak(vec!["fetch".to_owned()]);
            let target = SpawnTarget {
                command: "git",
                args: Some(args),
                label: "git fetch",
                ..SCRIPT
            };
            let options = SpawnWithAbortOptions {
                signal: Some(signal.clone()),
                ..within(60)
            };
            let running = start(&fake, target, options).await;
            let child = fake.processes.last();
            child.tell(ChildEvent::Exit(end.clone()));
            signal.cancel();
            settle().await;
            assert!(!running.is_finished());
            assert_eq!(child.asked(), [Asked::EndStdin]);
            child.prints("late");
            child.tell(ChildEvent::Close(end));
            let outcome = running.await.unwrap();
            let outcome = outcome
                .map(|output| output.stdout)
                .map_err(|error| error.to_string());
            assert_eq!(outcome.as_deref().map_err(String::as_str), told);
        }
    }

    #[tokio::test]
    async fn ends_what_a_script_left_when_its_host_is_lost() {
        for (hosted, pid, signals) in [
            (true, Some(4242), 1),
            (true, None, 0),
            (false, Some(4242), 0),
        ] {
            let fake = fake_git_on(Platform::Linux);
            fake.host_children(hosted);
            fake.processes.give_pid(pid);
            let running = start(&fake, SCRIPT, within(60)).await;
            fake.processes.last().tell(ChildEvent::Failed(NodeError {
                message: "spawn /bin/sh ENOENT".to_owned(),
                code: Some("ENOENT".to_owned()),
            }));
            let failure = running.await.unwrap().unwrap_err();
            assert_eq!(failure.to_string(), "spawn /bin/sh ENOENT");
            assert_eq!(failure.code.as_deref(), Some("ENOENT"));
            assert_eq!(fake.processes.signals().len(), signals);
        }
    }

    /// The host is lost while a script it was told to end still runs: the call was ended, not the host's fault.
    #[tokio::test]
    async fn says_a_script_was_called_off_when_its_host_is_lost_after_that() {
        let fake = fake_git_on(Platform::Linux);
        fake.host_children(true);
        let signal = CancellationToken::new();
        let options = SpawnWithAbortOptions {
            signal: Some(signal.clone()),
            ..within(60)
        };
        let running = start(&fake, SCRIPT, options).await;
        signal.cancel();
        settle().await;
        fake.processes.last().tell(ChildEvent::Failed(NodeError {
            message: "the host is gone".to_owned(),
            code: None,
        }));
        assert_eq!(
            running.await.unwrap().unwrap_err().to_string(),
            "init script aborted (external abort) (child process killed)"
        );
        assert_eq!(fake.processes.signals().len(), 1);
    }

    #[tokio::test]
    async fn waits_for_no_script_that_did_not_start() {
        let fake = fake_git();
        fake.processes.give_pid(None);
        let signal = CancellationToken::new();
        let options = SpawnWithAbortOptions {
            signal: Some(signal.clone()),
            ..within(60)
        };
        let running = start(&fake, SCRIPT, options).await;
        signal.cancel();
        settle().await;
        assert!(running.is_finished());
        assert_eq!(
            running.await.unwrap().unwrap_err().to_string(),
            "init script aborted (external abort) (child process killed)"
        );
        assert!(fake.processes.signals().is_empty());
    }

    #[tokio::test]
    async fn keeps_the_start_or_the_end_of_a_long_output() {
        for (keep, kept) in [(KeepOutput::Head, "aaaébb"), (KeepOutput::Tail, "dddde")] {
            let fake = fake_git();
            let options = SpawnWithAbortOptions {
                keep_output: keep,
                max_output_chars: 4,
                ..within(60)
            };
            let running = start(&fake, SCRIPT, options).await;
            let child = fake.processes.last();
            child.prints("aaa");
            // A character cut in two, which counts once it is whole.
            child.tell(ChildEvent::Stdout(vec![0xC3]));
            child.tell(ChildEvent::Stdout(vec![0xA9, b'b', b'b']));
            child.prints("ccdddd");
            child.prints("e");
            child.exits(0);
            let output = running.await.unwrap().unwrap();
            assert_eq!(output.stdout, kept);
        }
    }

    /// What it printed is all there is, so it counts as a run that ended with nothing to say of its end.
    #[tokio::test]
    async fn a_run_whose_end_is_never_told_ends_without_a_code() {
        let fake = fake_git();
        let running = start(&fake, SCRIPT, within(60)).await;
        let child = fake.processes.last();
        child.prints("half");
        child.falls_silent();
        let failure = running.await.unwrap().unwrap_err();
        assert_eq!((failure.exit_code, failure.signal), (None, None));
    }
}
