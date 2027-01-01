//! `capability-discovery.ts`: the models and efforts Grok offers, from its own file or its help.

use std::sync::{LazyLock, Mutex};

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_types::AgentCapabilities;
use serde_json::Value;

use super::session_paths::grok_home_directory;
use crate::cli::cli_output;
use crate::json::{filled_text, list, object, parse_record};
use crate::{Machine, blocking, lock};

const HELP_MAX_BUFFER: usize = 1024 * 1024;
/// The efforts in the order they are offered. Any other comes after them.
const EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];

/// What the last CLI that was asked can do. The app has one.
#[derive(Default)]
pub struct GrokCapabilities {
    /// `discoveryMemo`: the path of the CLI, and its answer.
    known: Mutex<Option<(String, AgentCapabilities)>>,
}

impl GrokCapabilities {
    /// `discoverGrokCapabilities(cliPath, forceRefresh)`
    pub async fn discover(
        &self,
        machine: &Machine,
        detection: &DetectionServices,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        let known = lock(&self.known).clone().filter(|_| !force_refresh);
        if let Some((_, capabilities)) = known.filter(|(path, _)| path == cli_path) {
            return capabilities;
        }
        let Ok(target) = detection
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await
        else {
            return AgentCapabilities::default();
        };
        let (reader, place) = (
            machine.clone(),
            target.as_ref().map(CliTarget::place).cloned(),
        );
        let from_cache =
            blocking(move || capabilities_in_models_cache(&reader, place.as_ref())).await;
        let capabilities = match from_cache {
            Some(capabilities) => capabilities,
            None => capabilities_in_help(detection, cli_path, target.as_ref()).await,
        };
        *lock(&self.known) = Some((cli_path.to_owned(), capabilities.clone()));
        capabilities
    }
}

/// `readModelsCache(place)`
fn capabilities_in_models_cache(
    machine: &Machine,
    place: Option<&CliPlace>,
) -> Option<AgentCapabilities> {
    let home = grok_home_directory(machine, place);
    let path = machine.platform.join(&[&home, "models_cache.json"]);
    let file = parse_record(&machine.disk.read_text(&path).ok()?)?;
    let mut models = Vec::new();
    let mut display_names = IndexMap::new();
    let mut efforts = IndexSet::new();
    for (id, model) in js::in_property_order(object(&file, "models")?) {
        let Some(info) = model.as_object().and_then(|model| object(model, "info")) else {
            continue;
        };
        if info.get("hidden") == Some(&Value::Bool(true)) {
            continue;
        }
        models.push(id.clone());
        if let Some(name) = filled_text(info, "name") {
            display_names.insert(id.clone(), name.to_owned());
        }
        let offered = list(info, "reasoning_efforts").into_iter().flatten();
        let offered = offered.filter_map(|effort| filled_text(effort.as_object()?, "id"));
        efforts.extend(offered.map(str::to_owned));
    }
    if models.is_empty() {
        return None;
    }
    models.sort_by(|left, right| js::compare_units(left, right));
    // `orderEffortLevels(effortSet)`
    let known = EFFORTS.map(str::to_owned).into_iter();
    let mut ordered: IndexSet<String> = known.filter(|effort| efforts.contains(effort)).collect();
    ordered.extend(efforts);
    Some(AgentCapabilities {
        supports_model_override: Some(true),
        models: Some(models),
        model_display_names: (!display_names.is_empty()).then_some(display_names),
        effort_levels: Some(ordered.into_iter().collect()),
        ..AgentCapabilities::default()
    })
}

/// `readHelpCapabilities(cliPath, target)`: nothing at all when the CLI gives no help.
async fn capabilities_in_help(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
) -> AgentCapabilities {
    static MODEL: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"--model\s+<|-m,\s*--model", ""));
    static EFFORT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"--reasoning-effort\s+<|--effort", ""));
    let help = cli_output(
        detection,
        cli_path,
        target,
        &["--help"],
        Some(HELP_MAX_BUFFER),
    );
    let Ok(help) = help.await else {
        return AgentCapabilities::default();
    };
    let efforts = EFFORT
        .is_match(&help)
        .then(|| EFFORTS.map(str::to_owned).into());
    AgentCapabilities {
        supports_model_override: Some(MODEL.is_match(&help)),
        effort_levels: Some(efforts.unwrap_or_default()),
        ..AgentCapabilities::default()
    }
}
