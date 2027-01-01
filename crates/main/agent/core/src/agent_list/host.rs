//! The agents of a project on a host: each CLI is looked for there, and never on this computer.

use std::pin::Pin;
use std::sync::Arc;

use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_remote_hosts::sessions::host_agent_probe::{HostAgentProbe, HostAgentStatus};
use kangentic_shared_types::{AgentDetectionInfo, AgentDetectionInfoHostStatus};

use super::{AgentList, Inventory, InventoryCache, entry};
use crate::lock;
use crate::registry::AgentRegistry;

/// Asks the host for the CLI with this name.
pub type HostProbe =
    Arc<dyn Fn(&'static str) -> Pin<Box<dyn Future<Output = HostAgentProbe> + Send>> + Send + Sync>;

impl AgentList {
    /// `listAgentsOnHost(hostId, probe, forceRefresh)`. What an agent can do comes from running its CLI, so these
    /// have none of it. An answer is kept only when the host could be asked about every agent.
    ///
    /// # Errors
    ///
    /// Never by itself. A host that cannot be asked is an answer.
    pub async fn list_on_host(
        &self,
        host_id: &str,
        probe: HostProbe,
        force_refresh: bool,
    ) -> Result<Inventory, Caught> {
        let cache = {
            let mut hosts = lock(&self.inner.hosts);
            let cache = hosts.entry(host_id.to_owned());
            Arc::clone(cache.or_insert_with(|| Arc::new(InventoryCache::new())))
        };
        let (registry, host) = (Arc::clone(&self.inner.parts.registry), host_id.to_owned());
        let list = cache
            .get(
                move || async move { build(&registry, &host, &probe).await },
                force_refresh,
            )
            .await?;
        let unknown = Some(AgentDetectionInfoHostStatus::Unknown);
        if list.iter().any(|entry| entry.host_status == unknown) {
            cache.invalidate();
        }
        Ok(list)
    }

    /// `invalidateHostAgentList(hostId)`: the host's link came up, or its CLIs may be others now.
    pub fn invalidate_host(&self, host_id: &str) {
        if let Some(cache) = lock(&self.inner.hosts).remove(host_id) {
            cache.invalidate();
        }
    }
}

async fn build(
    registry: &AgentRegistry,
    host_id: &str,
    probe: &HostProbe,
) -> Result<Inventory, Caught> {
    let at_once = registry.adapters().count().max(1);
    let entries = map_with_concurrency(registry.adapters(), at_once, |adapter, _| async move {
        let declared = AgentDetectionInfo {
            host_id: Some(host_id.to_owned()),
            ..entry::declared(&**adapter)
        };
        let Some(cli_name) = adapter.facts().remote_cli_name else {
            return Ok(AgentDetectionInfo {
                unsupported_on_host: Some(true),
                ..declared
            });
        };
        let answer = probe(cli_name).await;
        Ok(AgentDetectionInfo {
            found: answer.status == HostAgentStatus::Found,
            // The host's login shell resolves it, and the field shows it as the default.
            path: Some(cli_name.to_owned()),
            version: answer.version,
            host_status: Some(match answer.status {
                HostAgentStatus::Found => AgentDetectionInfoHostStatus::Found,
                HostAgentStatus::Missing => AgentDetectionInfoHostStatus::Missing,
                HostAgentStatus::Unknown => AgentDetectionInfoHostStatus::Unknown,
            }),
            detection_error: answer.detail.filter(|detail| !detail.is_empty()),
            ..declared
        })
    })
    .await?;
    Ok(entries.into())
}
