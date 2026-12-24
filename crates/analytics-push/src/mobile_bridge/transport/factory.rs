//! Makes the relay clients of the app.

use std::sync::Arc;

use kangentic_mobile_protocol::crypto::random::RandomSource;
use tokio::runtime::Handle;

use super::proxy::ProxyDecisions;
use super::relay_client::{
    CHROMIUM_STACK, FallbackStack, NODE_STACK, NamedStack, RelayClient, RelayClientParts, RelayDialOutcome,
};
use super::socket::WebSocketStack;
use crate::mobile_bridge::report::BridgeReports;
use crate::outside::Clock;

/// What every client shares.
pub struct TransportFactory {
    /// Dials without the computer's proxy, and trusts the well-known certificates.
    pub direct: Arc<dyn WebSocketStack>,
    /// Dials as a browser does: with the computer's proxy and its own certificates.
    pub system: Arc<dyn WebSocketStack>,
    pub proxies: Arc<ProxyDecisions>,
    /// `addRelayDialBreadcrumb`.
    pub on_dial_outcome: Arc<dyn Fn(RelayDialOutcome) + Send + Sync>,
    pub reports: Arc<dyn BridgeReports>,
    pub random: Arc<dyn RandomSource>,
    pub clock: Arc<dyn Clock>,
    pub runtime: Handle,
}

impl TransportFactory {
    /// A client for one slot. It dials once it is told to connect.
    #[must_use]
    pub fn create(&self, relay_url: &str, slot_id: &str, log_label: Option<&str>) -> RelayClient {
        let proxies = Arc::clone(&self.proxies);
        let asked_url = relay_url.to_owned();
        let on_dial_outcome = Arc::clone(&self.on_dial_outcome);
        RelayClient::new(RelayClientParts {
            relay_url: relay_url.to_owned(),
            slot_id: slot_id.to_owned(),
            max_bytes_per_session: None,
            log_label: log_label.map(str::to_owned),
            primary: NamedStack {
                name: NODE_STACK,
                sockets: Arc::clone(&self.direct),
            },
            fallback: Some(FallbackStack {
                stack: NamedStack {
                    name: CHROMIUM_STACK,
                    sockets: Arc::clone(&self.system),
                },
                is_preferred: Box::new(move || proxies.is_proxied(&asked_url)),
            }),
            on_dial_outcome: Some(Box::new(move |outcome| on_dial_outcome(outcome))),
            reports: Arc::clone(&self.reports),
            random: Arc::clone(&self.random),
            clock: Arc::clone(&self.clock),
            runtime: self.runtime.clone(),
        })
    }
}
