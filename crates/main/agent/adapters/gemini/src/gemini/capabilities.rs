//! `capability-discovery.ts`: whether the CLI takes a model, and the models the user's chats name.

use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    MostRecentDirs, SESSION_SCAN_HEAD_BYTES, list_most_recent_dirs, list_most_recent_files,
    parse_jsonl_records, read_head_bytes, read_whole_file,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::AgentCapabilities;
use serde_json::Value;

use super::home::gemini_home_directory;
use crate::cli::cli_output;
use crate::json::{Record, filled_text, list, parse_record};
use crate::{Machine, blocking};

const HELP_MAX_BUFFER: usize = 1024 * 1024;
const PROJECTS_READ: usize = 50;
const CHATS_READ_PER_PROJECT: usize = 3;

/// Whether a help text names an option for the model.
#[must_use]
pub fn help_names_model_option(help: &str) -> bool {
    static MODEL_OPTION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"--model\s+<|--model\s+[A-Za-z]|-m\s+<|-m\s+[A-Za-z]", ""));
    MODEL_OPTION.is_match(help)
}

/// `harvestGeminiModels(record, modelSet)`
fn add_models(record: &Record, models: &mut IndexSet<String>) {
    let messages = list(record, "messages").into_iter().flatten();
    let records = std::iter::once(record).chain(messages.filter_map(Value::as_object));
    models.extend(records.filter_map(|record| filled_text(record, "model").map(str::to_owned)));
}

/// `scanGeminiSessionHistory(place)`: the models in the newest chats of each project.
#[must_use]
pub fn models_in_gemini_chats(machine: &Machine, place: Option<&CliPlace>) -> Vec<String> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let tmp = platform.join(&[&gemini_home_directory(machine, place), "tmp"]);
    let options = MostRecentDirs {
        mtime_subpath: Some("chats"),
        require_mtime_subpath: true,
    };
    let is_chat = |name: &str| {
        name.starts_with("session-") && (name.ends_with(".json") || name.ends_with(".jsonl"))
    };
    let mut models = IndexSet::new();
    for project in list_most_recent_dirs(disk, platform, &tmp, PROJECTS_READ, options) {
        let chats = platform.join(&[&project.full_path, "chats"]);
        for chat in list_most_recent_files(disk, platform, &chats, is_chat, CHATS_READ_PER_PROJECT)
        {
            if chat.full_path.ends_with(".jsonl") {
                let text = read_head_bytes(disk, &chat.full_path, SESSION_SCAN_HEAD_BYTES);
                for record in parse_jsonl_records(&text, false) {
                    add_models(&record, &mut models);
                }
            } else if let Some(document) = parse_record(&read_whole_file(disk, &chat.full_path)) {
                add_models(&document, &mut models);
            }
        }
    }
    let mut models: Vec<String> = models.into_iter().collect();
    models.sort_by(|left, right| js::compare_units(left, right));
    models
}

/// `discoverGeminiCapabilities(cliPath)`
pub async fn discover_gemini_capabilities(
    machine: &Machine,
    detection: &DetectionServices,
    cli_path: &str,
) -> AgentCapabilities {
    let target = detection
        .targets
        .resolve_cli_target(Some(cli_path), true)
        .await;
    let mut capabilities = AgentCapabilities {
        supports_model_override: Some(false),
        effort_levels: Some(Vec::new()),
        ..AgentCapabilities::default()
    };
    let Ok(target) = target else {
        return capabilities;
    };
    let help = cli_output(
        detection,
        cli_path,
        target.as_ref(),
        &["--help"],
        Some(HELP_MAX_BUFFER),
    );
    if help.await.is_ok_and(|help| help_names_model_option(&help)) {
        capabilities.supports_model_override = Some(true);
        let machine = machine.clone();
        let models = blocking(move || {
            models_in_gemini_chats(&machine, target.as_ref().map(CliTarget::place))
        })
        .await;
        capabilities.models = (!models.is_empty()).then_some(models);
    }
    capabilities
}
