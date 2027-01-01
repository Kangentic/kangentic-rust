//! `capability-discovery.ts`: the models and efforts a Codex can be started with.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, CliTargets};
use kangentic_agent_launch::conversation::{
    MostRecentDirs, SESSION_SCAN_HEAD_BYTES, list_most_recent_dirs, list_most_recent_files,
    parse_jsonl_records, read_head_bytes,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::AgentCapabilities;

use super::config_toml::codex_home_dir;
use super::model_catalog::CodexModelCatalog;
use crate::Machine;

/// `scanCodexSessionHistory(target)`: the models the newest rollouts name, in order. Reads the disk.
fn scan_session_history(machine: &Machine, place: Option<&CliPlace>) -> Vec<String> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let newest = |folder: &str, most: usize| {
        list_most_recent_dirs(disk, platform, folder, most, MostRecentDirs::default())
    };
    let sessions = platform.join(&[&codex_home_dir(machine, place), "sessions"]);
    let days = newest(&sessions, 2)
        .into_iter()
        .flat_map(|year| newest(&year.full_path, 3))
        .flat_map(|month| newest(&month.full_path, 5));
    let mut models = HashSet::new();
    for day in days {
        let is_rollout = |name: &str| name.ends_with(".jsonl");
        for file in list_most_recent_files(disk, platform, &day.full_path, is_rollout, 3) {
            let text = read_head_bytes(disk, &file.full_path, SESSION_SCAN_HEAD_BYTES);
            for record in parse_jsonl_records(&text, false) {
                let model = record
                    .get("payload")
                    .and_then(|payload| payload.get("model")?.as_str());
                if let Some(model) = model.filter(|model| !model.is_empty()) {
                    models.insert(model.to_owned());
                }
            }
        }
    }
    let mut models: Vec<String> = models.into_iter().collect();
    models.sort_by(|left, right| js::compare_units(left, right));
    models
}

/// `discoverCodexCapabilities(cliPath, readCatalog, readModelFlag)`: Codex's own list of models first, then those
/// only its rollouts name. `read_model_flag` says whether the help lists `--model`.
pub async fn discover_codex_capabilities<Catalog>(
    machine: &Machine,
    targets: &CliTargets,
    cli_path: &str,
    read_catalog: impl FnOnce(Option<CliTarget>) -> Catalog + Send,
    read_model_flag: impl Future<Output = bool> + Send,
) -> AgentCapabilities
where
    Catalog: Future<Output = Option<Arc<CodexModelCatalog>>> + Send,
{
    // A Codex in a distro that cannot be read is never asked as one of this computer.
    let Ok(target) = targets.resolve_cli_target(Some(cli_path), true).await else {
        return AgentCapabilities {
            supports_model_override: Some(false),
            effort_levels: Some(Vec::new()),
            ..AgentCapabilities::default()
        };
    };
    let supports_model_override = read_model_flag.await;
    let catalog = read_catalog(target.clone()).await;
    let catalog = catalog.as_deref();
    let mut models = Vec::new();
    if supports_model_override {
        let scan = move |machine: &Machine| {
            scan_session_history(machine, target.as_ref().map(CliTarget::place))
        };
        let in_rollouts = machine.blocking(scan).await;
        models.extend(
            catalog
                .iter()
                .flat_map(|catalog| catalog.models.iter().cloned()),
        );
        let listed = models.len();
        for model in in_rollouts {
            if !models[..listed].contains(&model) {
                models.push(model);
            }
        }
    }
    let display_names = catalog.map(|catalog| catalog.display_names.clone());
    AgentCapabilities {
        supports_model_override: Some(supports_model_override),
        models: (!models.is_empty()).then_some(models),
        model_display_names: display_names.filter(|names| !names.is_empty()),
        effort_levels: Some(
            catalog
                .map(|catalog| catalog.effort_levels.clone())
                .unwrap_or_default(),
        ),
        ..AgentCapabilities::default()
    }
}
