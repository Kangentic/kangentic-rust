//! `model-list-handshake.ts`: asks Claude for its models. A run without a terminal gets the first message a client sends,
//! and no question, so it costs nothing and leaves no conversation.

use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_claude::claude::launch::safe_mode::SAFE_MODE_FLAG;
use kangentic_agent_claude::claude::model_display_name::{
    claude_alias_word, claude_core_of, is_claude_model_id,
};
use kangentic_agent_common::agent::cli::cli_print::{CliRuns, CliStart, stop_cli};
use kangentic_agent_common::agent::cli::cli_target::{CliRunError, CliTarget, RunVariables};
use kangentic_agent_common::process::{Child, ChildEvent, NodeError};
use kangentic_agent_common::utility_process::off_main_cli::OffMainChild;
use kangentic_shared_domain::js;
use kangentic_shared_types::ModelAliasOption;
use serde::Serialize;
use serde_json::{Value, json};

const HANDSHAKE_ARGS: [&str; 8] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    SAFE_MODE_FLAG,
];
const INITIALIZE_REQUEST_ID: &str = "kangentic-model-list";
/// The row that stands for no choice, which the app has an empty value for.
const DEFAULT_ROW_VALUE: &str = "default";
const MAX_DISPLAY_NAME_CHARS: usize = 80;

/// `ClaudeModelList` and `ModelPickerScan`: the models a Claude offers.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeModelList {
    pub models: Vec<String>,
    pub aliases: Vec<ModelAliasOption>,
    /// The CLI's own names, only for ids that no name can be read from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_names: Option<IndexMap<String, String>>,
}

/// Why there is no list.
#[derive(Debug, thiserror::Error)]
pub enum ModelListError {
    #[error(transparent)]
    Start(#[from] CliRunError),
    #[error("{0}")]
    Failed(NodeError),
    #[error("timed out")]
    TimedOut,
    #[error("exited before answering")]
    Exited,
    #[error("answer held no models")]
    NoModels,
    #[error("initialize failed")]
    Refused,
}

fn model_value(row: &Value, key: &str) -> Option<String> {
    let value = row.get(key)?.as_str()?;
    is_claude_model_id(value).then(|| value.to_owned())
}

/// A word such as `opus`, when it stands for a model of that family. One that stands for something else, as a gateway's
/// own model does, is an id like any other.
fn is_alias_row(value: &str, resolved_model: Option<&str>) -> bool {
    claude_alias_word(value).is_some_and(|word| {
        resolved_model.is_none_or(|resolved| resolved.contains(&format!("claude-{word}-")))
    })
}

/// `mapSupportedModels(rows)`: `None` when no row can be used.
#[must_use]
pub fn map_supported_models(rows: &Value) -> Option<ClaudeModelList> {
    let mut models = IndexSet::new();
    let mut aliases = IndexMap::new();
    let mut display_names = IndexMap::new();
    for row in rows.as_array()? {
        let Some(value) = model_value(row, "value").filter(|value| value != DEFAULT_ROW_VALUE)
        else {
            continue;
        };
        let resolves_to = model_value(row, "resolvedModel");
        if is_alias_row(&value, resolves_to.as_deref()) {
            models.extend(resolves_to.clone());
            let id = value.clone();
            aliases.insert(value, ModelAliasOption { id, resolves_to });
            continue;
        }
        models.insert(value.clone());
        let name = row.get("displayName").and_then(Value::as_str);
        let name = js::trim(name.unwrap_or_default());
        let is_short = (1..=MAX_DISPLAY_NAME_CHARS).contains(&js::length(name));
        if claude_core_of(&value).is_none() && is_short {
            display_names.insert(value, name.to_owned());
        }
    }
    if models.is_empty() && aliases.is_empty() {
        return None;
    }
    Some(ClaudeModelList {
        models: models.into_iter().collect(),
        aliases: aliases.into_values().collect(),
        display_names: (!display_names.is_empty()).then_some(display_names),
    })
}

/// What a line says, when it is the answer to the first message.
fn answer_in(line: &str) -> Option<Result<ClaudeModelList, ModelListError>> {
    let record = crate::json_object(line)?;
    let response = record.get("response")?.as_object()?;
    let is_ours = response
        .get("request_id")
        .is_none_or(|id| id == INITIALIZE_REQUEST_ID);
    if record.get("type")? != "control_response" || !is_ours {
        return None;
    }
    if response
        .get("subtype")
        .is_none_or(|subtype| subtype != "success")
    {
        return Some(Err(ModelListError::Refused));
    }
    let rows = response
        .get("response")
        .and_then(|response| response.get("models"));
    Some(
        rows.and_then(map_supported_models)
            .ok_or(ModelListError::NoModels),
    )
}

async fn converse(child: &mut Child) -> Result<ClaudeModelList, ModelListError> {
    let request = json!({
        "type": "control_request",
        "request_id": INITIALIZE_REQUEST_ID,
        "request": { "subtype": "initialize" },
    });
    let line = js::stringify(&request) + "\n";
    child.handle.write_stdin(line.as_bytes());
    let mut buffered: Vec<u8> = Vec::new();
    loop {
        match child.events.recv().await {
            Some(ChildEvent::Stdout(chunk)) => {
                buffered.extend(chunk);
                while let Some(end) = buffered.iter().position(|&byte| byte == b'\n') {
                    let line: Vec<u8> = buffered.drain(..=end).collect();
                    if let Some(answer) = answer_in(js::trim(&String::from_utf8_lossy(&line))) {
                        return answer;
                    }
                }
            }
            Some(ChildEvent::Failed(error)) => return Err(ModelListError::Failed(error)),
            Some(ChildEvent::Exit(_)) | None => return Err(ModelListError::Exited),
            // An end of the input is followed by the end of the program.
            Some(_) => {}
        }
    }
}

/// Lets a CLI that answered end by itself, and stops it when it takes too long.
fn leave_on_its_own(run: OffMainChild, exit_grace: Duration) {
    let OffMainChild { mut child, stopper } = run;
    child.handle.end_stdin();
    tokio::spawn(async move {
        let exited = async {
            while let Some(event) = child.events.recv().await {
                if matches!(event, ChildEvent::Exit(_)) {
                    return;
                }
            }
        };
        if tokio::time::timeout(exit_grace, exited).await.is_err() {
            stop_cli(&stopper);
        }
    });
}

/// `readClaudeModelList(cliPath, target, cwd, timeoutMs, exitGraceMs)`
///
/// # Errors
/// When the CLI does not start, does not answer in time, or names no model.
pub async fn read_claude_model_list(
    runs: &CliRuns,
    cli_path: &str,
    target: Option<&CliTarget>,
    cwd: &str,
    timeout: Duration,
    exit_grace: Duration,
) -> Result<ClaudeModelList, ModelListError> {
    let mut run = runs.spawn_cli(&CliStart {
        cli_path: cli_path.to_owned(),
        args: HANDSHAKE_ARGS.map(str::to_owned).to_vec(),
        cwd: cwd.to_owned(),
        env: RunVariables::default(),
        cli_target: target.cloned(),
    })?;
    let answer = tokio::time::timeout(timeout, converse(&mut run.child)).await;
    let answer = answer.unwrap_or(Err(ModelListError::TimedOut));
    if answer.is_ok() {
        leave_on_its_own(run, exit_grace);
    } else {
        stop_cli(&run.stopper);
    }
    answer
}
