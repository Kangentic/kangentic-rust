//! `capability-discovery.ts`: whether this Aider takes a model, from its `--help`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::CliTargets;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_shared_types::AgentCapabilities;

use crate::help::HelpRuns;
use crate::shared::{js_regex, locked, share};

const HELP_TIMEOUT: Duration = Duration::from_secs(15);

/// `helpListsModelFlag(helpText)`
#[must_use]
pub fn help_lists_model_flag(help_text: &str) -> bool {
    js_regex!(r"^[ \t]*--model(?=[\s,=]|$)", "m").is_match(help_text)
}

fn capabilities(supports_model_override: bool) -> AgentCapabilities {
    AgentCapabilities {
        supports_model_override: Some(supports_model_override),
        effort_levels: Some(Vec::new()),
        ..AgentCapabilities::default()
    }
}

/// Reads the help of each Aider once. A help that could not be read is read again the next time.
#[derive(Clone)]
pub struct AiderCapabilityDiscovery {
    probe: Arc<Probe>,
}

struct Probe {
    runs: HelpRuns,
    by_cli_path: Mutex<HashMap<String, AgentCapabilities>>,
    in_flight: Mutex<HashMap<String, SharedAnswer<AgentCapabilities>>>,
}

impl AiderCapabilityDiscovery {
    #[must_use]
    pub fn new(off_main: Arc<OffMain>, targets: Arc<CliTargets>, platform: Platform) -> Self {
        let runs = HelpRuns {
            off_main,
            targets,
            platform,
            timeout: HELP_TIMEOUT,
        };
        let probe = Probe {
            runs,
            by_cli_path: Mutex::default(),
            in_flight: Mutex::default(),
        };
        Self {
            probe: Arc::new(probe),
        }
    }

    /// `discoverAiderCapabilities(cliPath, forceRefresh)`. A probe that is running answers a forced refresh too.
    /// Has to be called inside a tokio runtime.
    pub async fn discover(&self, cli_path: &str, force_refresh: bool) -> AgentCapabilities {
        if !force_refresh && let Some(known) = locked(&self.probe.by_cli_path).get(cli_path) {
            return known.clone();
        }
        let running = {
            let mut in_flight = locked(&self.probe.in_flight);
            match in_flight.get(cli_path) {
                Some(running) => running.clone(),
                None => {
                    let (probe, path) = (Arc::clone(&self.probe), cli_path.to_owned());
                    let started = share(async move {
                        let answer = probe.read(&path).await;
                        locked(&probe.in_flight).remove(&path);
                        answer
                    });
                    in_flight.insert(cli_path.to_owned(), started.clone());
                    started
                }
            }
        };
        running.await
    }
}

impl std::fmt::Debug for AiderCapabilityDiscovery {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AiderCapabilityDiscovery")
            .finish_non_exhaustive()
    }
}

impl Probe {
    async fn read(&self, cli_path: &str) -> AgentCapabilities {
        let Ok(target) = self
            .runs
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await
        else {
            return capabilities(false);
        };
        let Ok(help) = self.runs.read(cli_path, target.as_ref(), &[]).await else {
            return capabilities(false);
        };
        let answer = capabilities(help_lists_model_flag(&help));
        locked(&self.by_cli_path).insert(cli_path.to_owned(), answer.clone());
        answer
    }
}
