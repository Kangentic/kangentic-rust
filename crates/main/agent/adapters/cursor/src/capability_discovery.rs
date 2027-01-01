//! What the installed Cursor can be told, and which id of its list a name for a model stands for.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_target::{CliRunError, CliTarget};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_exec::{ExecOptions, ExecOutput};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentCapabilities, SessionUsageModel};
use tokio::sync::watch;

use crate::cli::run_cli;
use crate::lock;
use crate::text::lines;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const MODELS_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BUFFER: usize = 1024 * 1024;

/// The models Cursor lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CursorModelCatalog {
    pub models: Vec<String>,
    pub display_names: IndexMap<String, String>,
}

/// `parseCursorModelsOutput(stdout)`
#[must_use]
pub fn parse_cursor_models_output(stdout: &str) -> CursorModelCatalog {
    static MODEL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(\S+)\s+-\s+(.+)$", ""));
    static STATE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\s*\((?:current|default)\)$", ""));
    let mut catalog = CursorModelCatalog::default();
    let mut seen = HashSet::new();
    for line in lines(stdout) {
        let Some(found) = MODEL.captures(line) else {
            continue;
        };
        let part = |index| js::trim(found.get(index).map_or("", |part| part.as_str()));
        let id = part(1);
        if !seen.insert(id.to_owned()) {
            continue;
        }
        catalog.models.push(id.to_owned());
        let name = STATE.replace(part(2), "");
        let name = js::trim(&name);
        if !name.is_empty() {
            catalog.display_names.insert(id.to_owned(), name.to_owned());
        }
    }
    catalog
}

/// `value.trim().replace(/\s+/g, ' ')`
fn collapse_spaces(value: &str) -> String {
    js::join_spaces(js::trim(value))
}

fn normalize_model_token(value: &str) -> String {
    collapse_spaces(&value.to_lowercase().replace(['-', '_'], " "))
}

/// `resolveCursorModelId(input, catalog)`: the one id that the input can only mean, or else the input.
#[must_use]
pub fn resolve_cursor_model_id(
    input: &str,
    models: &[String],
    display_names: &IndexMap<String, String>,
) -> String {
    let trimmed = js::trim(input);
    if trimmed.is_empty() || models.iter().any(|id| id == trimmed) {
        return trimmed.to_owned();
    }
    let only = |matches: &dyn Fn(&str) -> bool| {
        let mut found = models.iter().filter(|id| matches(id));
        found.next().filter(|_| found.next().is_none()).cloned()
    };
    let shown = collapse_spaces(trimmed).to_lowercase();
    let normalized = normalize_model_token(trimmed);
    let with_prefix = format!("cursor {normalized}");
    let as_end = format!(" {normalized}");
    let has_name = |id: &str| {
        let name = display_names.get(id).map_or("", String::as_str);
        collapse_spaces(name).to_lowercase() == shown
    };
    only(&has_name)
        .or_else(|| only(&|id| normalize_model_token(id) == normalized))
        .or_else(|| only(&|id| normalize_model_token(id) == with_prefix))
        .or_else(|| only(&|id| normalize_model_token(id).ends_with(&as_end)))
        .unwrap_or_else(|| trimmed.to_owned())
}

struct Read {
    cli_path: String,
    capabilities: AgentCapabilities,
}

struct Running {
    cli_path: String,
    answer: watch::Receiver<Option<AgentCapabilities>>,
}

#[derive(Default)]
struct State {
    /// The last answer, whichever CLI gave it.
    last: Option<Read>,
    running: Option<Running>,
}

/// What the last Cursor that was asked said. The original keeps it in variables of the file, and every parser of a
/// session reads it.
#[derive(Default)]
pub struct CursorModels {
    state: Mutex<State>,
}

impl CursorModels {
    /// `discoverCursorCapabilities(cliPath, forceRefresh)`: asks a CLI once. A read that already runs is shared, and
    /// goes on when nobody waits for it. Has to be called inside a tokio runtime.
    pub async fn discover(
        self: &Arc<Self>,
        detection: &Arc<DetectionServices>,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        if force_refresh {
            return self.read(detection, cli_path).await;
        }
        let mut answer = {
            let mut state = lock(&self.state);
            if let Some(last) = state.last.as_ref().filter(|last| last.cli_path == cli_path) {
                return last.capabilities.clone();
            }
            match state
                .running
                .as_ref()
                .filter(|running| running.cli_path == cli_path)
            {
                Some(running) => running.answer.clone(),
                None => {
                    let answer = self.start_read(detection, cli_path);
                    state.running = Some(Running {
                        cli_path: cli_path.to_owned(),
                        answer: answer.clone(),
                    });
                    answer
                }
            }
        };
        match answer.wait_for(Option::is_some).await {
            Ok(answer) => answer.clone().unwrap_or_else(knows_nothing),
            Err(_) => knows_nothing(),
        }
    }

    fn start_read(
        self: &Arc<Self>,
        detection: &Arc<DetectionServices>,
        cli_path: &str,
    ) -> watch::Receiver<Option<AgentCapabilities>> {
        let (give, answer) = watch::channel(None);
        let (models, detection) = (Arc::clone(self), Arc::clone(detection));
        let (cli_path, this_read) = (cli_path.to_owned(), answer.clone());
        tokio::spawn(async move {
            let capabilities = models.read(&detection, &cli_path).await;
            let mut state = lock(&models.state);
            let is_this_read = |running: &Running| running.answer.same_channel(&this_read);
            if state.running.as_ref().is_some_and(is_this_read) {
                state.running = None;
            }
            drop(state);
            give.send_replace(Some(capabilities));
        });
        answer
    }

    async fn read(&self, detection: &DetectionServices, cli_path: &str) -> AgentCapabilities {
        let targets = &detection.targets;
        // A distro that does not answer may do so the next time, so this is not kept.
        let Ok(target) = targets.resolve_cli_target(Some(cli_path), true).await else {
            return knows_nothing();
        };
        let supports_model_override = has_model_flag(detection, cli_path, target.as_ref()).await;
        let mut catalog = CursorModelCatalog::default();
        if supports_model_override {
            let listed = ask(
                detection,
                cli_path,
                target.as_ref(),
                "--list-models",
                MODELS_TIMEOUT,
            )
            .await;
            if let Ok(output) = listed {
                catalog = parse_cursor_models_output(&output.stdout);
            }
        }
        let capabilities = AgentCapabilities {
            supports_model_override: Some(supports_model_override),
            models: Some(catalog.models).filter(|models| !models.is_empty()),
            model_display_names: Some(catalog.display_names).filter(|names| !names.is_empty()),
            ..knows_nothing()
        };
        // Kept from the original: an answer is kept even when the CLI failed, so an empty list stays until a forced
        // read.
        lock(&self.state).last = Some(Read {
            cli_path: cli_path.to_owned(),
            capabilities: capabilities.clone(),
        });
        capabilities
    }

    /// `cachedCursorModelDisplayName(modelId)`
    #[must_use]
    pub fn display_name(&self, model_id: &str) -> Option<String> {
        let state = lock(&self.state);
        let names = state
            .last
            .as_ref()?
            .capabilities
            .model_display_names
            .as_ref()?;
        names.get(js::trim(model_id)).cloned()
    }

    /// `resolveCachedCursorModel(input, cliPath)`. The original takes the path of a CLI, and then the last answer
    /// whichever CLI gave it.
    #[must_use]
    pub fn resolve(&self, input: &str) -> String {
        let state = lock(&self.state);
        let capabilities = state.last.as_ref().map(|last| &last.capabilities);
        let models = capabilities.and_then(|capabilities| capabilities.models.as_deref());
        let names = capabilities.and_then(|capabilities| capabilities.model_display_names.as_ref());
        let none = IndexMap::new();
        resolve_cursor_model_id(input, models.unwrap_or_default(), names.unwrap_or(&none))
    }

    /// A model by the name Cursor shows for it.
    pub(super) fn model_shown_as(&self, display_name: &str) -> SessionUsageModel {
        SessionUsageModel {
            id: self.resolve(display_name),
            display_name: display_name.to_owned(),
            effort: None,
            reported_by_agent: None,
        }
    }
}

/// Cursor has no effort levels. Its models have them in their names.
fn knows_nothing() -> AgentCapabilities {
    AgentCapabilities {
        supports_model_override: Some(false),
        effort_levels: Some(Vec::new()),
        ..AgentCapabilities::default()
    }
}

async fn has_model_flag(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
) -> bool {
    static MODEL_FLAG: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"--model\s+<|--model\s+[A-Za-z]", ""));
    let help = ask(detection, cli_path, target, "--help", HELP_TIMEOUT).await;
    help.is_ok_and(|output| MODEL_FLAG.is_match(&(output.stdout + &output.stderr)))
}

async fn ask(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
    flag: &str,
    timeout: Duration,
) -> Result<ExecOutput, CliRunError> {
    let options = ExecOptions {
        timeout: Some(timeout),
        max_buffer: Some(MAX_BUFFER),
        windows_hide: true,
        ..ExecOptions::default()
    };
    run_cli(detection, cli_path, target, &[flag], options).await
}
