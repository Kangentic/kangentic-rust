//! `adapters/run-script/`: runs a script of the user's in the task's folder, here or on the project's host.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use futures_util::future::{Either, LocalBoxFuture, select};
use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::process::{ChildEvent, ChildStdio, CliStopMode, SpawnOptions};
use kangentic_agent_common::shared::child_env::child_process_env;
use kangentic_agent_common::shared::child_tree_stop::child_has_exited;
use kangentic_agent_common::utility_process::off_main_cli::{ChildStopper, OffMain};
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_pty_lifecycle::spawn::script_invocation::{
    ScriptInvocation, resolve_script_invocation,
};
use kangentic_pty_lifecycle::spawn::shell_launch::{ShellLaunchTarget, resolve_shell_launch};
use kangentic_remote_hosts::files::host_script::{HostScriptResult, HostScriptRun};
use kangentic_shared_content::automations::manifest::DEFAULT_SCRIPT_TIMEOUT_MINUTES;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationConfig, AutomationType};
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use crate::adapters::adapter::{AutomationAdapter, AutomationOutcome, Call, RunContext};
use crate::app::Failure;
use crate::runner::errors::AutomationError;
use crate::runner::started::{Started, timer_delay};

/// `findExecutableSpawnHelper()`
pub type FindSpawnHelper = Rc<dyn Fn() -> Option<String>>;

#[derive(Clone)]
pub struct RunScriptAdapter {
    pub find_helper: FindSpawnHelper,
    pub off_main: Arc<OffMain>,
    pub platform: Platform,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

impl AutomationAdapter for RunScriptAdapter {
    fn id(&self) -> AutomationType {
        AutomationType::RunScript
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        let adapter = self.clone();
        Box::pin(async move {
            let script = js::trim(config.script.as_deref().unwrap_or_default());
            if script.is_empty() {
                return Ok(AutomationOutcome::new("No script to run."));
            }
            let timeout_ms = timeout_of(&config);
            if let Some(run) = context.group.run_on_host.clone() {
                return adapter
                    .run_on_host(&run, script, &context, timeout_ms)
                    .await;
            }
            let shell = (context.group.shell)(()).await?;
            let invocation = resolve_script_invocation(&shell, script);
            let exit_code = adapter
                .run_to_completion(invocation, &context, timeout_ms)
                .await?;
            if exit_code != 0 {
                return Err(exited_with(&exit_code.to_string()));
            }
            Ok(AutomationOutcome::new("exit 0"))
        })
    }
}

fn exited_with(code: &str) -> Failure {
    AutomationError::Permanent(format!("Script exited with code {code}.")).into()
}

fn timed_out(timeout_ms: f64) -> Failure {
    // Kept from the original: a limit under half a minute says "0 min".
    let minutes = js::round(timeout_ms / 60_000.0);
    AutomationError::Timeout(format!(
        "Script did not finish within {minutes} min and was stopped."
    ))
    .into()
}

fn timeout_of(config: &AutomationConfig) -> f64 {
    let minutes = config.timeout_minutes.map(|minutes| minutes.get());
    let minutes = minutes.filter(|minutes| minutes.is_finite() && *minutes > 0.0);
    minutes.map_or_else(
        || f64::from(DEFAULT_SCRIPT_TIMEOUT_MINUTES),
        |minutes| minutes.min(120.0),
    ) * 60_000.0
}

/// Every value of the task as a variable, so that no value is part of the script's own text.
fn script_environment(variables: &TemplateVars) -> IndexMap<String, String> {
    let variables = variables.iter();
    variables
        .map(|(name, value)| {
            (
                format!("KANGENTIC_{}", screaming_snake_case(name)),
                value.clone(),
            )
        })
        .collect()
}

fn screaming_snake_case(name: &str) -> String {
    static HUMPS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("([a-z0-9])([A-Z])", "g"));
    static OTHERS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("[^A-Za-z0-9]+", "g"));
    let parted = HUMPS.replace_all_with(name, |found| format!("{}_{}", &found[1], &found[2]));
    OTHERS
        .replace_all_with(&parted, |_| "_".to_owned())
        .to_uppercase()
}

type Finish = Rc<RefCell<Option<oneshot::Sender<Result<i64, Failure>>>>>;

/// Hears the child until it closes or fails. `None` when its events ended without either.
async fn watch(
    mut events: UnboundedReceiver<ChildEvent>,
    stopper: Rc<ChildStopper>,
    off_main: Arc<OffMain>,
) -> Option<Result<i64, Failure>> {
    while let Some(event) = events.recv().await {
        match event {
            ChildEvent::Failed(error) => {
                let handle = stopper.handle();
                let lost = handle
                    .pid()
                    .filter(|_| stopper.is_hosted() && !child_has_exited(&**handle));
                let Some(pid) = lost else {
                    return Some(Err(error.into()));
                };
                off_main.trees().kill_child_tree_by_pid(pid);
                let reason = "The script was stopped: the process running it ended unexpectedly.";
                return Some(Err(AutomationError::Permanent(reason.to_owned()).into()));
            }
            ChildEvent::Close(status) => {
                return Some(Ok(status
                    .code
                    .unwrap_or_else(|| i64::from(status.signal.is_some()))));
            }
            _ => {}
        }
    }
    None
}

/// Ends the wait, unless something ended it before.
fn finish(wait: &Finish, result: Result<i64, Failure>) {
    if let Some(wait) = wait.borrow_mut().take() {
        // The wait itself may be over, when the runner was dropped.
        let _ = wait.send(result);
    }
}

impl RunScriptAdapter {
    /// A superseded move ends the wait. The script goes on, on the host.
    async fn run_on_host(
        &self,
        run: &Call<HostScriptRun, HostScriptResult>,
        script: &str,
        context: &RunContext,
        timeout_ms: f64,
    ) -> Result<AutomationOutcome, Failure> {
        let run = run(HostScriptRun {
            script: script.to_owned(),
            environment: script_environment(&context.group.template_vars),
            timeout_ms,
        });
        let started = Started::new(&*self.background, run);
        let Some(result) = started.until_aborted(&context.signal).await else {
            return Err(AutomationError::Superseded.into());
        };
        let HostScriptResult {
            result,
            omitted_variables,
        } = result?;
        if let Some(error) = result.error.filter(|error| !error.is_empty()) {
            return Err(AutomationError::Other(error).into());
        }
        if result.timed_out {
            return Err(timed_out(timeout_ms));
        }
        if result.code != Some(0) {
            let code = result.code.map(|code| code.to_string());
            return Err(exited_with(code.as_deref().unwrap_or("null")));
        }
        let mut detail = "exit 0 on the host".to_owned();
        if !omitted_variables.is_empty() {
            let omitted = omitted_variables.join(", ");
            detail += &format!(" (too long to pass to the host: {omitted})");
        }
        Ok(AutomationOutcome { detail })
    }

    async fn run_to_completion(
        &self,
        invocation: ScriptInvocation,
        context: &RunContext,
        timeout_ms: f64,
    ) -> Result<i64, Failure> {
        if context.signal.is_aborted() {
            return Err(AutomationError::Superseded.into());
        }
        let program = ShellLaunchTarget::Program {
            file: &invocation.shell.exe,
            args: &invocation.shell.args,
        };
        let launch = resolve_shell_launch(program, self.platform, || (self.find_helper)());
        let variables = script_environment(&context.group.template_vars);
        let variables = variables
            .iter()
            .map(|(name, value)| (name.as_str(), Some(value.as_str())));
        let options = SpawnOptions {
            cwd: Some(context.group.cwd.clone()),
            env: child_process_env(variables),
            stdio: ChildStdio::Ignore,
            detached: !self.platform.is_windows(),
            outlives_app: true,
            user_command: true,
            windows_verbatim_arguments: invocation.windows_verbatim_arguments,
            ..SpawnOptions::default()
        };
        let run = self
            .off_main
            .spawn_off_main(&launch.file, &launch.args, &options);
        let (stopper, events) = (Rc::new(run.stopper), run.child.events);
        let (sender, end) = oneshot::channel();
        let wait: Finish = Rc::new(RefCell::new(Some(sender)));
        let stop = |error: Failure| {
            let (stopper, wait) = (stopper.clone(), wait.clone());
            move || {
                if wait.borrow().is_some() {
                    stopper.stop(CliStopMode::TreeNow);
                }
                finish(&wait, Err(error));
            }
        };
        let _listener = context
            .signal
            .on_abort(stop(AutomationError::Superseded.into()));
        let timer = self
            .timers
            .after(timer_delay(timeout_ms), stop(timed_out(timeout_ms)));
        let watching = Box::pin(watch(events, stopper.clone(), self.off_main.clone()));
        let result = match select(end, watching).await {
            Either::Left((ended, watching)) => {
                // The host can still fail before the child is gone, and its tree is ended by its pid then.
                self.background
                    .spawn(Box::pin(async move { drop(watching.await) }));
                ended
            }
            Either::Right((Some(result), _)) => Ok(result),
            // A child always closes. One whose events end without it waits for the time limit.
            Either::Right((None, end)) => end.await,
        };
        // The listener and the timer hold the other end for as long as this waits.
        let result = result.unwrap_or_else(|_| Err(AutomationError::Superseded.into()));
        wait.borrow_mut().take();
        self.timers.clear(timer);
        result
    }
}

impl std::fmt::Debug for RunScriptAdapter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RunScriptAdapter")
            .finish_non_exhaustive()
    }
}
