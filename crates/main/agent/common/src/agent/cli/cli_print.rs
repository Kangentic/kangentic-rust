//! `cli-print.ts`: one-shot runs of an agent's CLI, and ending them.
//!
//! A run belongs to the chat it was started for. The original keeps that in an `AsyncLocalStorage`, and here
//! it is a tokio task-local, which a new task does not inherit: work that starts one passes it on with
//! [`in_current_chat`].

use std::error::Error;
use std::io;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, ready};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{escape_percent_for_cmd, quote_cmd_executable};
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::cli_target::{CliRunError, CliTarget, CliTargets, RunVariables, cli_path_for_target};
use crate::agent::lines_of;
use crate::files::Files;
use crate::process::{
    Child, ChildEvent, CliStopMode, ExitStatus, NodeError, SpawnOptions, code_of,
};
use crate::shared::child_env::child_process_env_over;
use crate::shared::child_tree_stop::child_has_exited;
use crate::text_decoder::Utf8Decoder;
use crate::utility_process::off_main_cli::{ChildStopper, OffMain, OffMainChild};
use crate::utility_process::off_main_pty::PtyError;
use crate::{Platform, blocking, lock};

const PROMPT_FILE_NAME: &str = "kangentic-prompt.md";
/// How long a CLI that was stopped has to end, so that the folder it ran in is free.
const EXIT_WAIT: Duration = Duration::from_secs(3);
const STDERR_EXCERPT_CHARS: usize = 240;

/// How the prompt reaches the CLI: `promptVia`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PromptVia {
    #[default]
    Stdin,
    /// As the last argument.
    Argument,
    /// In a file, whose path follows `flag`.
    File {
        /// `promptFileFlag`, which the original calls missing when it is empty.
        flag: String,
        /// `promptDirectory`. The folder of the run when it is missing.
        directory: Option<String>,
    },
}

/// What to start, and where.
#[derive(Debug, Clone, Default)]
pub struct CliStart {
    pub cli_path: String,
    pub args: Vec<String>,
    pub cwd: String,
    /// On top of this process's own.
    pub env: RunVariables,
    /// Where the CLI is, when that is not this computer.
    pub cli_target: Option<CliTarget>,
}

/// Takes the answer out of what the CLI printed, or says why there is none.
pub type ExtractRaw = Box<dyn FnOnce(&str) -> Result<String, Box<dyn Error + Send + Sync>> + Send>;
/// Turns the answer into what the caller gets. An empty one is a failure.
pub type ShapeOutput = Box<dyn FnOnce(&str) -> String + Send>;

/// Is given the text as it is printed.
pub type OnChunk = Box<dyn FnMut(&str) + Send>;

/// `RunCliPrintOptions`
#[derive(Default)]
pub struct RunCliPrintOptions {
    pub start: CliStart,
    pub prompt: String,
    pub prompt_via: PromptVia,
    pub extract_raw: Option<ExtractRaw>,
    pub on_chunk: Option<OnChunk>,
    pub timeout: Option<Duration>,
    /// How many bytes may be printed before the run is stopped.
    pub output_budget: Option<usize>,
    pub shape: Option<ShapeOutput>,
}

/// What `ShapedCliPrintOptions` asks of every run, for what a [`RunCliPrintOptions`] leaves out.
#[derive(Debug, Clone, Copy)]
pub struct CliPrintDefaults {
    pub timeout: Duration,
    pub output_budget: usize,
    pub shape: fn(&str) -> String,
}

/// Why agy printed no answer.
#[derive(Debug, thiserror::Error)]
pub enum PrintError {
    #[error(transparent)]
    Scratch(#[from] io::Error),
    #[error(transparent)]
    Target(#[from] CliRunError),
    #[error(transparent)]
    Terminal(#[from] PtyError),
    #[error("antigravity print run timed out")]
    TimedOut,
    #[error("antigravity print run produced no parseable response")]
    NoResponse,
}

/// Why a run gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum CliPrintError {
    #[error("promptVia \"file\" needs a promptFileFlag")]
    NoPromptFileFlag,
    #[error(transparent)]
    PromptFile(NodeError),
    #[error("the chat ended")]
    ChatEnded,
    #[error(transparent)]
    Target(#[from] CliRunError),
    /// It did not start, or the process it ran in was lost.
    #[error(transparent)]
    Failed(#[from] NodeError),
    #[error("the agent timed out")]
    TimedOut,
    #[error("the agent terminated before producing output")]
    Terminated,
    /// A run that a signal ended has no code, which the original prints as `null`.
    #[error("the agent exited {}{}", .code.map_or_else(|| "null".to_owned(), |code| code.to_string()), after_colon(.stderr))]
    Exited {
        code: Option<i64>,
        /// See [`stderr_excerpt`].
        stderr: String,
    },
    #[error("the agent produced empty output")]
    EmptyOutput,
    /// What [`RunCliPrintOptions::extract_raw`] said.
    #[error("{0}")]
    Extract(Box<dyn Error + Send + Sync>),
}

/// `: text`, or nothing for an empty one.
pub(in crate::agent) fn after_colon(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(": {text}")
    }
}

/// `parseJsonLine(rawLine)`: `None` for a line that holds no JSON object.
#[must_use]
pub fn parse_json_line(raw_line: &str) -> Option<Map<String, Value>> {
    let line = js::trim(raw_line);
    if !line.starts_with('{') {
        return None;
    }
    match crate::json::parse(line)? {
        Value::Object(record) => Some(record),
        _ => None,
    }
}

/// `pickStringField(record, key)`: `None` for one that is blank.
#[must_use]
pub fn pick_string_field<'record>(
    record: &'record Map<String, Value>,
    key: &str,
) -> Option<&'record str> {
    let value = record.get(key)?.as_str()?;
    (!js::trim(value).is_empty()).then_some(value)
}

/// `cliRunsThroughShell(cliPath)`: whether only `cmd.exe` can start it.
#[must_use]
pub fn cli_runs_through_shell(cli_path: &str, platform: Platform) -> bool {
    let ending = cli_path.rsplit_once('.').map_or("", |(_, ending)| ending);
    platform.is_windows()
        && (ending.eq_ignore_ascii_case("cmd") || ending.eq_ignore_ascii_case("bat"))
}

/// `stderrExcerpt(stderr)`: the last line that names an error, or else the last three.
#[must_use]
pub fn stderr_excerpt(stderr: &str) -> String {
    static NAMES_AN_ERROR: LazyLock<Regex> = LazyLock::new(|| {
        crate::pattern(
            "(?i-u:error|denied|unauthori[sz]ed|forbidden|not (?:found|available)|limit)",
        )
    });
    let lines: Vec<&str> = lines_of(stderr)
        .map(js::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let chosen = lines
        .iter()
        .rfind(|line| NAMES_AN_ERROR.is_match(line))
        .map_or_else(
            || lines[lines.len().saturating_sub(3)..].join(" "),
            |line| (*line).to_owned(),
        );
    if js::length(&chosen) > STDERR_EXCERPT_CHARS {
        format!("{}...", js::first_units(&chosen, STDERR_EXCERPT_CHARS - 3))
    } else {
        chosen
    }
}

/// `quoteForCmdShell(value)`: one argument on a line of `cmd.exe`.
#[must_use]
pub fn quote_for_cmd_shell(value: &str) -> String {
    static BEFORE_A_QUOTE: LazyLock<Regex> = LazyLock::new(|| crate::pattern(r#"(\\*)""#));
    let needs_quotes =
        |character: char| "\"&<>|^()%".contains(character) || js::is_space(character);
    if !value.is_empty() && !value.contains(needs_quotes) {
        return value.to_owned();
    }
    let mut escaped = BEFORE_A_QUOTE
        .replace_all(value, |found: &Captures<'_>| {
            format!("{0}{0}\"\"", &found[1])
        })
        .into_owned();
    let last_slashes = escaped.len() - escaped.trim_end_matches('\\').len();
    escaped.push_str(&"\\".repeat(last_slashes));
    format!("\"{}\"", escape_percent_for_cmd(&escaped))
}

/// The chat that work is done for.
#[derive(Clone)]
struct Chat {
    id: String,
    ended: Arc<dyn Fn() -> bool + Send + Sync>,
}

tokio::task_local! {
    static CHAT: Option<Chat>;
}

fn current_chat() -> Option<Chat> {
    CHAT.try_with(Clone::clone).ok().flatten()
}

/// `runCliForChat(chatId, work, ended)`: every CLI that `work` starts belongs to the chat, and none starts
/// once `ended` answers true.
pub async fn run_cli_for_chat<T>(
    chat_id: &str,
    ended: impl Fn() -> bool + Send + Sync + 'static,
    work: impl Future<Output = T>,
) -> T {
    let chat = Chat {
        id: chat_id.to_owned(),
        ended: Arc::new(ended),
    };
    CHAT.scope(Some(chat), work).await
}

/// `outsideChatRuns(work)`: what `work` starts belongs to no chat.
pub async fn outside_chat_runs<T>(work: impl Future<Output = T>) -> T {
    CHAT.scope(None, work).await
}

/// The work, for a task of its own, in the chat of this one.
pub fn in_current_chat<T>(work: impl Future<Output = T>) -> impl Future<Output = T> {
    CHAT.scope(current_chat(), work)
}

struct LiveRun {
    number: u64,
    /// None until the process has started. A stop then takes the run away: while its prompt file is written
    /// nothing starts any more, and a process that is just starting is stopped once it is there.
    stopper: Option<ChildStopper>,
    chat_id: Option<String>,
}

#[derive(Default)]
struct LiveRuns {
    runs: Vec<LiveRun>,
    started: u64,
    /// The number of the last run there was at a quit.
    last_at_quit: u64,
}

impl LiveRuns {
    /// Adds a run of the current chat, and gives its number.
    fn add(&mut self) -> u64 {
        self.started += 1;
        self.runs.push(LiveRun {
            number: self.started,
            stopper: None,
            chat_id: current_chat().map(|chat| chat.id),
        });
        self.started
    }

    /// The run, unless a stop took it away.
    fn get(&mut self, number: u64) -> Option<&mut LiveRun> {
        self.runs.iter_mut().find(|run| run.number == number)
    }

    fn forget(&mut self, number: u64) {
        self.runs.retain(|run| run.number != number);
    }

    /// Takes runs away, and gives what stops the ones that started.
    fn take(&mut self, is_taken: impl Fn(&LiveRun) -> bool) -> Vec<ChildStopper> {
        self.runs
            .extract_if(.., |run| is_taken(run))
            .filter_map(|run| run.stopper)
            .collect()
    }
}

/// The runs of agents' CLIs. The app has one.
///
/// Whatever starts or stops a run has to be called inside a tokio runtime.
pub struct CliRuns {
    off_main: Arc<OffMain>,
    targets: Arc<CliTargets>,
    files: Arc<dyn Files>,
    platform: Platform,
    live: Arc<Mutex<LiveRuns>>,
}

impl CliRuns {
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        targets: Arc<CliTargets>,
        files: Arc<dyn Files>,
        platform: Platform,
    ) -> Self {
        Self {
            off_main,
            targets,
            files,
            platform,
            live: Arc::default(),
        }
    }

    /// `runCliPrint(options)`: gives the CLI a prompt, and answers with what it prints.
    ///
    /// The run starts before this returns, so a stop right after it ends the run. It goes on when its caller
    /// stops waiting, as a promise does.
    pub fn run_cli_print(
        self: &Arc<Self>,
        options: RunCliPrintOptions,
        defaults: CliPrintDefaults,
    ) -> impl Future<Output = Result<String, CliPrintError>> + Send + 'static {
        let answer = tokio::spawn(in_current_chat(self.print(options, defaults)));
        async move {
            match answer.await {
                Ok(answer) => answer,
                // Only a runtime that is shutting down cancels it, and then nothing waits here for long.
                Err(error) if error.is_cancelled() => std::future::pending().await,
                Err(error) => std::panic::resume_unwind(error.into_panic()),
            }
        }
    }

    fn print(
        self: &Arc<Self>,
        mut options: RunCliPrintOptions,
        defaults: CliPrintDefaults,
    ) -> BoxFuture<'static, Result<String, CliPrintError>> {
        let prompt = std::mem::take(&mut options.prompt);
        let start = &mut options.start;
        let (flag, directory) = match &options.prompt_via {
            PromptVia::Stdin => return self.print_resolved(options, defaults, Some(prompt), None),
            PromptVia::Argument => {
                start.args.push(prompt);
                return self.print_resolved(options, defaults, None, None);
            }
            PromptVia::File { flag, directory } => (flag, directory),
        };
        if flag.is_empty() {
            return ready(Err(CliPrintError::NoPromptFileFlag)).boxed();
        }
        let directory = directory.as_ref().unwrap_or(&start.cwd);
        let path = self.platform.join(&[directory, PROMPT_FILE_NAME]);
        let place = start.cli_target.as_ref().map(CliTarget::place);
        let argument = cli_path_for_target(&path, place, self.platform);
        start.args.extend([flag.clone(), argument]);
        let number = lock(&self.live).add();
        let (files, written) = (Arc::clone(&self.files), path.clone());
        let written = blocking(move || {
            let result = files.write(&written, prompt.as_bytes());
            // The disk names the call and the path.
            result.map_err(|error| NodeError {
                message: error.to_string(),
                code: Some(code_of(&error).to_owned()),
            })
        });
        let runs = Arc::clone(self);
        let work = async move {
            let written = written.await;
            if let Err(error) = written {
                lock(&runs.live).forget(number);
                return Err(CliPrintError::PromptFile(error));
            }
            let goes_on = lock(&runs.live).get(number).is_some();
            let answer = if goes_on {
                runs.print_resolved(options, defaults, None, Some(number))
                    .await
            } else {
                // What a CLI answers that a signal ended before it printed anything.
                Err(CliPrintError::Exited {
                    code: None,
                    stderr: String::new(),
                })
            };
            // Windows refuses while a stopped CLI still holds the file. The next run writes over it, and
            // whoever owns the folder removes it.
            let _ = blocking(move || runs.files.remove_file(&path)).await;
            answer
        };
        work.boxed()
    }

    /// `number` is the run's, when it is among the live ones already.
    fn print_resolved(
        &self,
        options: RunCliPrintOptions,
        defaults: CliPrintDefaults,
        stdin: Option<String>,
        number: Option<u64>,
    ) -> BoxFuture<'static, Result<String, CliPrintError>> {
        let has_ended = || current_chat().is_some_and(|chat| (chat.ended)());
        let started = if has_ended() {
            Err(CliPrintError::ChatEnded)
        } else {
            self.start_run(&options.start, number).map_err(Into::into)
        };
        let run = match started {
            Ok(run) => run,
            Err(error) => {
                if let Some(number) = number {
                    lock(&self.live).forget(number);
                }
                return ready(Err(error)).boxed();
            }
        };
        // Another thread can end the chat while the run starts, and then stops only what it finds.
        if has_ended() {
            stop_cli(&run.stopper);
        }
        if let Some(prompt) = stdin {
            run.child.handle.write_stdin(prompt.as_bytes());
        }
        run.child.handle.end_stdin();
        answer_of(run, options, defaults).boxed()
    }

    /// `spawnCli(cliPath, args, cwd, env, cliTarget)`
    ///
    /// # Errors
    /// When the CLI's place starts nothing this way.
    pub fn spawn_cli(&self, start: &CliStart) -> Result<OffMainChild, CliRunError> {
        self.start_run(start, None)
    }

    fn start_run(
        &self,
        start: &CliStart,
        number: Option<u64>,
    ) -> Result<OffMainChild, CliRunError> {
        let CliStart {
            cli_path,
            args,
            env,
            ..
        } = start;
        let own = self.targets.environment();
        let (command, args, shell, env) = if let Some(target) = &start.cli_target {
            let invocation = self.targets.cli_invocation_for_target(target, args, env)?;
            let overrides = invocation.env.iter();
            let overrides = overrides.map(|(name, value)| (name.as_str(), Some(value.as_str())));
            let env = child_process_env_over(&own, overrides);
            (invocation.file, invocation.args, false, env)
        } else {
            let overrides = env.iter();
            let overrides = overrides.map(|(name, value)| (name.as_str(), value.as_deref()));
            let env = child_process_env_over(&own, overrides);
            if cli_runs_through_shell(cli_path, self.platform) {
                let quoted: Vec<String> = args
                    .iter()
                    .map(|value| quote_for_cmd_shell(value))
                    .collect();
                let line = format!("{} {}", quote_cmd_executable(cli_path), quoted.join(" "));
                (line, Vec::new(), true, env)
            } else {
                (cli_path.clone(), args.clone(), false, env)
            }
        };
        let options = SpawnOptions {
            cwd: Some(start.cwd.clone()),
            env,
            shell,
            detached: !self.platform.is_windows(),
            ..SpawnOptions::default()
        };
        // Before the start, so a stop on another thread cannot miss a process that is just starting.
        let number = number.unwrap_or_else(|| lock(&self.live).add());
        let run = self.off_main.spawn_off_main(&command, &args, &options);
        Ok(self.follow(run, number))
    }

    /// Keeps the run among the live ones until it ends, or stops it when a stop came during its start.
    fn follow(&self, run: OffMainChild, number: u64) -> OffMainChild {
        let (is_live, is_quit) = {
            let mut live = lock(&self.live);
            let entry = live.get(number);
            let is_live = entry.is_some();
            if let Some(entry) = entry {
                entry.stopper = Some(run.stopper.clone());
            }
            (is_live, number <= live.last_at_quit)
        };
        if !is_live && is_quit {
            self.stop_at_quit(&run.stopper);
        } else if !is_live {
            stop_cli(&run.stopper);
        }
        let live = Arc::clone(&self.live);
        let forget = move || {
            lock(&live).forget(number);
        };
        let mut told = run.child.events;
        let (events, receiver) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(event) = told.recv().await {
                if matches!(event, ChildEvent::Exit(_) | ChildEvent::Failed(_)) {
                    forget();
                }
                // Nobody listens to a cleanup.
                let _ = events.send(event);
            }
            forget();
        });
        OffMainChild {
            child: Child {
                handle: run.child.handle,
                events: receiver,
            },
            stopper: run.stopper,
        }
    }

    /// `startCliCleanup(cliPath, args, cwd, env, cliTarget)`: a run nobody waits for, which outlives the chat.
    ///
    /// # Errors
    /// See [`Self::spawn_cli`].
    pub fn start_cli_cleanup(&self, start: &CliStart) -> Result<(), CliRunError> {
        let run = CHAT.sync_scope(None, || self.spawn_cli(start))?;
        run.child.handle.end_stdin();
        Ok(())
    }

    /// `stopAllCliRuns()`, at a quit.
    pub fn stop_all_cli_runs(&self) {
        let runs = {
            let mut live = lock(&self.live);
            live.last_at_quit = live.started;
            live.take(|_| true)
        };
        for run in runs {
            self.stop_at_quit(&run);
        }
    }

    fn stop_at_quit(&self, run: &ChildStopper) {
        stop_cli(run);
        // The host may be gone before it reads the stop.
        if let Some(pid) = run.handle().pid().filter(|_| run.is_hosted()) {
            self.off_main.trees().kill_child_tree_by_pid(pid);
        }
    }

    /// `stopCliRunsForChat(chatId)`
    pub fn stop_cli_runs_for_chat(&self, chat_id: &str) {
        let runs = lock(&self.live).take(|run| run.chat_id.as_deref() == Some(chat_id));
        for run in runs {
            stop_cli(&run);
        }
    }
}

/// `stopCli(child)`: ends a run with everything it started. Has to be called inside a tokio runtime.
pub fn stop_cli(run: &ChildStopper) {
    if !child_has_exited(&**run.handle()) {
        run.stop(CliStopMode::Tree);
    }
}

/// Waits for the run, and makes its answer of what it printed.
async fn answer_of(
    run: OffMainChild,
    options: RunCliPrintOptions,
    defaults: CliPrintDefaults,
) -> Result<String, CliPrintError> {
    let timeout = options.timeout.unwrap_or(defaults.timeout);
    let budget = options.output_budget.unwrap_or(defaults.output_budget);
    let printed = read_run(run, timeout, budget, options.on_chunk).await?;
    let stdout = String::from_utf8_lossy(&printed.stdout).into_owned();
    let candidate = match options.extract_raw {
        Some(extract) => extract(&stdout).map_err(CliPrintError::Extract)?,
        None => stdout,
    };
    let shaped = match options.shape {
        Some(shape) => shape(&candidate),
        None => (defaults.shape)(&candidate),
    };
    if !shaped.is_empty() {
        Ok(shaped)
    } else if printed.is_partial {
        Err(CliPrintError::Terminated)
    } else if printed.code != Some(0) {
        Err(CliPrintError::Exited {
            code: printed.code,
            stderr: stderr_excerpt(&String::from_utf8_lossy(&printed.stderr)),
        })
    } else {
        Err(CliPrintError::EmptyOutput)
    }
}

/// What a run printed until it ended.
struct Printed {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    code: Option<i64>,
    /// It was stopped, because it printed too much.
    is_partial: bool,
}

async fn read_run(
    mut run: OffMainChild,
    timeout: Duration,
    budget: usize,
    mut on_chunk: Option<OnChunk>,
) -> Result<Printed, CliPrintError> {
    let mut printed = Printed {
        stdout: Vec::new(),
        stderr: Vec::new(),
        code: None,
        is_partial: false,
    };
    let mut decoder = Utf8Decoder::new();
    let mut size: usize = 0;
    let mut timed_out = false;
    let mut deadline = Instant::now() + timeout;
    loop {
        let event = tokio::select! {
            biased;
            () = tokio::time::sleep_until(deadline) => {
                if timed_out {
                    return Err(CliPrintError::TimedOut);
                }
                timed_out = true;
                printed.is_partial = true;
                stop_cli(&run.stopper);
                deadline = Instant::now() + EXIT_WAIT;
                continue;
            }
            event = run.child.events.recv() => event,
        };
        match event {
            Some(ChildEvent::Stdout(chunk)) => {
                size += chunk.len();
                if size > budget {
                    if !printed.is_partial {
                        stop_cli(&run.stopper);
                    }
                    printed.is_partial = true;
                    continue;
                }
                if let Some(on_chunk) = &mut on_chunk {
                    let text = decoder.write(&chunk);
                    if !text.is_empty() {
                        on_chunk(&text);
                    }
                }
                printed.stdout.extend(chunk);
            }
            Some(ChildEvent::Stderr(chunk)) => printed.stderr.extend(chunk),
            Some(ChildEvent::Failed(error)) => return Err(error.into()),
            Some(ChildEvent::Close(_)) if timed_out => return Err(CliPrintError::TimedOut),
            Some(ChildEvent::Close(ExitStatus { code, .. })) => {
                printed.code = code;
                return Ok(printed);
            }
            // Nobody is left to say how it ended, and what it printed may be cut off.
            None => return Err(CliPrintError::TimedOut),
            Some(ChildEvent::Spawned | ChildEvent::StdinFailed(_) | ChildEvent::Exit(_)) => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
