//! `print-runner.ts`: one question to agy in a terminal nobody sees, because `agy -p` prints nothing without one.

use std::io;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::agent::cli_target::{CliRunError, RunVariables};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::child_process_env_over;
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, PtyArguments, PtyError, PtyEvent,
};
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::AgentCallUsage;
use serde_json::Value;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout_at};

use super::answer::{remove_conversation, usage_of};
use super::data_paths::AntigravityData;
use super::trust::AntigravityTrust;
use crate::js;
use crate::spawn::{AdapterServices, AgentRunError, OnUsage};

const PRINT_TIMEOUT: Duration = Duration::from_secs(25);
/// The end of the output can come after the program's own end.
const AFTER_EXIT: Duration = Duration::from_millis(100);
/// In UTF-16 units, where the original's name says bytes.
const OUTPUT_CAP: usize = 64 * 1024;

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

/// `AntigravityPrintResult`
#[derive(Debug, Clone, PartialEq)]
pub struct PrintResult {
    pub response: String,
    pub conversation_id: Option<String>,
    pub usage: Option<AgentCallUsage>,
}

/// `extractPrintResult(rawOutput)`: the last JSON object with an answer in what a terminal showed.
#[must_use]
pub fn extract_print_result(raw_output: &str) -> Option<PrintResult> {
    static OBJECT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\{[\s\S]*?\}(?=\s*$|\s*\{)", "g"));
    let cleaned = strip_ansi_control_codes(raw_output);
    let mut candidates = OBJECT.all(&cleaned);
    let braces = cleaned.find('{').zip(cleaned.rfind('}'));
    candidates.extend(
        braces
            .filter(|(first, last)| last > first)
            .map(|(first, last)| &cleaned[first..=last]),
    );
    candidates.into_iter().rev().find_map(|candidate| {
        let parsed = js::parse_object(candidate)?;
        let text = |name: &str| parsed.get(name).and_then(Value::as_str).map(str::to_owned);
        Some(PrintResult {
            response: text("response")?,
            conversation_id: text("conversation_id"),
            usage: usage_of(parsed.get("usage")),
        })
    })
}

/// `runAntigravityPrint(cliPath, prompt, flags, onUsage)`
pub(super) async fn run_print(
    services: &AdapterServices,
    trust: &Arc<AntigravityTrust>,
    cli_path: &str,
    prompt: &str,
    flags: Vec<String>,
    on_usage: Option<OnUsage>,
) -> Result<String, AgentRunError> {
    static LINE_ENDS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s*\r?\n\s*", "g"));
    static BATCH_FILE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.(cmd|bat)$", "i"));
    let target = services.targets.resolve_cli_target(Some(cli_path), true).await?;
    let platform = services.platform;
    let scratch = platform.join(&[&services.temp_directory, "kangentic-antigravity-print"]);
    let place = target.as_ref().map(|target| target.place().clone());
    prepare_scratch(services, trust, &scratch, place.clone()).await?;

    let flat_prompt = LINE_ENDS.replace_all(prompt, " ");
    let mut args: Vec<String> = ["-p", js::trim(&flat_prompt), "--output-format", "json"]
        .map(str::to_owned)
        .into();
    args.extend(flags);
    let environment = (services.environment)();
    let (file, args, overrides) = match &target {
        Some(target) => {
            let invocation = services
                .targets
                .cli_invocation_for_target(target, &args, &RunVariables::new())
                .map_err(PrintError::from)?;
            (invocation.file, invocation.args, invocation.env)
        }
        None if platform.is_windows() && BATCH_FILE.is_match(cli_path) => {
            args.splice(0..0, ["/c".to_owned(), cli_path.to_owned()]);
            ("cmd.exe".to_owned(), args, Default::default())
        }
        None => (cli_path.to_owned(), args, Default::default()),
    };
    let overrides = overrides
        .iter()
        .map(|(name, value)| (name.as_str(), Some(value.as_str())));
    let options = OffMainPtyOptions {
        name: "xterm-256color".to_owned(),
        cols: 200,
        rows: 50,
        cwd: scratch,
        env: child_process_env_over(&environment, overrides),
    };
    let off_main = &services.detection.off_main;
    let terminal = off_main
        .spawn_off_main_pty(&file, &PtyArguments::List(args), &options, &services.open_pty)
        .await
        .map_err(PrintError::from)?;

    let (output, ended) = read_output(terminal).await;
    let result = extract_print_result(&output);
    if let Some((usage, on_usage)) = result
        .as_ref()
        .and_then(|result| result.usage.clone())
        .zip(on_usage)
    {
        on_usage(usage);
    }
    if let Some(conversation_id) = result.as_ref().and_then(|result| result.conversation_id.clone()) {
        let data = AntigravityData::new(platform, &services.home, place.as_ref());
        let disk = Arc::clone(&services.disk);
        // Nobody waits for it, as in the original.
        drop(spawn_blocking(move || {
            remove_conversation(&*disk, &data, &conversation_id);
        }));
    }
    ended?;
    let response = result.map(|result| js::trim(&result.response).to_owned());
    Ok(response
        .filter(|response| !response.is_empty())
        .ok_or(PrintError::NoResponse)?)
}

async fn prepare_scratch(
    services: &AdapterServices,
    trust: &Arc<AntigravityTrust>,
    scratch: &str,
    place: Option<kangentic_agent_common::agent::cli_target::CliPlace>,
) -> Result<(), PrintError> {
    let (disk, trust, scratch) = (Arc::clone(&services.disk), Arc::clone(trust), scratch.to_owned());
    let prepared = spawn_blocking(move || {
        disk.create_directories(&scratch)?;
        trust.ensure(&scratch, place.as_ref());
        Ok(())
    });
    prepared.await.map_err(io::Error::other)?
}

/// The end of what the terminal showed, and whether the run came to its end in time. The terminal is closed.
async fn read_output(mut terminal: OffMainPty) -> (String, Result<(), PrintError>) {
    let deadline = Instant::now() + PRINT_TIMEOUT;
    let mut until = deadline;
    let mut has_exited = false;
    let mut output = String::new();
    let ended = loop {
        match timeout_at(until, terminal.events.recv()).await {
            Ok(Some(PtyEvent::Data(data))) => {
                output.push_str(&data);
                // The original cuts after every chunk. Cutting less often gives the same end.
                if output.len() > OUTPUT_CAP * 4 {
                    output = js::last_units(&output, OUTPUT_CAP).to_owned();
                }
            }
            Ok(Some(PtyEvent::Exit { .. })) if !has_exited => {
                has_exited = true;
                until = deadline.min(Instant::now() + AFTER_EXIT);
            }
            Ok(Some(PtyEvent::Exit { .. })) => {}
            Ok(None) if has_exited => break Ok(()),
            // Nothing more can come, and the original waits out its time for an exit nobody tells.
            Ok(None) => break Err(PrintError::TimedOut),
            Err(_) if has_exited && until < deadline => break Ok(()),
            Err(_) => break Err(PrintError::TimedOut),
        }
    };
    terminal.handle.kill();
    (js::last_units(&output, OUTPUT_CAP).to_owned(), ended)
}
