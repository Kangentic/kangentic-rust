//! `capability-discovery.ts`: what a Claude can do. Its help names the efforts it takes, and its models come from Claude
//! itself and from the conversations on the disk. No list of models is kept here, because it would grow old.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::model_display_name::build_model_capability_fields;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, CliTargets, cli_home_dir};
use kangentic_agent_launch::conversation::{
    MostRecentDirs, SESSION_SCAN_HEAD_BYTES, list_most_recent_dirs, list_most_recent_files,
    parse_jsonl_records, read_head_bytes,
};
use kangentic_i18n::compare_text;
use kangentic_shared_domain::js;
use kangentic_shared_types::AgentCapabilities;

use super::model_list_handshake::ClaudeModelList;
use super::model_picker_probe::ClaudeModels;
use crate::{blocking, pattern};

const HELP_TIMEOUT: Duration = Duration::from_millis(5000);
const MAX_PROJECT_DIRS_TO_SCAN: usize = 30;
const MAX_SESSIONS_PER_PROJECT: usize = 3;

/// The models that answered in the conversations of a home, or `None` when there is none.
#[must_use]
pub fn discover_historical_models(machine: &Machine, home: &str) -> Option<Vec<String>> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let root = platform.join(&[home, ".claude", "projects"]);
    let projects = list_most_recent_dirs(
        disk,
        platform,
        &root,
        MAX_PROJECT_DIRS_TO_SCAN,
        MostRecentDirs::default(),
    );
    let mut models = IndexSet::new();
    for project in projects {
        let is_session = |name: &str| name.ends_with(".jsonl");
        let folder = &project.full_path;
        for session in
            list_most_recent_files(disk, platform, folder, is_session, MAX_SESSIONS_PER_PROJECT)
        {
            let head = read_head_bytes(disk, &session.full_path, SESSION_SCAN_HEAD_BYTES);
            for record in parse_jsonl_records(&head, true) {
                if record.get("type").is_none_or(|kind| kind != "assistant") {
                    continue;
                }
                let message = record.get("message");
                let model = message.and_then(|message| message.get("model")?.as_str());
                // Claude writes `<synthetic>` for an answer no model gave.
                let is_model = |model: &&str| {
                    !(model.is_empty() || model.starts_with('<') && model.ends_with('>'))
                };
                models.extend(model.filter(is_model).map(str::to_owned));
            }
        }
    }
    (!models.is_empty()).then(|| in_order(models))
}

/// Names that only differ in how a letter is encoded stay as they came.
fn in_order(models: IndexSet<String>) -> Vec<String> {
    let mut models: Vec<_> = models.into_iter().collect();
    models.sort_by(|first, second| compare_text(first, second));
    models
}

/// What the help says: the efforts in the brackets behind `--effort`, and whether a model can be named.
#[must_use]
pub fn capabilities_in_help(help: &str) -> AgentCapabilities {
    pattern!(EFFORT, r"--effort\s+<[^>]+>\s+[^(]*\(([^)]+)\)");
    pattern!(MODEL, r"--model\s+<[^>]+>");
    let levels = EFFORT.group(help, 1).unwrap_or_default().split(',');
    let levels = levels.map(js::trim).filter(|level| !level.is_empty());
    let levels: Vec<_> = levels.map(str::to_owned).collect();
    AgentCapabilities {
        effort_levels: (!levels.is_empty()).then_some(levels),
        supports_model_override: MODEL.is_match(help).then_some(true),
        ..AgentCapabilities::default()
    }
}

/// Finds out what a Claude can do.
pub struct ClaudeCapabilities {
    machine: Machine,
    cli: Arc<ClaudeCli>,
    targets: Arc<CliTargets>,
    models: Arc<ClaudeModels>,
}

impl fmt::Debug for ClaudeCapabilities {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeCapabilities")
            .finish_non_exhaustive()
    }
}

impl ClaudeCapabilities {
    #[must_use]
    pub const fn new(
        machine: Machine,
        cli: Arc<ClaudeCli>,
        targets: Arc<CliTargets>,
        models: Arc<ClaudeModels>,
    ) -> Self {
        Self {
            machine,
            cli,
            targets,
            models,
        }
    }

    /// `discoverClaudeStaticCapabilities(cliPath)`: all but the models. Nothing when the CLI does not run.
    pub async fn discover_static(&self, cli_path: &str) -> AgentCapabilities {
        let help = self
            .cli
            .run(cli_path, &["--help"], HELP_TIMEOUT, None)
            .await;
        help.map_or_else(
            |_| AgentCapabilities::default(),
            |help| capabilities_in_help(&help),
        )
    }

    /// `rescanClaudeModels(cliPath, forceRefresh)`: the models of the conversations and those Claude names. `None` when
    /// neither has any. A distro that does not answer leaves out its conversations.
    pub async fn rescan_models(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> Option<ClaudeModelList> {
        let target = self.targets.resolve_cli_target(Some(cli_path), true).await;
        let historical = match target {
            Ok(target) => {
                let machine = self.machine.clone();
                let read = move || {
                    let place = target.as_ref().map(CliTarget::place);
                    discover_historical_models(&machine, cli_home_dir(place, &machine.home))
                };
                blocking(read).await
            }
            Err(_) => None,
        };
        let named = if force_refresh {
            self.models.probe(cli_path, true).await
        } else {
            self.models.await_models(cli_path).await
        };
        if historical.is_none() && named.is_none() {
            return None;
        }
        let named = named.unwrap_or_default();
        let all = historical.into_iter().flatten().chain(named.models);
        Some(ClaudeModelList {
            models: in_order(all.collect()),
            ..named
        })
    }

    /// `discoverClaudeCapabilities(cliPath, forceRefresh)`
    pub async fn discover(&self, cli_path: &str, force_refresh: bool) -> AgentCapabilities {
        let known = self.discover_static(cli_path).await;
        self.with_models(known, cli_path, force_refresh).await
    }

    /// What the help said, with the models when one can be named.
    pub(super) async fn with_models(
        &self,
        known: AgentCapabilities,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        if known.supports_model_override != Some(true) {
            return known;
        }
        let Some(list) = self.rescan_models(cli_path, force_refresh).await else {
            return known;
        };
        let names = list.display_names.unwrap_or_default();
        AgentCapabilities {
            effort_levels: known.effort_levels,
            supports_model_override: known.supports_model_override,
            ..build_model_capability_fields(list.models, list.aliases, &names)
        }
    }
}
