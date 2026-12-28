//! Runs `wsl.exe`, for the clean-up inside a WSL distro.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_pty_output::process_tag::tag::TASK_PROCESS_TAG_ENV;
use kangentic_pty_output::process_tag::wsl::{WSL_ENVIRONMENT, WSL_PROGRAM, Wsl};
use tokio::runtime::Handle;

/// [`Wsl`] of the app, over its one [`OffMain`]. It waits, so only a thread that may wait can use it, as the
/// one of [`super::OffMainDistroReaper`] is.
pub struct WslPrograms {
    off_main: Arc<OffMain>,
    environment: Arc<dyn Fn() -> Environment + Send + Sync>,
    runtime: Handle,
    since: Instant,
}

impl WslPrograms {
    /// `environment` is the app's own.
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        environment: Arc<dyn Fn() -> Environment + Send + Sync>,
        runtime: Handle,
    ) -> Self {
        Self {
            off_main,
            environment,
            runtime,
            since: Instant::now(),
        }
    }
}

impl Wsl for WslPrograms {
    fn run(&self, arguments: &[&str], timeout_ms: i64) -> Result<String, String> {
        let (name, value) = WSL_ENVIRONMENT;
        // The app itself can run in a task's terminal. With its tag, the script would find itself.
        let overrides = [(name, Some(value)), (TASK_PROCESS_TAG_ENV, None)];
        let options = ExecOptions {
            env: Some(child_process_env_over(&(self.environment)(), overrides)),
            timeout: Some(Duration::from_millis(timeout_ms.unsigned_abs())),
            windows_hide: true,
            ..ExecOptions::default()
        };
        let arguments: Vec<String> = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect();
        let ran = self
            .off_main
            .exec_file_async(WSL_PROGRAM, &arguments, options);
        let output = self
            .runtime
            .block_on(ran)
            .map_err(|error| error.to_string())?;
        Ok(output.stdout)
    }

    fn now_ms(&self) -> i64 {
        i64::try_from(self.since.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::Mutex;

    use futures_util::FutureExt;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_agent_common::utility_process::off_main_exec::{
        ExecCommand, ExecError, ExecOutput, HostExecRequest,
    };
    use kangentic_pty_lifecycle::main_thread::{MainThread, TokioTasks};
    use kangentic_pty_output::process_tag::tag::WslShellSpec;
    use kangentic_pty_output::process_tag::wsl::{WslReap, WslReapError, WslReapTask};
    use tokio::task::LocalSet;

    use super::*;
    use crate::manager::{DistroReaper, OffMainDistroReaper};
    use crate::testing::FakeMain;

    const KEPT: &str = "00000001-0000-0000-0000-000000000000";
    const BUSY: &str = "00000002-0000-0000-0000-000000000000";

    /// A computer that starts nothing: every run goes to the host that the test plays.
    struct NoProcesses;

    impl Processes for NoProcesses {
        fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
            panic!("{command} was started here")
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            panic!("a process was signaled")
        }
    }

    type Answers = VecDeque<Result<&'static str, &'static str>>;

    /// Reaps two tasks on a second thread. Gives what came of it, what was run, and which tasks were asked for.
    fn reap(answers: Answers) -> (WslReap, Vec<HostExecRequest>, Vec<String>) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (requests, answers) = (Arc::new(Mutex::new(Vec::new())), Mutex::new(answers));
        let off_main = OffMain::new(Arc::new(NoProcesses), Platform::Windows, None);
        let heard = requests.clone();
        off_main.set_executor(Some(Arc::new(move |request, _| {
            heard.lock().unwrap().push(request);
            let answer = answers.lock().unwrap().pop_front().unwrap();
            let output = answer.map(|stdout| ExecOutput {
                stdout: stdout.to_owned(),
                stderr: String::new(),
            });
            std::future::ready(output.map_err(|error| ExecError::Other(error.to_owned()))).boxed()
        })));
        let environment = || {
            let variables = [
                ("PATH", "C:\\bin"),
                (TASK_PROCESS_TAG_ENV, "a-task"),
                ("CHROME_CRASHPAD_PIPE_NAME", "pipe"),
            ];
            let owned = variables.map(|(name, value)| (name.to_owned(), value.to_owned()));
            owned.into_iter().collect()
        };
        let reaper = OffMainDistroReaper {
            main: MainThread {
                tasks: Rc::new(TokioTasks),
                ..FakeMain::new().main()
            },
            wsl: Arc::new(WslPrograms::new(
                Arc::new(off_main),
                Arc::new(environment),
                runtime.handle().clone(),
            )),
        };
        let asked = Rc::new(RefCell::new(Vec::new()));
        let hears = asked.clone();
        let keep = Rc::new(move |task_id: &str| {
            hears.borrow_mut().push(task_id.to_owned());
            task_id == KEPT
        });
        let spec = WslShellSpec {
            distro: Some("Ubuntu".to_owned()),
        };
        let tasks = [KEPT, BUSY].map(|task_id| WslReapTask {
            task_id: task_id.to_owned(),
            directories: vec!["C:\\project".to_owned()],
        });
        // The second thread starts within the call, which needs the runtime.
        let reaping = async { reaper.reap(spec, tasks.into(), keep).await };
        let reaped = LocalSet::new().block_on(&runtime, reaping);
        let requests = std::mem::take(&mut *requests.lock().unwrap());
        (reaped, requests, asked.take())
    }

    // runs-here: the host that would start wsl.exe is played, and nothing else can start a program.
    #[test]
    fn a_reap_on_another_thread_asks_this_one_about_each_task() {
        let (reaped, requests, asked) = reap([Ok("Ubuntu\r\n"), Ok("12 13\n")].into());
        assert_eq!((reaped.killed_pids, reaped.failure), (vec![12, 13], None));
        assert_eq!(asked, [KEPT, BUSY]);
        let ExecCommand::File { file, args } = &requests[1].command else {
            panic!("a command line was run");
        };
        assert_eq!(file, "wsl.exe");
        assert_eq!(args[args.len() - 3..], [KEPT, "1", "C:\\project"]);
    }

    // runs-here: the host that would start wsl.exe is played, and nothing else can start a program.
    #[test]
    fn wsl_runs_with_no_task_tag_and_no_window() {
        let (_, requests, _) = reap([Ok("Ubuntu\r\n"), Ok("")].into());
        let expected = |milliseconds| ExecOptions {
            env: Some(
                [("PATH", "C:\\bin"), ("WSL_UTF8", "1")]
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .into(),
            ),
            timeout: Some(Duration::from_millis(milliseconds)),
            windows_hide: true,
            ..ExecOptions::default()
        };
        let options: Vec<_> = requests
            .into_iter()
            .map(|request| request.options)
            .collect();
        assert_eq!(options, [expected(5_000), expected(10_000)]);
    }

    // runs-here: the host that would start wsl.exe is played, and nothing else can start a program.
    #[test]
    fn a_failed_run_ends_the_reap() {
        let (reaped, requests, asked) = reap([Err("no distro")].into());
        let failure = Some(WslReapError::Run("no distro".to_owned()));
        assert_eq!((reaped.killed_pids, reaped.failure), (Vec::new(), failure));
        assert_eq!((requests.len(), asked.len()), (1, 0));
    }
}
