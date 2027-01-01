//! The runs of `claude-adapter.ts` that have no terminal: a title for a task, an answer to a question, and a chat that is
//! asked one question after the other. None of them may change a file, and none is kept as a conversation.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kangentic_agent_claude::Machine;
use kangentic_agent_common::agent::cli::cli_print::{
    CliPrintError, CliRuns, CliStart, RunCliPrintOptions,
};
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliRunError, CliTarget, CliTargets, RunVariables, cli_path_for_target,
    parse_wsl_cli_path,
};
use kangentic_agent_common::agent::prompt::answer_session::stdin_json_session::{
    StdinJsonSessionOptions, open_stdin_json_session,
};
use kangentic_agent_common::agent::prompt::answer_session::{self, AnswerSession};
use kangentic_agent_common::agent::prompt::auto_name::{
    SUMMARIZE_JSON_OUTPUT_BUDGET, build_summarize_prompt, run_cli_print_summarize,
};
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_launch::answer::*;
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, kangentic_mcp_server, start_run_mcp_relay,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::AgentCallUsage;
use serde_json::json;

use super::command_builder::claude_mcp_server_entry;
use super::subscription_fallback::run_with_subscription_fallback;
use crate::adapter::filled;
use crate::{blocking, going_on, json_object};

/// The one tool of the app a run may use without asking.
const ANSWER_RETRIEVAL_TOOL: &str = "mcp__kangentic__kangentic_search";

/// Names the app's MCP server and holds its token.
const MCP_CONFIG: &str = "mcp.json";

/// The app's MCP server, for a run that may search: `retrieval`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retrieval {
    pub url: String,
    pub token: String,
}

/// Is told what an agent does while it answers.
pub type OnAnswerEvent = Arc<dyn Fn(AnswerStreamEvent) + Send + Sync>;
/// Is told what a run cost.
pub type OnUsage = Arc<dyn Fn(AgentCallUsage) + Send + Sync>;

/// Answers the bridge of a run's MCP server, until it is dropped.
pub type RunRelay = Box<dyn Send>;
/// Starts a [`RunRelay`] for the folder of a run and its events file.
pub type StartRunRelay = Arc<dyn Fn(&str, &str) -> RunRelay + Send + Sync>;

/// `SummarizeOptions` and `AnswerFromContextOptions`, with the model. A title takes neither `retrieval` nor `on_event`.
#[derive(Clone, Default)]
pub struct ClaudeRunOptions {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub retrieval: Option<Retrieval>,
    /// The answer is streamed to it.
    pub on_event: Option<OnAnswerEvent>,
    pub on_usage: Option<OnUsage>,
    /// The variables of the account it runs on. A Claude in a distro does not get them.
    pub account_env: RunVariables,
    /// A folder of this run alone. Without one it makes its own, and removes it.
    pub run_directory: Option<String>,
}

impl fmt::Debug for ClaudeRunOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeRunOptions")
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish_non_exhaustive()
    }
}

/// `AnswerSessionInput`
#[derive(Debug, Clone, Default)]
pub struct AnswerSessionInput {
    pub cli_path: String,
    pub cwd: String,
    pub run_directory: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub retrieval: Option<Retrieval>,
    pub account_env: RunVariables,
}

/// Why a run gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum ClaudeRunError {
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    /// A file of the run could not be written.
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Run(#[from] CliPrintError),
}

/// Why a chat did not open.
#[derive(Debug, thiserror::Error)]
pub enum OpenSessionError {
    #[error("The WSL distro facts for {0} are not read yet")]
    FactsNotRead(String),
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Start(#[from] CliRunError),
}

/// `writeScopedMcpConfig(retrieval, directory, place)`: a file that names the app's server and no other.
///
/// # Errors
/// When it cannot be written.
pub fn write_scoped_mcp_config(
    machine: &Machine,
    retrieval: &Retrieval,
    directory: &str,
    place: Option<&CliPlace>,
) -> io::Result<(String, KangenticMcpServer)> {
    let path = machine.platform.join(&[directory, MCP_CONFIG]);
    let input = McpServerInput {
        url: &retrieval.url,
        token: &retrieval.token,
        place,
        directory,
    };
    let server = kangentic_mcp_server(&*machine.disk, machine.platform, input)?;
    let config = json!({ "mcpServers": { "kangentic": claude_mcp_server_entry(&server) } });
    machine
        .disk
        .write(&path, js::stringify_pretty(&config).as_bytes())?;
    Ok((path, server))
}

/// `writeAnswerSettings(directory)`: a run asks no second model, and does not read what Claude noted of the project.
///
/// # Errors
/// When it cannot be written.
pub fn write_answer_settings(machine: &Machine, directory: &str) -> io::Result<String> {
    let path = machine.platform.join(&[directory, "settings.json"]);
    let settings = json!({ "advisorModel": "", "autoMemoryEnabled": false });
    machine
        .disk
        .write(&path, js::stringify(&settings).as_bytes())?;
    Ok(path)
}

/// What the arguments of a run say.
#[derive(Debug, Clone)]
pub struct RunShape {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub retrieval: Option<Retrieval>,
    pub streaming: bool,
}

/// `answerArgs(input)`: the arguments of a run, and the server it may search with. It writes the files they name.
///
/// # Errors
/// When one of them cannot be written.
pub fn answer_args(
    machine: &Machine,
    directory: &str,
    shape: &RunShape,
    place: Option<&CliPlace>,
) -> io::Result<(Vec<String>, Option<KangenticMcpServer>)> {
    let for_cli = |path: String| match place {
        Some(_) => cli_path_for_target(&path, place, machine.platform),
        None => path,
    };
    let settings_path = for_cli(write_answer_settings(machine, directory)?);
    let mut args = [
        "--print",
        "--no-session-persistence",
        "--permission-prompts",
        "none",
        "--tools",
        "",
        "--strict-mcp-config",
        "--settings",
        &settings_path,
    ]
    .map(str::to_owned)
    .to_vec();
    let mut add = |more: &[&str]| args.extend(more.iter().map(|&argument| argument.to_owned()));
    let mut server = None;
    if let Some(retrieval) = &shape.retrieval {
        let (path, written) = write_scoped_mcp_config(machine, retrieval, directory, place)?;
        add(&[
            "--mcp-config",
            &for_cli(path),
            "--allowedTools",
            ANSWER_RETRIEVAL_TOOL,
        ]);
        server = Some(written);
    }
    if shape.streaming {
        add(&[
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
        ]);
    } else {
        add(&["--output-format", "json"]);
    }
    if let Some(model) = filled(shape.model.as_deref()) {
        add(&["--model", model]);
    }
    if let Some(effort) = filled(shape.effort.as_deref()) {
        add(&["--effort", effort]);
    }
    Ok((args, server))
}

/// `answerEnv(effort)` with the account's variables: at a low effort, which is also the standard, Claude does not think
/// before it answers.
#[must_use]
pub fn run_environment(
    effort: Option<&str>,
    account_env: &RunVariables,
    is_elsewhere: bool,
) -> RunVariables {
    let mut environment = RunVariables::new();
    if effort.is_none_or(|effort| effort == "low") {
        environment.insert("MAX_THINKING_TOKENS".to_owned(), Some("0".to_owned()));
    }
    if !is_elsewhere {
        environment.extend(account_env.clone());
    }
    environment
}

/// `makeStreamForwarder(onEvent)`: takes what a run prints as it comes, and tells what it means.
pub fn make_stream_forwarder(
    on_event: impl Fn(AnswerStreamEvent) + Send,
) -> impl FnMut(&str) + Send {
    let mut reducer = AnswerStreamReducer::default();
    let mut lines = StreamLines::default();
    move |chunk| {
        lines.push(chunk, |line| {
            reducer.read(line).into_iter().for_each(&on_event)
        })
    }
}

/// `isResultLine(line)`: the line that ends a turn.
#[must_use]
pub fn is_result_line(line: &str) -> bool {
    line.contains("\"result\"")
        && json_object(line)
            .is_some_and(|record| record.get("type").is_some_and(|kind| kind == "result"))
}

/// The runs of Claude without a terminal.
#[derive(Clone)]
pub struct ClaudeAnswers {
    machine: Machine,
    targets: Arc<CliTargets>,
    runs: Arc<CliRuns>,
    start_run_relay: StartRunRelay,
}

impl fmt::Debug for ClaudeAnswers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeAnswers")
            .finish_non_exhaustive()
    }
}

/// A run's folder. One the run made is removed with it. In one that was given, the file with the server's token is.
struct RunDirectory {
    machine: Machine,
    path: String,
    is_own: bool,
}

impl RunDirectory {
    fn open(machine: &Machine, given: Option<String>) -> io::Result<Self> {
        let is_own = given.is_none();
        let path = match given {
            Some(path) => path,
            None => {
                let prefix = [machine.temp_directory.as_str(), "kangentic-answer-"];
                let prefix = machine.platform.join(&prefix);
                machine.disk.create_temp_directory(&prefix)?
            }
        };
        Ok(Self {
            machine: machine.clone(),
            path,
            is_own,
        })
    }
}

impl Drop for RunDirectory {
    fn drop(&mut self) {
        let disk = &self.machine.disk;
        // Nobody is left to tell of a file that stays.
        let _ = if self.is_own {
            disk.remove_tree(&self.path)
        } else {
            disk.remove_file(&self.machine.platform.join(&[&self.path, MCP_CONFIG]))
        };
    }
}

impl ClaudeAnswers {
    #[must_use]
    pub const fn new(
        machine: Machine,
        targets: Arc<CliTargets>,
        runs: Arc<CliRuns>,
        start_run_relay: StartRunRelay,
    ) -> Self {
        Self {
            machine,
            targets,
            runs,
            start_run_relay,
        }
    }

    fn relay(&self, directory: &str, server: Option<&KangenticMcpServer>) -> Option<RunRelay> {
        let platform = self.machine.platform;
        start_run_mcp_relay(directory, platform, server, |directory, events_path| {
            (self.start_run_relay)(directory, events_path)
        })
    }

    /// `summarize(prompt, cliPath, cwd, options)`: a title for a text.
    ///
    /// # Errors
    /// When the run fails or says nothing.
    pub async fn summarize(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        options: ClaudeRunOptions,
    ) -> Result<String, ClaudeRunError> {
        let options = ClaudeRunOptions {
            retrieval: None,
            on_event: None,
            ..options
        };
        let prompt = build_summarize_prompt(prompt);
        self.run(prompt, cli_path, cwd, options, true).await
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`: the answer to a question that brings its own facts.
    ///
    /// # Errors
    /// When the run fails or says nothing.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        options: ClaudeRunOptions,
    ) -> Result<String, ClaudeRunError> {
        self.run(prompt.to_owned(), cli_path, cwd, options, false)
            .await
    }

    /// Claude goes on when the caller stops waiting, and so does all that is around its run: it still needs its files.
    async fn run(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        options: ClaudeRunOptions,
        is_title: bool,
    ) -> Result<String, ClaudeRunError> {
        let (answers, cli_path, cwd) = (self.clone(), cli_path.to_owned(), cwd.to_owned());
        going_on(async move {
            answers
                .run_to_its_end(prompt, &cli_path, &cwd, options, is_title)
                .await
        })
        .await
    }

    /// Runs Claude, and once more on the user's subscription when the key in the environment is refused. An answer that
    /// already shows is not started again.
    async fn run_to_its_end(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        options: ClaudeRunOptions,
        is_title: bool,
    ) -> Result<String, ClaudeRunError> {
        let target = self
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await?;
        let shape = RunShape {
            model: options.model,
            effort: options.effort,
            retrieval: options.retrieval,
            streaming: options.on_event.is_some(),
        };
        let env = run_environment(
            shape.effort.as_deref(),
            &options.account_env,
            target.is_some(),
        );
        let (machine, place) = (
            self.machine.clone(),
            target.as_ref().map(CliTarget::place).cloned(),
        );
        let prepare = move || {
            let directory = RunDirectory::open(&machine, options.run_directory)?;
            let written = answer_args(&machine, &directory.path, &shape, place.as_ref())?;
            Ok::<_, io::Error>((directory, written))
        };
        let (directory, (args, server)) = blocking(prepare).await?;
        let relay = self.relay(&directory.path, server.as_ref());
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            args,
            cwd: cwd.to_owned(),
            env,
            cli_target: target,
        };
        let has_shown = Arc::new(AtomicBool::new(false));
        let run = |without: Vec<String>| {
            let mut start = start.clone();
            start
                .env
                .extend(without.into_iter().map(|name| (name, None)));
            let on_usage = options.on_usage.clone();
            let report = move |usage| {
                if let Some(on_usage) = &on_usage {
                    on_usage(usage);
                }
            };
            let mut run = RunCliPrintOptions {
                start,
                prompt: prompt.clone(),
                ..RunCliPrintOptions::default()
            };
            if let Some(on_event) = options.on_event.clone() {
                let has_shown = Arc::clone(&has_shown);
                run.on_chunk = Some(Box::new(make_stream_forwarder(move |event| {
                    has_shown.store(true, Ordering::Relaxed);
                    on_event(event);
                })));
                run.extract_raw = Some(Box::new(move |stdout| {
                    Ok(extract_streamed_answer(stdout, report)?)
                }));
                run.output_budget = Some(ANSWER_STREAM_OUTPUT_BUDGET);
            } else {
                run.extract_raw = Some(Box::new(move |stdout| {
                    Ok(extract_json_result(stdout, report)?)
                }));
                run.output_budget = Some(ANSWER_JSON_OUTPUT_BUDGET);
            }
            if is_title {
                run.output_budget = Some(SUMMARIZE_JSON_OUTPUT_BUDGET);
            }
            let runs = Arc::clone(&self.runs);
            async move {
                if is_title {
                    run_cli_print_summarize(&runs, run).await
                } else {
                    run_cli_print_answer(&runs, run).await
                }
            }
        };
        let environment = (self.machine.environment)();
        let may_run_again = || !has_shown.load(Ordering::Relaxed);
        let answer = run_with_subscription_fallback(&environment, run, may_run_again).await;
        drop(relay);
        blocking(move || drop(directory)).await;
        Ok(answer?)
    }

    /// `openAnswerSession(input)`: a Claude that stays, and is asked one question after the other. It writes files, so it
    /// blocks. Has to be called inside a tokio runtime.
    ///
    /// # Errors
    /// When the files cannot be written or Claude does not start.
    pub fn open_session(
        &self,
        input: AnswerSessionInput,
    ) -> Result<Arc<dyn AnswerSession>, OpenSessionError> {
        let cli_path = input.cli_path;
        let target = self.targets.peek_cli_target(Some(&cli_path), true);
        if target.is_none() && parse_wsl_cli_path(Some(&cli_path), self.machine.platform).is_some()
        {
            return Err(OpenSessionError::FactsNotRead(cli_path));
        }
        let env = run_environment(
            input.effort.as_deref(),
            &input.account_env,
            target.is_some(),
        );
        let shape = RunShape {
            model: input.model,
            effort: input.effort,
            retrieval: input.retrieval,
            streaming: true,
        };
        let place = target.as_ref().map(CliTarget::place);
        let (mut args, server) = answer_args(&self.machine, &input.run_directory, &shape, place)?;
        args.extend(["--input-format", "stream-json"].map(str::to_owned));
        let relay = self.relay(&input.run_directory, server.as_ref());
        let options = StdinJsonSessionOptions {
            start: CliStart {
                cli_path,
                args,
                cwd: input.cwd,
                env,
                cli_target: target,
            },
            format_turn: Box::new(|prompt| {
                let content = json!([{ "type": "text", "text": prompt }]);
                js::stringify(
                    &json!({ "type": "user", "message": { "role": "user", "content": content } }),
                )
            }),
            create_reducer: Box::new(|| {
                let mut reducer = AnswerStreamReducer::default();
                Box::new(move |line| {
                    reducer
                        .read(line)
                        .into_iter()
                        .map(as_session_event)
                        .collect()
                })
            }),
            is_turn_end: Box::new(is_result_line),
            extract_answer: Box::new(|lines| {
                extract_streamed_answer(lines, |_| {}).map_err(|failure| failure.to_string())
            }),
            on_line: None,
            turn_timeout: Duration::from_millis(ANSWER_TIMEOUT_MS),
            turn_output_budget: ANSWER_STREAM_OUTPUT_BUDGET,
        };
        let session = open_stdin_json_session(&self.runs, options)?;
        if let Some(relay) = relay {
            let exited = session.exited();
            tokio::spawn(async move {
                exited.await;
                drop(relay);
            });
        }
        Ok(session)
    }
}

/// The same event, as the crate that keeps the sessions names it.
fn as_session_event(event: AnswerStreamEvent) -> answer_session::AnswerStreamEvent {
    match event {
        AnswerStreamEvent::Text { text } => answer_session::AnswerStreamEvent::Text { text },
        AnswerStreamEvent::Tool { name } => answer_session::AnswerStreamEvent::Tool { name },
    }
}
