//! What the installed Copilot can be told: its models and its effort levels.

use std::collections::HashSet;
use std::sync::LazyLock;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    MostRecentDirs, list_most_recent_dirs, parse_jsonl_records, read_head_bytes,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::AgentCapabilities;

use super::adapter::CopilotAdapter;
use super::home::copilot_home_directory;
use super::session_state::session_state_root;
use crate::cli::help_text;
use crate::json::{Record, filled_text, text};
use crate::{Machine, blocking};

/// The model Copilot picks by itself.
const AUTO_MODEL: &str = "auto";
const SESSION_START_HEAD_BYTES: u64 = 64 * 1024;
const RECENT_SESSIONS: usize = 10;

/// `detectStaticCapabilities(cliPath)`, from the help text, and whether Copilot offers [`AUTO_MODEL`].
fn capabilities_from_help(help: &str) -> (AgentCapabilities, bool) {
    static MODEL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"--model\s+<[^>]+>", ""));
    static AUTO: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"use\s+['"]auto['"]"#, "i"));
    static EFFORT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"--(?:reasoning-)?effort[^\n]*?\(([^)]+)\)", ""));
    static CHOICES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*choices:\s*", "i"));
    static QUOTES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"^["']|["']$"#, "g"));
    static LEVEL: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^[a-zA-Z][a-zA-Z0-9-]*$", ""));
    let takes_model = MODEL.is_match(help);
    let levels = EFFORT
        .group(help, 1)
        .map(|levels| CHOICES.replace(levels, ""));
    let levels = levels.unwrap_or_default();
    let levels = levels
        .split(',')
        .map(|level| QUOTES.replace_all(js::trim(level), ""));
    let capabilities = AgentCapabilities {
        supports_model_override: Some(takes_model),
        effort_levels: Some(levels.filter(|level| LEVEL.is_match(level)).collect()),
        ..AgentCapabilities::default()
    };
    (capabilities, takes_model && AUTO.is_match(help))
}

/// `scanCopilotSessionHistory(place)`: the models of the last sessions.
fn models_of_sessions(machine: &Machine, place: Option<&CliPlace>) -> Vec<String> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let root = session_state_root(&copilot_home_directory(machine, place), platform);
    let sessions = list_most_recent_dirs(
        disk,
        platform,
        &root,
        RECENT_SESSIONS,
        MostRecentDirs::default(),
    );
    let selected = sessions.iter().filter_map(|session| {
        let events = platform.join(&[&session.full_path, "events.jsonl"]);
        let head = read_head_bytes(disk, &events, SESSION_START_HEAD_BYTES);
        let records = parse_jsonl_records(&head, true).into_iter();
        // A start that holds nothing leaves it to the next one.
        let mut starts = records.filter(|record| text(record, "type") == Some("session.start"));
        let start = starts.find_map(|mut start| {
            let data = start.remove("data")?;
            (data.is_object() || data.is_array()).then_some(data)
        })?;
        let selected = |start: &Record| filled_text(start, "selectedModel").map(str::to_owned);
        start.as_object().and_then(selected)
    });
    let models: HashSet<String> = selected.collect();
    let mut models: Vec<String> = models.into_iter().collect();
    models.sort_unstable_by(|first, second| js::compare_units(first, second));
    models
}

impl CopilotAdapter {
    /// `discoverCapabilities(cliPath)`. A CLI that says nothing takes no model.
    pub async fn discover_capabilities(&self, cli_path: &str) -> AgentCapabilities {
        let detection = &self.services.detection;
        let Ok(target) = detection
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await
        else {
            return capabilities_from_help("").0;
        };
        let help = help_text(detection, cli_path, target.as_ref()).await;
        let (mut capabilities, offers_auto) = capabilities_from_help(&help);
        if capabilities.supports_model_override == Some(true) {
            let machine = self.services.machine.clone();
            let mut models = blocking(move || {
                models_of_sessions(&machine, target.as_ref().map(CliTarget::place))
            })
            .await;
            if offers_auto {
                models.retain(|model| model != AUTO_MODEL);
                models.insert(0, AUTO_MODEL.to_owned());
            }
            capabilities.models = Some(models).filter(|models| !models.is_empty());
        }
        capabilities
    }
}
