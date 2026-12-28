//! `mobile-bridge.ts`: the settings of the paired phones, and what the main window hears of them.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Clock;
use kangentic_agent_launch::launch::probe_failure_status;
use kangentic_boards_shared::error::NetworkFailure;
use kangentic_boards_shared::outside::{Http, HttpRequest};
use kangentic_i18n::t;
use kangentic_shared_domain::mobile_bridge::{relay_health_url, validate_relay_url};
use kangentic_shared_types::{
    Is, MobileBridgeStatus, MobileCapabilityVerb, MobilePairedDevice,
    MobilePairingConfirmedPayload, MobilePairingEndedPayload, MobilePairingSasPayload,
    MobileStartPairingResult, Number, OrUnknown, RemoteServerStatus,
};
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

use crate::app::{Failure, MainWindow};

/// `RELAY_TEST_TIMEOUT_MS`
pub const RELAY_TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// `mobileBridgeService`, as far as the settings ask it.
pub trait MobileBridge {
    /// `whenStorageReady`: once the paired phones are read.
    fn when_storage_ready(&self) -> LocalBoxFuture<'static, ()>;

    /// `getStatus`
    ///
    /// # Errors
    /// When the settings or the roster cannot be read. That holds for the others too.
    fn status(&self) -> Result<MobileBridgeStatus, Failure>;

    /// `startPairing`
    fn start_pairing(&self) -> LocalBoxFuture<'static, Result<MobileStartPairingResult, Failure>>;

    /// `cancelPairing`
    ///
    /// # Errors
    /// See [`status`](Self::status).
    fn cancel_pairing(&self) -> Result<(), Failure>;

    /// `listDevices`
    ///
    /// # Errors
    /// See [`status`](Self::status).
    fn devices(&self) -> Result<Vec<MobilePairedDevice>, Failure>;

    /// `terminalStreamedSessionIds`
    fn streamed_terminals(&self) -> Vec<String>;

    /// `revokeDevice`
    ///
    /// # Errors
    /// See [`status`](Self::status).
    fn revoke_device(&self, device_id: &str) -> Result<(), Failure>;

    /// `renameDevice`
    ///
    /// # Errors
    /// See [`status`](Self::status).
    fn rename_device(&self, device_id: &str, name: &str) -> Result<(), Failure>;

    /// `setDeviceCapabilities`
    ///
    /// # Errors
    /// See [`status`](Self::status).
    fn set_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[OrUnknown<MobileCapabilityVerb>],
    ) -> Result<(), Failure>;
}

/// The start of a relay's answer.
pub struct RelayAnswer {
    pub status: u16,
    /// The rest of it. `None` when it does not all come.
    pub body: LocalBoxFuture<'static, Option<Vec<u8>>>,
}

/// The network.
pub trait Relays {
    /// `fetch` with `GET`. The whole answer has to be there after `timeout`. The error's text is the message
    /// that `fetch` fails with.
    fn get(
        &self,
        url: &str,
        timeout: Duration,
    ) -> LocalBoxFuture<'static, Result<RelayAnswer, Failure>>;
}

/// Relays on the real network.
#[derive(Clone)]
pub struct WebRelays(pub Arc<dyn Http>);

impl Relays for WebRelays {
    fn get(
        &self,
        url: &str,
        timeout: Duration,
    ) -> LocalBoxFuture<'static, Result<RelayAnswer, Failure>> {
        let http = self.0.clone();
        let request = HttpRequest::get(url);
        Box::pin(async move {
            let deadline = Instant::now() + timeout;
            let sent = timeout_at(deadline, http.send(request)).await;
            let mut answer = sent.unwrap_or(Err(NetworkFailure::TimedOut))?;
            let body = async move {
                let mut bytes = Vec::new();
                while let Some(piece) = answer.body.chunk().await.ok()? {
                    bytes.extend(piece);
                }
                Some(bytes)
            };
            Ok(RelayAnswer {
                status: answer.status,
                body: Box::pin(async move { timeout_at(deadline, body).await.ok().flatten() }),
            })
        })
    }
}

/// What the main window hears, each under a name of its own in `IPC`.
#[derive(Debug, Clone, PartialEq)]
pub enum MobileNews {
    /// `MOBILE_PAIRING_SAS`
    PairingSas(MobilePairingSasPayload),
    /// `MOBILE_PAIRING_CONFIRMED`
    PairingConfirmed(MobilePairingConfirmedPayload),
    /// `MOBILE_PAIRING_ENDED`
    PairingEnded(MobilePairingEndedPayload),
    /// `MOBILE_STATE_CHANGED`
    StateChanged,
    /// `MOBILE_TERMINAL_STREAMS_CHANGED`
    TerminalStreamsChanged(Vec<String>),
}

/// `registerMobileBridgeHandlers`. The messages that only pass a call on go to [`service`](Self::service) from
/// here, as each method's comment says.
#[derive(Clone)]
pub struct MobileBridgeMessages {
    /// Answers these by itself: `IPC.MOBILE_START_PAIRING`, `MOBILE_CANCEL_PAIRING`,
    /// `MOBILE_GET_TERMINAL_STREAMS`, `MOBILE_REVOKE_DEVICE`, `MOBILE_RENAME_DEVICE` and
    /// `MOBILE_SET_DEVICE_CAPABILITIES`.
    pub service: Rc<dyn MobileBridge>,
    pub relays: Rc<dyn Relays>,
    pub clock: Rc<dyn Clock>,
    pub window: Rc<dyn MainWindow>,
    /// Sends to the main window's page.
    pub send: Rc<dyn Fn(&MobileNews)>,
}

/// `response.json()`, and the version it names. A relay without one still works.
async fn version_in(body: LocalBoxFuture<'static, Option<Vec<u8>>>) -> Option<String> {
    let bytes = body.await?;
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes));
    let body: Value = serde_json::from_str(&text).ok()?;
    body.get("version")?.as_str().map(str::to_owned)
}

impl MobileBridgeMessages {
    /// `IPC.MOBILE_GET_STATUS`
    ///
    /// # Errors
    /// When the status cannot be read.
    pub async fn status(&self) -> Result<MobileBridgeStatus, Failure> {
        self.service.when_storage_ready().await;
        self.service.status()
    }

    /// `IPC.MOBILE_LIST_DEVICES`
    ///
    /// # Errors
    /// When the roster cannot be read.
    pub async fn devices(&self) -> Result<Vec<MobilePairedDevice>, Failure> {
        self.service.when_storage_ready().await;
        self.service.devices()
    }

    /// `IPC.MOBILE_TEST_RELAY`: whether a relay that is not saved yet answers, and how long that took.
    pub async fn test_relay(&self, relay_url: &str) -> RemoteServerStatus {
        let normalized = match validate_relay_url(relay_url) {
            Ok(normalized) => normalized,
            Err(reason) => {
                return RemoteServerStatus::NotReachable {
                    reachable: Is,
                    reason: reason.show(),
                };
            }
        };
        let Some(health_url) = relay_health_url(&normalized) else {
            return probe_failure_status(None);
        };
        let started = self.clock.elapsed();
        let answer = match self.relays.get(&health_url, RELAY_TEST_TIMEOUT).await {
            Ok(answer) => answer,
            Err(error) => return probe_failure_status(Some(&error.to_string())),
        };
        // Before the rest of the answer comes.
        let latency = self.clock.elapsed().saturating_sub(started);
        if !(200..300).contains(&answer.status) {
            return RemoteServerStatus::NotReachable {
                reachable: Is,
                reason: t!(
                    "Relay responded with HTTP {status}",
                    status = answer.status.to_string()
                ),
            };
        }
        RemoteServerStatus::Reachable {
            reachable: Is,
            version: version_in(answer.body).await,
            latency_ms: Some(Number::from((latency.as_secs_f64() * 1000.0).round())),
        }
    }

    /// The app calls this for each event of the service.
    pub fn tell(&self, news: &MobileNews) {
        if !self.window.is_destroyed() {
            (self.send)(news);
        }
    }
}

impl fmt::Debug for WebRelays {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("WebRelays").finish_non_exhaustive()
    }
}

impl fmt::Debug for RelayAnswer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RelayAnswer")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for MobileBridgeMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MobileBridgeMessages")
            .finish_non_exhaustive()
    }
}
