//! The projects of a preview: copies of its worktree, so nothing that is done in a preview changes that worktree.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_database::SystemStamps;
use kangentic_devtools::app_data::AppData;
use kangentic_devtools::preview::clones::{PreviewAgents, PreviewCloneParts, PreviewClones, PreviewGit};

use super::desk::Desk;
use super::outside::{Log, NoReports};

/// The original writes in `~/.claude.json` that the agent may work in a copy. That file is the owner's, and outside the
/// test container no agent starts, so nobody would ask.
struct TrustsNothing;

#[async_trait]
impl PreviewAgents for TrustsNothing {
    async fn ensure_trust(&self, _agent: &str, _folder: &str) -> Result<(), String> {
        Ok(())
    }

    async fn decline_external_instruction_imports(&self, _agent: &str, _folder: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Makes them when somebody asks.
pub fn clones(desk: &Desk, off_main: &Arc<OffMain>) -> PreviewClones {
    PreviewClones::new(PreviewCloneParts {
        app: AppData {
            databases: Arc::clone(&desk.databases),
            stamps: Arc::new(SystemStamps),
            dev_ports: Arc::clone(&desk.dev_ports),
            roots: Arc::new(NoReports),
            log: Arc::new(Log),
        },
        git: PreviewGit {
            off_main: Arc::clone(off_main),
            environment: process_environment(),
            platform: Platform::current(),
        },
        agents: Arc::new(TrustsNothing),
        files: Arc::new(SystemFiles),
        clock: Arc::new(SystemClock),
    })
}
