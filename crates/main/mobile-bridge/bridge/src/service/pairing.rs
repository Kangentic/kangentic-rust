//! Pairing a new phone, one at a time.

use std::cell::RefCell;
use std::future::poll_fn;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::FutureExt;
use jiff::Timestamp;
use kangentic_automations::app::Failure;
use kangentic_mobile_bridge_relay::pairing::service::{PairingEvent, PairingParts, PairingService};
use kangentic_protocol::crypto::slot::derive_pairing_slot_id;
use kangentic_protocol::pairing::qr::{PairingQrPayload, encode_pairing_qr_payload};
use kangentic_protocol::transport::Transport;
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_domain::mobile_bridge::validate_relay_url;
use kangentic_shared_types::{
    MobilePairingConfirmedPayload, MobilePairingEndedPayload, MobilePairingEndedPayloadKind,
    MobilePairingSasPayload,
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::{BridgeNotice, MobileBridge};
use crate::identity::BridgeIdentity;
use crate::roster_store::AddDevice;
use crate::session::bridge_session::SessionTransport;

const SUPERSEDED: &str = "Superseded by a new pairing attempt";

/// What the screen shows for a phone to scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingStart {
    pub qr_payload: PairingQrPayload,
    /// The same as the text of the QR code.
    pub qr_uri: String,
}

type Events = Rc<RefCell<UnboundedReceiver<PairingEvent>>>;

/// The pairing that goes on.
pub(super) struct ActivePairing {
    service: PairingService,
    transport: Arc<dyn SessionTransport>,
    /// The pairing's events come from threads of its own.
    events: Events,
}

async fn next_event(events: &Events) -> Option<PairingEvent> {
    poll_fn(|context| events.borrow_mut().poll_recv(context)).await
}

fn refusal(message: impl Into<String>) -> Failure {
    RefusalError::new(message).into()
}

impl MobileBridge {
    fn check_enabled(&self) -> Result<(), Failure> {
        if self.config.borrow().enabled {
            Ok(())
        } else {
            Err(refusal("Mobile bridge is not enabled"))
        }
    }

    fn is_active(&self, pairing: &Rc<ActivePairing>) -> bool {
        let active = self.active_pairing.borrow();
        active
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, pairing))
    }

    fn clear_if_active(&self, pairing: &Rc<ActivePairing>) {
        if self.is_active(pairing) {
            self.active_pairing.take();
        }
    }

    /// Connects to the relay and answers with what the phone has to scan. A pairing that goes on is cancelled.
    ///
    /// # Errors
    /// When the link is off, its relay cannot be used or does not answer, the keys cannot be made, or another
    /// pairing began meanwhile.
    pub async fn start_pairing(&self) -> Result<PairingStart, Failure> {
        self.check_enabled()?;
        self.cancel_pairing(Some(SUPERSEDED));
        let relay_url = self.config.borrow().relay_url.clone();
        if let Err(reason) = validate_relay_url(&relay_url) {
            return Err(refusal(format!(
                "Cannot start pairing: {}",
                reason.english()
            )));
        }
        let identity = self.ensure_identity().await?;
        if self.is_disposed.get() {
            return Err(refusal("Mobile bridge service is shutting down"));
        }
        self.check_enabled()?;
        self.cancel_pairing(Some(SUPERSEDED));

        let relay_url = self.config.borrow().relay_url.clone();
        let (sender, events) = unbounded_channel();
        let service = self.pairing_service(&identity, move |event| {
            // Nobody listens once the pairing is over.
            let _ = sender.send(event);
        });
        let token = service.mint_token()?;
        let slot_id = derive_pairing_slot_id(&token.token);
        let transport = self.parts.relay.transport(&relay_url, &slot_id, "pairing");
        let pairing = Rc::new(ActivePairing {
            service,
            transport: Arc::clone(&transport),
            events: Rc::new(RefCell::new(events)),
        });
        self.active_pairing.replace(Some(Rc::clone(&pairing)));
        self.follow(&pairing);

        if let Err(error) = transport.connect().await {
            transport.close();
            self.clear_if_active(&pairing);
            return Err(error);
        }
        if !self.is_active(&pairing) {
            transport.close();
            return Err(refusal("Pairing was superseded by a new pairing attempt"));
        }
        let relay: Arc<dyn Transport> = transport;
        pairing.service.start(relay)?;
        let expires_at = Timestamp::from_millisecond(token.expires_at).unwrap_or_default();
        // As in the original, the code names the relay of now. The pairing waits at the one from before the dial.
        let relay_address = self.config.borrow().relay_url.clone();
        let qr_payload = PairingQrPayload {
            desktop_static_public_key: identity.static_key_pair.public_key,
            pairing_token: token.token,
            relay_address,
            expires_at: to_iso_string(expires_at),
            protocol_version: PROTOCOL_VERSION.to_owned(),
        };
        let qr_uri = encode_pairing_qr_payload(&qr_payload)?;
        Ok(PairingStart { qr_payload, qr_uri })
    }

    fn pairing_service(
        &self,
        identity: &BridgeIdentity,
        on_event: impl Fn(PairingEvent) + Send + Sync + 'static,
    ) -> PairingService {
        let (roster, signer) = (Arc::clone(&self.parts.roster), identity.clone());
        PairingService::new(PairingParts {
            static_key_pair: identity.static_key_pair.clone(),
            enroll: Box::new(move |device| {
                if let Err(error) = roster.add_or_replace(&signer, AddDevice::from(device)) {
                    tracing::error!(%error, "[mobile-bridge] could not add the paired phone");
                }
            }),
            on_event: Box::new(on_event),
            reports: Arc::clone(&self.parts.reports),
            random: Arc::clone(&self.parts.random),
            clock: Arc::clone(&self.parts.clock),
            runtime: self.parts.runtime.clone(),
        })
    }

    /// Passes the pairing's events on until the last one.
    ///
    /// That one can come after the pairing was let go of: a phone that said yes is enrolled on another thread, and
    /// a cancel meanwhile does not take it back.
    fn follow(&self, pairing: &Rc<ActivePairing>) {
        let (this, events) = (self.this.clone(), Rc::clone(&pairing.events));
        let transport = Arc::clone(&pairing.transport);
        let pairing: Weak<ActivePairing> = Rc::downgrade(pairing);
        self.parts.background.spawn(
            async move {
                while let Some(event) = next_event(&events).await {
                    let Some(bridge) = this.upgrade() else { return };
                    bridge.on_pairing_event(pairing.upgrade().as_ref(), &*transport, event);
                }
            }
            .boxed_local(),
        );
    }

    /// `pairing` is `None` once it was let go of. Another one may go on by then.
    fn on_pairing_event(
        &self,
        pairing: Option<&Rc<ActivePairing>>,
        transport: &dyn SessionTransport,
        event: PairingEvent,
    ) {
        let (reason, kind) = match event {
            PairingEvent::Sas {
                sas,
                phone_static_public_key_hex,
            } => {
                let shown = MobilePairingSasPayload {
                    digits: sas.digits,
                    phone_static_public_key_hex,
                };
                self.notices.tell(&BridgeNotice::PairingSas(shown));
                return;
            }
            PairingEvent::Confirmed {
                device_id,
                display_name,
            } => {
                self.pairing_over(pairing, transport);
                self.state_changed(None);
                let paired = MobilePairingConfirmedPayload {
                    device_id,
                    display_name,
                };
                self.notices.tell(&BridgeNotice::PairingConfirmed(paired));
                self.sync_sessions();
                return;
            }
            PairingEvent::Cancelled { reason } => {
                (reason, MobilePairingEndedPayloadKind::Cancelled)
            }
            PairingEvent::Failed { reason } => (reason, MobilePairingEndedPayloadKind::Failed),
        };
        self.pairing_over(pairing, transport);
        let ended = MobilePairingEndedPayload { reason, kind };
        self.notices.tell(&BridgeNotice::PairingEnded(ended));
    }

    fn pairing_over(&self, pairing: Option<&Rc<ActivePairing>>, transport: &dyn SessionTransport) {
        if let Some(pairing) = pairing {
            self.clear_if_active(pairing);
        }
        transport.close();
    }

    /// Ends the pairing that goes on, if any. The notice of it is out when this returns.
    pub fn cancel_pairing(&self, reason: Option<&str>) {
        let active = self.active_pairing.borrow().clone();
        let Some(pairing) = active else { return };
        pairing.service.cancel(reason);
        loop {
            let event = pairing.events.borrow_mut().try_recv();
            let Ok(event) = event else { break };
            self.on_pairing_event(Some(&pairing), &*pairing.transport, event);
        }
        self.clear_if_active(&pairing);
    }
}
