//! `adapters/legacy/spawn-agent.ts`: starts an agent with a prompt of the row's own. No new row can have it.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{AutomationConfig, AutomationType};

use crate::adapters::adapter::{AutomationAdapter, AutomationOutcome, RunContext};
use crate::app::Failure;
use crate::runner::errors::AutomationError;

#[derive(Debug, Clone, Copy, Default)]
pub struct LegacySpawnAgentAdapter;

impl AutomationAdapter for LegacySpawnAgentAdapter {
    fn id(&self) -> AutomationType {
        AutomationType::SpawnAgent
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        Box::pin(async move {
            let Some(spawn_agent) = &context.group.legacy_spawn_agent else {
                let reason = "Start agent only runs when a task enters a column.";
                return Err(AutomationError::Permanent(reason.to_owned()).into());
            };
            spawn_agent(config).await?;
            Ok(AutomationOutcome::new("Agent started"))
        })
    }
}
