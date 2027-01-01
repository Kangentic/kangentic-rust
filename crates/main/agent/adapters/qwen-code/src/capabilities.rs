//! `capability-discovery.ts`: whether Qwen takes a model, and the models it was used with.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    MostRecentDirs, SESSION_SCAN_HEAD_BYTES, list_most_recent_dirs, list_most_recent_files,
    parse_jsonl_records, read_head_bytes,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::AgentCapabilities;
use tokio::task::spawn_blocking;

use super::home::QwenHome;
use crate::cli::CliQuestions;
use crate::js;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const PROJECTS_READ: usize = 50;
const CONVERSATIONS_READ: usize = 3;

/// `scanQwenSessionHistory(place)`: the models in the start of the newest conversations.
#[must_use]
pub fn models_in_history(
    disk: &dyn Disk,
    platform: Platform,
    home: &QwenHome,
    place: Option<&CliPlace>,
) -> Vec<String> {
    let projects = platform.join(&[&home.runtime_dir(None, place), "projects"]);
    let newest = MostRecentDirs {
        mtime_subpath: Some("chats"),
        require_mtime_subpath: true,
    };
    let mut models = BTreeSet::new();
    for project in list_most_recent_dirs(disk, platform, &projects, PROJECTS_READ, newest) {
        let chats = platform.join(&[&project.full_path, "chats"]);
        let is_conversation = |name: &str| name.ends_with(".jsonl");
        for file in
            list_most_recent_files(disk, platform, &chats, is_conversation, CONVERSATIONS_READ)
        {
            let text = read_head_bytes(disk, &file.full_path, SESSION_SCAN_HEAD_BYTES);
            for record in parse_jsonl_records(&text, false) {
                let event = record
                    .get("systemPayload")
                    .and_then(|payload| payload.get("uiEvent")?.get("model"));
                let named = [record.get("model"), event];
                models.extend(
                    named
                        .into_iter()
                        .filter_map(js::full_text)
                        .map(str::to_owned),
                );
            }
        }
    }
    let mut models: Vec<String> = models.into_iter().collect();
    models.sort_by(|left, right| kangentic_shared_domain::js::compare_units(left, right));
    models
}

/// Asks Qwen about itself, at every call.
#[derive(Clone)]
pub(super) struct QwenCapabilities {
    pub cli: CliQuestions,
    pub disk: Arc<dyn Disk>,
    pub home: QwenHome,
}

impl QwenCapabilities {
    /// `detectModelFlagSupport(cliPath, target)`
    async fn takes_model(&self, cli_path: &str, target: Option<&CliTarget>) -> bool {
        static MODEL_FLAG: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(r"--model\s+<|--model\s+[A-Za-z]|-m\s+<|-m\s+[A-Za-z]", "")
        });
        let help = self
            .cli
            .ask(cli_path, &["--help"], HELP_TIMEOUT, target)
            .await;
        help.is_ok_and(|help| MODEL_FLAG.is_match(&help.stdout))
    }

    /// `discoverQwenCapabilities(cliPath)`
    pub(super) async fn discover(&self, cli_path: &str) -> AgentCapabilities {
        let mut capabilities = AgentCapabilities {
            supports_model_override: Some(false),
            effort_levels: Some(Vec::new()),
            ..AgentCapabilities::default()
        };
        let Ok(target) = self
            .cli
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await
        else {
            return capabilities;
        };
        if !self.takes_model(cli_path, target.as_ref()).await {
            return capabilities;
        }
        capabilities.supports_model_override = Some(true);
        let (disk, home, platform) = (Arc::clone(&self.disk), self.home.clone(), self.cli.platform);
        let place = target.map(|target| target.place().clone());
        let models =
            spawn_blocking(move || models_in_history(&*disk, platform, &home, place.as_ref()));
        capabilities.models = models.await.ok().filter(|models| !models.is_empty());
        capabilities
    }
}
