//! What the settings page asks of the link. A page can ask before the link is made, and then it waits.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_ipc_task_handlers::mobile_bridge as messages;
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_mobile_bridge::roster_store::RosterError;
use kangentic_mobile_bridge::service::{GrantError, MobileBridge};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_shared_types::{
    MobileBridgeStatus, MobileCapabilityVerb, MobilePairedDevice, MobileStartPairingResult,
    OrUnknown,
};

use super::PhonesLater;

#[derive(Debug, thiserror::Error)]
#[error("The link to the phones is not there, and the core's log says why.")]
struct NoLink;

/// A refusal as itself, because the page is told its name.
fn told(error: RosterError) -> Failure {
    match error {
        RosterError::Refused(refusal) => refusal.into(),
        RosterError::Keys(error) => error.into(),
    }
}

/// See the module.
pub struct AnsweredLater(pub PhonesLater);

impl AnsweredLater {
    fn link(&self) -> Result<&Rc<MobileBridge>, NoLink> {
        self.0.link().ok_or(NoLink)
    }
}

impl messages::MobileBridge for AnsweredLater {
    fn when_storage_ready(&self) -> LocalBoxFuture<'static, ()> {
        let later = self.0.clone();
        Box::pin(async move {
            if let Some(link) = later.begun().await {
                link.when_storage_ready().await;
            }
        })
    }

    fn status(&self) -> Result<MobileBridgeStatus, Failure> {
        Ok(self.link()?.status())
    }

    fn start_pairing(&self) -> LocalBoxFuture<'static, Result<MobileStartPairingResult, Failure>> {
        let later = self.0.clone();
        Box::pin(async move {
            let started = later.begun().await.ok_or(NoLink)?.start_pairing().await?;
            Ok(MobileStartPairingResult {
                qr_uri: started.qr_uri,
                expires_at: started.qr_payload.expires_at,
            })
        })
    }

    fn cancel_pairing(&self) -> Result<(), Failure> {
        self.link()?.cancel_pairing(None);
        Ok(())
    }

    fn devices(&self) -> Result<Vec<MobilePairedDevice>, Failure> {
        Ok(self.link()?.devices())
    }

    fn streamed_terminals(&self) -> Vec<String> {
        let link = self.0.link();
        link.map_or_else(Vec::new, |link| link.terminal_streamed_session_ids())
    }

    fn revoke_device(&self, device_id: &str) -> Result<(), Failure> {
        self.link()?.revoke_device(device_id).map_err(told)
    }

    fn rename_device(&self, device_id: &str, name: &str) -> Result<(), Failure> {
        self.link()?.rename_device(device_id, name).map_err(told)
    }

    /// A page sends only the verbs that the app knows.
    fn set_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[OrUnknown<MobileCapabilityVerb>],
    ) -> Result<(), Failure> {
        let verbs: Vec<CapabilityVerb> = capabilities
            .iter()
            .filter_map(|verb| CapabilityVerb::from_wire(verb.as_str()))
            .collect();
        let set = self.link()?.set_device_capabilities(device_id, &verbs);
        set.map_err(|error| match error {
            GrantError::Roster(error) => told(error),
            GrantError::Projects(error) => error,
        })
    }
}
